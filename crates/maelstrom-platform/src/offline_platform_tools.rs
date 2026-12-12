//! Offline callers for pure navigation, keybind, session-lifecycle and telemetry-policy logic.
//!
//! Owns one registry-routed capability, `platform.offline.tools`, which evaluates a JSON fact
//! sheet typed on the command line (`--platform-tool <name> --input '<json>'`) against pure
//! functions from `maelstrom_navigation`, `maelstrom_core::waypoint_feedback` and the platform
//! modules `keybind_import`, `session_lifecycle` and `telemetry_oracle`.
//!
//! Safety boundary: reads no file, opens no client handle, captures nothing, touches no network
//! and sends no input. Every answer is a candidate computed from caller-supplied facts, never a
//! live game outcome. Deliberately NOT routed here: `session_lifecycle` only models fault events
//! on an in-memory anchor (no client start/restart is reachable from it), `telemetry_oracle`
//! only evaluates the policy gate (no memory is read), and `menu_vlm` is skipped because it
//! drives Windows capture/model calls and is not part of the platform library.
//! Fails closed: a missing/withdrawn provider, unknown tool, bad field or oversized input is an
//! `Err`, never a guess.

use crate::keybind_import::{parse_minecraft_options, parse_skyrim_control_map};
use crate::session_lifecycle::{ClientFault, ResourceGovernor, SessionAnchor};
use crate::telemetry_oracle::{AobSignatureCandidate, MemoryTelemetryPolicy};
use maelstrom_core::data_service::{
    CallSpec, Capability, CapabilityProvider, MasterRegistry, ModuleRegistry,
};
use maelstrom_core::waypoint_feedback::{WaypointFeedback, WaypointPose};
use maelstrom_navigation::ffi::{mn_direction_heading, mn_route_validate};
use maelstrom_navigation::influence::VelocityObstacle;
use maelstrom_navigation::location::{join_location, ZoneFact};
use maelstrom_navigation::prompt::{PromptDefinition, PromptRegistry};
use maelstrom_navigation::steering::Pose2D;
use maelstrom_navigation::world::{build_influences, AttractionTarget, WorldInfluenceInput};
use serde_json::{json, Value};

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[CallSpec {
        capability: "platform.offline.tools",
        inputs: &["tool-name", "fact-json"],
        outputs: &["candidate-json"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

/// Largest list accepted in any array field; a hand-typed fact sheet, not a data dump.
const MAX_ITEMS: usize = 256;

/// Contract of `platform.offline.tools`: tool name plus JSON facts in, JSON candidate out.
pub struct OfflineTool;

/// One tool invocation: which pure function, and the facts to feed it.
pub struct ToolRequest<'a> {
    /// Tool name, e.g. `join-location`.
    pub tool: &'a str,
    /// Caller-supplied JSON facts.
    pub input: &'a Value,
}

impl Capability for OfflineTool {
    const ID: &'static str = "platform.offline.tools";
    type Request<'a> = ToolRequest<'a>;
    type Response = Result<Value, String>;
}

/// Answers [`OfflineTool`] by dispatching to the pure functions named in the module header.
pub struct OfflineToolProvider;

impl CapabilityProvider<OfflineTool> for OfflineToolProvider {
    const REGISTRY: &'static ModuleRegistry = &REGISTRY;
    fn invoke(&self, request: ToolRequest<'_>) -> Result<Value, String> {
        let i = request.input;
        match request.tool {
            "join-location" => join_location_tool(i),
            "prompt-match" => prompt_match_tool(i),
            "world-influences" => world_tool(i),
            "route-validate" => route_validate_tool(i),
            "direction-heading" => direction_heading_tool(i),
            "waypoint-feedback" => waypoint_tool(i),
            "keybind-import" => keybind_tool(i),
            "qos-evaluate" => qos_tool(i),
            "session-event" => session_event_tool(i),
            "telemetry-source" => telemetry_tool(i),
            other => Err(format!("unknown platform tool '{other}'")),
        }
    }
}

/// Runs `--platform-tool <name> --input '<json>'`, or returns `None` when it is not asked for.
pub fn run(args: &[String], registry: &MasterRegistry) -> Option<Result<Value, String>> {
    let flag = |name: &str| {
        args.iter()
            .position(|a| a == name)
            .and_then(|i| args.get(i + 1))
            .map(String::as_str)
    };
    let tool = flag("--platform-tool")?;
    Some(dispatch(registry, tool, flag("--input")))
}

fn dispatch(registry: &MasterRegistry, tool: &str, input: Option<&str>) -> Result<Value, String> {
    let text = input.ok_or("missing --input '<json>'")?;
    if text.len() > 64 * 1024 {
        return Err("--input larger than 64 KiB".into());
    }
    let value: Value =
        serde_json::from_str(text).map_err(|e| format!("--input is not JSON: {e}"))?;
    registry
        .call::<OfflineTool, _>(
            &OfflineToolProvider,
            ToolRequest {
                tool,
                input: &value,
            },
        )
        .map_err(|e| format!("platform tool refused: {e:?}"))?
}

// ---- field helpers -------------------------------------------------------------------------

fn num(v: &Value, key: &str) -> Result<f64, String> {
    v.get(key)
        .and_then(Value::as_f64)
        .ok_or_else(|| format!("field '{key}' must be a number"))
}

fn num_or(v: &Value, key: &str, default: f64) -> Result<f64, String> {
    if v.get(key).is_none() {
        Ok(default)
    } else {
        num(v, key)
    }
}

fn text<'a>(v: &'a Value, key: &str) -> Result<&'a str, String> {
    v.get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| format!("field '{key}' must be a string"))
}

fn list<'a>(v: &'a Value, key: &str) -> Result<&'a Vec<Value>, String> {
    let items = v
        .get(key)
        .and_then(Value::as_array)
        .ok_or_else(|| format!("field '{key}' must be an array"))?;
    if items.len() > MAX_ITEMS {
        return Err(format!("'{key}' has more than {MAX_ITEMS} items"));
    }
    Ok(items)
}

fn nums(v: &Value, key: &str) -> Result<Vec<f64>, String> {
    list(v, key)?
        .iter()
        .map(|x| {
            x.as_f64()
                .ok_or_else(|| format!("'{key}' holds a non-number"))
        })
        .collect()
}

// ---- tools ---------------------------------------------------------------------------------

/// `{zone,epoch,zone_confidence,x,y,yaw,speed}`; omit `zone` or `x` to see an unqualified join.
fn join_location_tool(i: &Value) -> Result<Value, String> {
    let zone = match i.get("zone") {
        Some(_) => Some(ZoneFact {
            zone: text(i, "zone")?.into(),
            epoch: text(i, "epoch")?.into(),
            confidence: num(i, "zone_confidence")?,
        }),
        None => None,
    };
    let pose = match i.get("x") {
        Some(_) => Some(Pose2D {
            x: num(i, "x")?,
            y: num(i, "y")?,
            yaw_rad: num_or(i, "yaw", 0.0)?,
            speed: num_or(i, "speed", 0.0)?,
        }),
        None => None,
    };
    let loc = join_location(zone.as_ref(), pose).map_err(str::to_string)?;
    Ok(json!({ "qualified": loc.qualified, "x": loc.x, "y": loc.y,
               "heading": loc.heading, "zone_confidence": loc.zone_confidence }))
}

/// `{prompts:[{id,build,text}], build, text}`: exact, build-gated, unambiguous match only.
fn prompt_match_tool(i: &Value) -> Result<Value, String> {
    let mut reg = PromptRegistry::default();
    for p in list(i, "prompts")? {
        reg.add(PromptDefinition {
            id: text(p, "id")?.into(),
            build_sha256: text(p, "build")?.into(),
            text: text(p, "text")?.into(),
        })
        .map_err(str::to_string)?;
    }
    Ok(match reg.match_exact(text(i, "build")?, text(i, "text")?) {
        Some(hit) => json!({ "matched": true, "id": hit.id }),
        None => json!({ "matched": false }),
    })
}

fn influences_json(list: &[maelstrom_navigation::influence::DirectionInfluence]) -> Value {
    Value::Array(
        list.iter()
            .map(|d| {
                json!({ "id": d.id, "heading": d.heading, "weight": d.weight,
                             "confidence": d.confidence, "source": d.source })
            })
            .collect(),
    )
}

/// `{own:[x,y,vx,vy], horizon_ms, max_avoid, max_attract, obstacles:[...], attractions:[...]}`.
fn world_tool(i: &Value) -> Result<Value, String> {
    let own = nums(i, "own")?;
    let [own_x, own_y, own_vx, own_vy] = own[..] else {
        return Err("'own' must be [x,y,vx,vy]".into());
    };
    let mut obstacles = Vec::new();
    for o in list(i, "obstacles")? {
        obstacles.push(VelocityObstacle {
            id: text(o, "id")?.into(),
            x: num(o, "x")?,
            y: num(o, "y")?,
            vx: num(o, "vx")?,
            vy: num(o, "vy")?,
            radius: num(o, "radius")?,
            confidence: num(o, "confidence")?,
            source: text(o, "source")?.into(),
        });
    }
    let mut attractions = Vec::new();
    for a in list(i, "attractions")? {
        attractions.push(AttractionTarget {
            id: text(a, "id")?.into(),
            x: num(a, "x")?,
            y: num(a, "y")?,
            strength: num(a, "strength")?,
            source: text(a, "source")?.into(),
            confidence: num(a, "confidence")?,
        });
    }
    let input = WorldInfluenceInput {
        obstacles,
        attractions,
        own_x,
        own_y,
        own_vx,
        own_vy,
        horizon_ms: num(i, "horizon_ms")?,
        maximum_avoidance_weight: num(i, "max_avoid")?,
        maximum_attraction_weight: num(i, "max_attract")?,
    };
    let out = build_influences(&input).map_err(str::to_string)?;
    Ok(json!({ "influences": influences_json(&out) }))
}

/// `{xs,ys,zs,clearances}` of equal length, validated through the C-ABI entry point.
fn route_validate_tool(i: &Value) -> Result<Value, String> {
    let (xs, ys, zs, cl) = (
        nums(i, "xs")?,
        nums(i, "ys")?,
        nums(i, "zs")?,
        nums(i, "clearances")?,
    );
    if ![ys.len(), zs.len(), cl.len()]
        .iter()
        .all(|n| *n == xs.len())
    {
        return Err("xs, ys, zs and clearances must have equal length".into());
    }
    // SAFETY: All four Vecs are verified equal-length and outlive the call with `xs.len()` elements.
    let ok =
        unsafe { mn_route_validate(xs.len(), xs.as_ptr(), ys.as_ptr(), zs.as_ptr(), cl.as_ptr()) };
    Ok(json!({ "valid": ok == 1, "points": xs.len() }))
}

/// `{goal, influences:[{heading,weight,confidence}], previous?}` through the C-ABI resolver.
fn direction_heading_tool(i: &Value) -> Result<Value, String> {
    let items = list(i, "influences")?;
    let (mut h, mut w, mut c) = (Vec::new(), Vec::new(), Vec::new());
    for d in items {
        h.push(num(d, "heading")?);
        w.push(num(d, "weight")?);
        c.push(num(d, "confidence")?);
    }
    let prev = i.get("previous").and_then(Value::as_f64);
    // SAFETY: `h`, `w`, and `c` are built in lockstep (`len == h.len()`) and outlive the call.
    let heading = unsafe {
        mn_direction_heading(
            num(i, "goal")?,
            h.len(),
            h.as_ptr(),
            w.as_ptr(),
            c.as_ptr(),
            prev.unwrap_or(0.0),
            i32::from(prev.is_some()),
        )
    };
    Ok(if heading.is_nan() {
        json!({ "resolved": false })
    } else {
        json!({ "resolved": true, "heading": heading })
    })
}

/// `{destination:{x,y,z,heading,timestamp}, max_pulse_ms, poses:[...]}`: proposals only;
/// the pulses are NEVER dispatched, this is a replay of caller-supplied observations.
fn waypoint_tool(i: &Value) -> Result<Value, String> {
    let pose = |p: &Value| -> Result<WaypointPose, String> {
        Ok(WaypointPose {
            x: num(p, "x")?,
            y: num(p, "y")?,
            z: num_or(p, "z", 0.0)?,
            heading: num_or(p, "heading", 0.0)?,
            timestamp: p
                .get("timestamp")
                .and_then(Value::as_i64)
                .ok_or("field 'timestamp' must be an integer")?,
        })
    };
    let dest = pose(i.get("destination").ok_or("missing 'destination'")?)?;
    let budget = num(i, "max_pulse_ms")? as i32;
    let mut fb = WaypointFeedback::new(dest, budget);
    let mut decisions = Vec::new();
    for p in list(i, "poses")? {
        let d = fb.observe(pose(p)?);
        let terminal = d.state == "stopped";
        decisions.push(
            json!({ "state": d.state, "reason": d.reason, "pulse_ms": d.pulse_ms,
                               "distance": d.distance, "heading_error": d.heading_error }),
        );
        if terminal {
            break;
        }
    }
    Ok(json!({ "decisions": decisions }))
}

/// `{kind:"minecraft"|"minecraft-bedrock"|"skyrim", text}`: parses config text already in memory
/// (no file read). Bedrock returns triggers (keys and mouse buttons), the others virtual keys.
fn keybind_tool(i: &Value) -> Result<Value, String> {
    let body = text(i, "text")?;
    let map = match text(i, "kind")? {
        "minecraft-bedrock" => {
            return Ok(json!({ "bindings": crate::keybind_import::parse_bedrock_options(body) }))
        }
        "minecraft" => parse_minecraft_options(body),
        "skyrim" => parse_skyrim_control_map(body),
        other => return Err(format!("unknown keybind kind '{other}'")),
    };
    Ok(json!({ "bindings": map }))
}

/// `{gpu_pct, free_vram_mb}` against the default [`ResourceGovernor`] thresholds.
fn qos_tool(i: &Value) -> Result<Value, String> {
    let vram = num(i, "free_vram_mb")?;
    if vram < 0.0 {
        return Err("free_vram_mb must be non-negative".into());
    }
    let d = ResourceGovernor::default().evaluate(num(i, "gpu_pct")?, vram as u64);
    Ok(json!({ "decision": format!("{d:?}") }))
}

/// `{pid,hwnd,exe_hash,profile_tag, fault:"HungWindow"|"WerFaultCrash"|{"HwndRecreated":n}|...}`.
/// Only mutates an in-memory anchor; it never restarts, attaches to or signals a client.
fn session_event_tool(i: &Value) -> Result<Value, String> {
    let mut anchor = SessionAnchor {
        pid: num(i, "pid")? as u32,
        hwnd: num(i, "hwnd")? as u64,
        exe_hash: text(i, "exe_hash")?.into(),
        profile_tag: text(i, "profile_tag")?.into(),
    };
    let fault: ClientFault =
        serde_json::from_value(i.get("fault").cloned().ok_or("missing 'fault'")?)
            .map_err(|e| format!("bad fault: {e}"))?;
    anchor.apply_lifecycle_event(fault);
    Ok(
        json!({ "pid": anchor.pid, "hwnd": anchor.hwnd, "exe_hash": anchor.exe_hash,
               "profile_tag": anchor.profile_tag }),
    )
}

/// `{allow, anti_cheat, read_only, launch_matches, sig_hit}`: which source the policy permits.
/// Pure policy evaluation; no memory is read and the default policy stays UI-only.
fn telemetry_tool(i: &Value) -> Result<Value, String> {
    let flag = |k: &str| i.get(k).and_then(Value::as_bool).unwrap_or(false);
    let policy = MemoryTelemetryPolicy {
        allow_memory_telemetry: flag("allow"),
        anti_cheat_detected: flag("anti_cheat"),
        read_only_only: flag("read_only"),
    };
    let mut cand = AobSignatureCandidate {
        slot_name: text(i, "slot")?.into(),
        aob_pattern: text(i, "pattern")?.into(),
        fresh_launch_matches: 0,
    };
    for hit in list(i, "launch_matches")? {
        cand.record_launch_match(hit.as_bool().ok_or("'launch_matches' holds a non-bool")?);
    }
    let source = cand.active_source(&policy, flag("sig_hit"));
    Ok(
        json!({ "permitted": policy.is_permitted(), "verified": cand.is_verified(),
               "source": format!("{source:?}") }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn registry() -> MasterRegistry {
        let mut r = MasterRegistry::default();
        r.register(&[&REGISTRY]).unwrap();
        r
    }

    fn go(tool: &str, input: Value) -> Result<Value, String> {
        dispatch(&registry(), tool, Some(&input.to_string()))
    }

    #[test]
    fn location_prompt_and_world_tools_answer() {
        let l = go(
            "join-location",
            json!({"zone":"Z","epoch":"e","zone_confidence":0.9,"x":1,"y":2}),
        )
        .unwrap();
        assert_eq!(l["qualified"], true);
        let l = go("join-location", json!({"x":1,"y":2})).unwrap();
        assert_eq!(l["qualified"], false);
        let p = go(
            "prompt-match",
            json!({"prompts":[{"id":"a","build":"b","text":"Press X"}],
                   "build":"b","text":"Press X"}),
        )
        .unwrap();
        assert_eq!(p["id"], "a");
        let w = go(
            "world-influences",
            json!({"own":[0,0,0,0],"horizon_ms":1000,"max_avoid":1,
                   "max_attract":1,"obstacles":[],"attractions":[{"id":"t","x":10,"y":0,
                   "strength":1,"source":"s","confidence":1}]}),
        )
        .unwrap();
        assert_eq!(w["influences"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn ffi_and_waypoint_tools_answer() {
        let ok = go(
            "route-validate",
            json!({"xs":[0,1],"ys":[0,1],"zs":[0,0],"clearances":[1,1]}),
        )
        .unwrap();
        assert_eq!(ok["valid"], true);
        let bad = go(
            "route-validate",
            json!({"xs":[0],"ys":[0],"zs":[0],"clearances":[-1]}),
        )
        .unwrap();
        assert_eq!(bad["valid"], false);
        let h = go("direction-heading", json!({"goal":0.5,"influences":[]})).unwrap();
        assert!(h.get("resolved").is_some());
        let w = go(
            "waypoint-feedback",
            json!({"destination":{"x":0,"y":0,"timestamp":0},
                   "max_pulse_ms":50,"poses":[{"x":0,"y":500,"timestamp":1}]}),
        )
        .unwrap();
        assert_eq!(w["decisions"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn keybind_qos_session_and_telemetry_tools_answer() {
        let k = go(
            "keybind-import",
            json!({"kind":"minecraft","text":"key_key.jump:key.keyboard.space"}),
        )
        .unwrap();
        assert_eq!(k["bindings"]["Jump"], 0x20);
        assert_eq!(
            go("qos-evaluate", json!({"gpu_pct":90,"free_vram_mb":4096})).unwrap()["decision"],
            "OffloadVlmToLan"
        );
        let s = go(
            "session-event",
            json!({"pid":1,"hwnd":2,"exe_hash":"h","profile_tag":"p",
                   "fault":{"HwndRecreated":{"new_hwnd":9}}}),
        )
        .unwrap();
        assert_eq!(s["hwnd"], 9);
        let t = go(
            "telemetry-source",
            json!({"slot":"s","pattern":"48","allow":true,"read_only":true,
                   "launch_matches":[true,true],"sig_hit":true}),
        )
        .unwrap();
        assert_eq!(t["source"], "MemoryOracle");
        let off = go(
            "telemetry-source",
            json!({"slot":"s","pattern":"48","launch_matches":[true,true],"sig_hit":true}),
        )
        .unwrap();
        assert_eq!(off["source"], "VisionFallback");
    }

    #[test]
    fn refuses_unknown_tools_bad_input_and_a_withdrawn_provider() {
        assert!(go("nope", json!({})).is_err());
        assert!(go("qos-evaluate", json!({"gpu_pct":"x"})).is_err());
        assert!(dispatch(&registry(), "qos-evaluate", None).is_err());
        assert!(dispatch(&MasterRegistry::default(), "qos-evaluate", Some("{}")).is_err());
        let args: Vec<String> = vec!["--other".into()];
        assert!(run(&args, &registry()).is_none());
    }
}
