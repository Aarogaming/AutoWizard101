//! Offline inspection commands over saved files: hand-hover tracking, causal solving, frame
//! digests and Wizard101 adapter admission. Each answer is obtained through the data service's
//! registry, so withdrawing a provider refuses its command. No capture, process access or input.

use std::io::Read;
use std::path::Path;

use maelstrom_core::card_instance_tracker::{
    HandFrameSample, MultiFrameCardInstanceTracker, TrackHand,
};
use maelstrom_core::causal_dag::{CausalDag, CausalEdge, SolveCausal, SolveRequest};
use maelstrom_core::data_service::{CallSpec, MasterRegistry, ModuleRegistry};
use maelstrom_core::rubric_frame::{DigestFrame, FrameDigester, FrameRequest, TickRubricFrame};
use maelstrom_core::viewport_grid::GridPane3x3;
use maelstrom_reflex::pane_signature::{ComparePanes, PaneComparer, PanePair};
use serde_json::{json, Value};

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[CallSpec {
        capability: "platform.inspect.offline",
        inputs: &["command-line", "saved-files"],
        outputs: &["inspection-report"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[
        "core.cards.instance-track",
        "core.memory.causal-solve",
        "core.vision.tick-digest",
        "reflex.vision.pane-signature",
        "platform.combat.fuse-observations",
        "fallback.pet.dance-sequence",
        "w101.adapter.admission-policy",
    ],
};

/// Largest input file read; an 8K BGRA frame is about 133 MB.
const MAX_INPUT_BYTES: u64 = 140_000_000;
/// Default per-channel difference under which two panes count as alike. A starting value for a
/// person comparing saved frames, not a measured threshold; override with `--tolerance`.
const DEFAULT_PANE_TOLERANCE: u8 = 8;

/// Runs the inspection command named in `args`, or returns `None` when there is none.
pub fn run(args: &[String], registry: &MasterRegistry) -> Option<Result<Value, String>> {
    let flag = |name: &str| {
        args.iter()
            .position(|a| a == name)
            .and_then(|i| args.get(i + 1))
            .map(String::as_str)
    };
    let has = |name: &str| args.iter().any(|a| a == name);
    if has("--track-hand") {
        Some(track_hand(registry, flag("--track-hand")))
    } else if has("--solve-causal") {
        Some(solve_causal(
            registry,
            flag("--solve-causal"),
            flag("--from"),
            flag("--to"),
        ))
    } else if has("--frame-digest") {
        Some(frame_digest(
            registry,
            flag("--frame-digest"),
            flag("--against"),
            flag("--width"),
            flag("--height"),
            flag("--tolerance"),
        ))
    } else if has("--fuse-hand") {
        Some(fuse_hand(
            registry,
            flag("--fuse-hand"),
            flag("--frame"),
            flag("--width"),
            flag("--height"),
            flag("--slots"),
        ))
    } else if has("--pet-dance") {
        Some(pet_dance(registry, flag("--pet-dance"), flag("--expected")))
    } else if has("--check-adapter") {
        Some(check_adapter(registry, flag("--check-adapter")))
    } else {
        None
    }
}

fn read(path: Option<&str>, what: &str) -> Result<Vec<u8>, String> {
    let path = path.ok_or_else(|| format!("missing {what}"))?;
    let file = std::fs::File::open(Path::new(path)).map_err(|e| format!("open '{path}': {e}"))?;
    let mut bytes = Vec::new();
    file.take(MAX_INPUT_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("read '{path}': {e}"))?;
    if bytes.len() as u64 > MAX_INPUT_BYTES {
        return Err(format!("'{path}' exceeds {MAX_INPUT_BYTES} bytes"));
    }
    Ok(bytes)
}

/// A frame side in pixels. The digest samples a 16x16 grid; 8192 bounds the size arithmetic.
fn side(value: Option<&str>, name: &str) -> Result<usize, String> {
    let value = value.ok_or_else(|| format!("missing {name} <pixels>"))?;
    match value.parse::<usize>() {
        Ok(n) if (16..=8192).contains(&n) => Ok(n),
        _ => Err(format!("{name} must be 16..=8192")),
    }
}

fn refused(error: maelstrom_core::data_service::CallError) -> String {
    format!("refused by the module registry: {error:?}")
}

fn track_hand(registry: &MasterRegistry, path: Option<&str>) -> Result<Value, String> {
    let samples: Vec<HandFrameSample> =
        serde_json::from_slice(&read(path, "--track-hand <samples.json>")?)
            .map_err(|e| format!("parse hand samples: {e}"))?;
    let mut tracker = MultiFrameCardInstanceTracker::default();
    let mut verdicts = Vec::with_capacity(samples.len());
    for sample in &samples {
        verdicts.push(
            registry
                .call_mut::<TrackHand, _>(&mut tracker, sample)
                .map_err(refused)?,
        );
    }
    Ok(json!({ "frames": verdicts.len(), "verdicts": verdicts }))
}

fn solve_causal(
    registry: &MasterRegistry,
    path: Option<&str>,
    from: Option<&str>,
    to: Option<&str>,
) -> Result<Value, String> {
    let edges: Vec<CausalEdge> =
        serde_json::from_slice(&read(path, "--solve-causal <edges.json>")?)
            .map_err(|e| format!("parse causal edges: {e}"))?;
    let request = SolveRequest {
        current_state: from.ok_or("missing --from <state>")?,
        goal_state: to.ok_or("missing --to <state>")?,
    };
    let mut dag = CausalDag::default();
    for edge in edges {
        dag.add_edge(edge);
    }
    let result = registry
        .call::<SolveCausal, _>(&dag, request)
        .map_err(refused)?;
    Ok(json!({ "result": result }))
}

fn frame_digest(
    registry: &MasterRegistry,
    path: Option<&str>,
    against: Option<&str>,
    width: Option<&str>,
    height: Option<&str>,
    tolerance: Option<&str>,
) -> Result<Value, String> {
    let (width, height) = (side(width, "--width")?, side(height, "--height")?);
    let load = |path: Option<&str>| -> Result<Vec<u8>, String> {
        let bytes = read(path, "--frame-digest <frame.bgra>")?;
        if bytes.len() != width * height * 4 {
            return Err(format!(
                "frame is {} bytes; {width}x{height} BGRA needs {}",
                bytes.len(),
                width * height * 4
            ));
        }
        Ok(bytes)
    };
    let digest = |bgra: &[u8]| -> Result<TickRubricFrame, String> {
        let request = FrameRequest {
            bgra,
            width,
            height,
        };
        registry
            .call::<DigestFrame, _>(&FrameDigester, request)
            .map_err(refused)
    };
    let first = load(path)?;
    let a = digest(&first)?;
    let mut report = json!({ "digest": a });
    if against.is_some() {
        let second = load(against)?;
        let b = digest(&second)?;
        let tolerance = match tolerance {
            Some(t) => t.parse().map_err(|_| "--tolerance must be 0..=255")?,
            None => DEFAULT_PANE_TOLERANCE,
        };
        let pair = PanePair {
            first: &first,
            second: &second,
            width: width as u32,
            height: height as u32,
            tolerance,
        };
        let alike: Vec<GridPane3x3> = registry
            .call::<ComparePanes, _>(&PaneComparer, pair)
            .map_err(refused)?;
        report["against"] = json!({
            "digest": b,
            "hamming_distance": a.rubric_hamming_distance(&b),
            "tolerance": tolerance,
            "alike_panes": alike.iter().map(|p| format!("{p:?}")).collect::<Vec<_>>(),
        });
    }
    Ok(report)
}

#[cfg(feature = "w101-builtin")]
fn fuse_hand(
    registry: &MasterRegistry,
    snapshot: Option<&str>,
    frame: Option<&str>,
    width: Option<&str>,
    height: Option<&str>,
    slots: Option<&str>,
) -> Result<Value, String> {
    use crate::combat_fusion::{CombatFuser, FuseHostFrame, FuseRequest};
    use maelstrom_core::viewport_grid::NormalizedRect;

    let snapshot = Path::new(snapshot.ok_or("missing --fuse-hand <snapshot.json>")?);
    let host = crate::host_telemetry::from_snapshot_file(
        snapshot.parent().unwrap_or_else(|| Path::new(".")),
        snapshot,
    )?;
    let (width, height) = (side(width, "--width")?, side(height, "--height")?);
    let bgra = read(frame, "--frame <frame.bgra>")?;
    if bgra.len() != width * height * 4 {
        return Err(format!(
            "frame is {} bytes; {width}x{height} BGRA needs {}",
            bgra.len(),
            width * height * 4
        ));
    }
    // Each slot is [left, top, right, bottom] as fractions of the frame; a hand holds up to seven.
    let rects: Vec<[f32; 4]> = serde_json::from_slice(&read(slots, "--slots <rects.json>")?)
        .map_err(|e| format!("parse slot rectangles: {e}"))?;
    if rects.is_empty() || rects.len() > 7 {
        return Err("--slots needs 1 to 7 rectangles".into());
    }
    let rects: Vec<NormalizedRect> = rects
        .iter()
        .map(|r| NormalizedRect::new(r[0], r[1], r[2], r[3]))
        .collect();
    let request = FuseRequest {
        host: &host,
        frame: &bgra,
        width: width as u32,
        height: height as u32,
        slot_rects: &rects,
    };
    let fused = registry
        .call::<FuseHostFrame, _>(&CombatFuser, request)
        .map_err(refused)?;
    Ok(json!({
        "in_combat": fused.in_combat,
        "occupied_slots": fused.occupied_slots,
        "castable_slots": fused.castable_slots,
        "conflict": fused.conflict,
        "qualification": fused.qualification,
    }))
}

#[cfg(not(feature = "w101-builtin"))]
fn fuse_hand(
    _: &MasterRegistry,
    _: Option<&str>,
    _: Option<&str>,
    _: Option<&str>,
    _: Option<&str>,
    _: Option<&str>,
) -> Result<Value, String> {
    Err("--fuse-hand needs a build with the w101-builtin feature".into())
}

/// One saved pet-dance sample.
#[cfg(feature = "w101-builtin")]
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct DanceSample {
    time_ms: f64,
    width: u32,
    height: u32,
    phase: Option<String>,
    cue: String,
    #[serde(default = "unknown_cue")]
    fade_of: String,
    /// Absent means the sample carries no opacity reading (NaN).
    opacity: Option<f64>,
}

#[cfg(feature = "w101-builtin")]
fn unknown_cue() -> String {
    "unknown".into()
}

#[cfg(feature = "w101-builtin")]
fn pet_dance(
    registry: &MasterRegistry,
    path: Option<&str>,
    expected: Option<&str>,
) -> Result<Value, String> {
    use maelstrom_fallback::pet_dance::{
        DanceCue, DanceObservation, DancePhase, ObserveDance, PetDanceSequence,
    };

    let cue = |label: &str| -> Result<DanceCue, String> {
        [
            DanceCue::Unknown,
            DanceCue::Neutral,
            DanceCue::Up,
            DanceCue::Down,
            DanceCue::Left,
            DanceCue::Right,
            DanceCue::Fading,
        ]
        .into_iter()
        .find(|c| c.as_str() == label)
        .ok_or_else(|| format!("unknown cue '{label}'"))
    };
    let samples: Vec<DanceSample> =
        serde_json::from_slice(&read(path, "--pet-dance <samples.json>")?)
            .map_err(|e| format!("parse dance samples: {e}"))?;
    let expected = expected
        .ok_or("missing --expected <3..=7>")?
        .parse::<usize>()
        .map_err(|_| "--expected must be 3..=7")?;
    let mut sequence = PetDanceSequence::new(expected)?;
    let mut decisions = Vec::with_capacity(samples.len());
    for sample in &samples {
        let observation = DanceObservation {
            time_ms: sample.time_ms,
            size: (sample.width, sample.height),
            phase: DancePhase::parse(sample.phase.as_deref()),
            cue: cue(&sample.cue)?,
            fade_of: cue(&sample.fade_of)?,
            opacity: sample.opacity.unwrap_or(f64::NAN),
        };
        let decision = registry
            .call_mut::<ObserveDance, _>(&mut sequence, observation)
            .map_err(refused)?;
        decisions.push(json!({
            "time_ms": sample.time_ms,
            "cues": decision.cues,
            "proposals": decision.proposals,
            "reason": decision.reason,
            "rejected": decision.rejected,
        }));
    }
    // Proposals are evidence for review: this command dispatches nothing.
    Ok(json!({ "samples": decisions.len(), "decisions": decisions }))
}

#[cfg(not(feature = "w101-builtin"))]
fn pet_dance(_: &MasterRegistry, _: Option<&str>, _: Option<&str>) -> Result<Value, String> {
    Err("--pet-dance needs a build with the w101-builtin feature".into())
}

#[cfg(feature = "w101-builtin")]
fn check_adapter(registry: &MasterRegistry, tool: Option<&str>) -> Result<Value, String> {
    use maelstrom_w101::interaction_policy::{AdmitAdapter, W101InteractionPolicy};
    let tool = tool.ok_or("missing --check-adapter <tool>")?;
    // Always the UI-only default: this command cannot grant process observation.
    let blocked = registry
        .call::<AdmitAdapter, _>(&W101InteractionPolicy::ui_only(), tool)
        .map_err(refused)?;
    Ok(json!({
        "tool": tool,
        "policy": "ui-only",
        "class": format!("{:?}", W101InteractionPolicy::classify_tool(tool)),
        "permitted": blocked.is_none(),
        "block_reason": blocked,
    }))
}

#[cfg(not(feature = "w101-builtin"))]
fn check_adapter(_: &MasterRegistry, _: Option<&str>) -> Result<Value, String> {
    Err("--check-adapter needs a build with the w101-builtin feature".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data_server::MaelstromDataServer;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    fn ask(registry: &MasterRegistry, list: &[&str]) -> Result<Value, String> {
        run(&args(list), registry).expect("an inspection command")
    }

    fn registry() -> MasterRegistry {
        MaelstromDataServer::default().categorized.modules().clone()
    }

    fn file(name: &str, bytes: &[u8]) -> std::path::PathBuf {
        let path = std::env::temp_dir().join(format!("inspect-{}-{name}", std::process::id()));
        std::fs::write(&path, bytes).unwrap();
        path
    }

    #[test]
    fn commands_answer_from_saved_files_and_stop_when_the_provider_is_withdrawn() {
        let hand = file(
            "hand.json",
            br#"[{"captured_ms":1,"target_prompt_active":false,"pointer_xy":null,"slots":[
                {"instance_id":"a","card_name":null,"slot_index":0,"center_x":10.0,"top_y":10.0,
                 "height_px":200.0,"edge_strength":120.0,"chroma_score":0.5,"dimmed":false}]}]"#,
        );
        let edges = file(
            "edges.json",
            br#"[{"card_id":"walk","from_state":"a","to_state":"b","cost":1,"verified":true},
                 {"card_id":"guess","from_state":"b","to_state":"c","cost":1,"verified":false}]"#,
        );
        // Left half bright against top half bright: the digests and the corner panes differ.
        let frame = |bright: fn(usize, usize) -> bool| -> Vec<u8> {
            (0..48 * 48)
                .flat_map(|i| [if bright(i % 48, i / 48) { 220u8 } else { 20 }; 4])
                .collect()
        };
        let left = file("left.bgra", &frame(|x, _| x < 24));
        let top = file("top.bgra", &frame(|_, y| y < 24));
        let [hand, edges, left, top] = [&hand, &edges, &left, &top].map(|p| p.to_str().unwrap());

        let live = registry();
        let tracked = ask(&live, &["--track-hand", hand]).unwrap();
        assert_eq!(tracked["verdicts"][0]["hovered_instance"], "a");
        let solved = ask(
            &live,
            &["--solve-causal", edges, "--from", "a", "--to", "b"],
        )
        .unwrap();
        assert_eq!(solved["result"], json!({ "Solved": ["walk"] }));
        let unverified = ask(
            &live,
            &["--solve-causal", edges, "--from", "a", "--to", "c"],
        )
        .unwrap();
        assert!(unverified["result"].get("MissingBridge").is_some());
        let digest = [
            "--frame-digest",
            left,
            "--against",
            top,
            "--width",
            "48",
            "--height",
            "48",
        ];
        let compared = ask(&live, &digest).unwrap();
        assert!(compared["against"]["hamming_distance"].as_u64().unwrap() > 32);
        let alike = compared["against"]["alike_panes"].as_array().unwrap();
        assert!(alike.contains(&json!("TopLeft")) && alike.contains(&json!("BottomRight")));
        assert!(!alike.contains(&json!("TopRight")) && !alike.contains(&json!("BottomLeft")));
        assert!(ask(
            &live,
            &["--frame-digest", left, "--width", "64", "--height", "48"]
        )
        .is_err());

        let commands: [(&str, Vec<&str>); 4] = [
            (
                "maelstrom_core::card_instance_tracker",
                vec!["--track-hand", hand],
            ),
            (
                "maelstrom_core::causal_dag",
                vec!["--solve-causal", edges, "--from", "a", "--to", "b"],
            ),
            ("maelstrom_core::rubric_frame", digest.to_vec()),
            ("maelstrom_reflex::pane_signature", digest.to_vec()),
        ];
        for (module, command) in commands {
            let mut without = registry();
            assert!(without.unregister(module), "{module} was not registered");
            let error = ask(&without, &command).unwrap_err();
            assert!(
                error.starts_with("refused by the module registry"),
                "{error}"
            );
        }
        assert!(run(&args(&["--status"]), &live).is_none());
    }

    /// A saved dance round: `cues` shown one at a time, then the go phase.
    #[cfg(feature = "w101-builtin")]
    fn dance_round(cues: &[&str]) -> Value {
        let mut time = 0.0;
        let mut samples = Vec::new();
        let mut push = |count: usize, phase: &str, cue: &str| {
            for _ in 0..count {
                time += 50.0;
                samples.push(json!({
                    "time_ms": time, "width": 1280, "height": 720, "phase": phase, "cue": cue
                }));
            }
        };
        for cue in cues {
            push(3, "dance-watch", "neutral");
            push(5, "dance-watch", cue);
        }
        push(3, "dance-watch", "neutral");
        push(1, "dance-go", "unknown");
        Value::Array(samples)
    }

    #[cfg(feature = "w101-builtin")]
    #[test]
    fn pet_dance_replays_a_round_and_hand_fusion_reports_conflicts() {
        let round = file(
            "dance.json",
            dance_round(&["up", "left", "down"]).to_string().as_bytes(),
        );
        let round = round.to_str().unwrap();
        let live = registry();
        let done = ask(&live, &["--pet-dance", round, "--expected", "3"]).unwrap();
        let last = done["decisions"]
            .as_array()
            .unwrap()
            .last()
            .unwrap()
            .clone();
        assert_eq!(last["rejected"], false, "{last}");
        assert_eq!(
            last["proposals"],
            json!(["dance-up", "dance-left", "dance-down"])
        );
        assert!(ask(&live, &["--pet-dance", round, "--expected", "9"]).is_err());
        let mut without = registry();
        assert!(without.unregister("maelstrom_fallback::pet_dance"));
        assert!(ask(&without, &["--pet-dance", round, "--expected", "3"]).is_err());

        // The host says no combat while the frame shows an occupied, castable red slot.
        let now = chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ");
        let alias = |id: &str, kind: &str, value: &str| {
            format!(
                r#"{{"id":"{id}","dataType":"{kind}","value":{value},"quality":"fresh","targetId":"12345/67890","observedUtc":"{now}","source":"reviewed-w101-ui-tree","gameId":"wizard101"}}"#
            )
        };
        let aliases = [alias("combat.active", "BOOL", "false")].join(",");
        let snapshot = format!(
            r#"{{"schemaVersion":1,"connected":true,"facts":{{"targetId":"12345/67890","source":"reviewed-w101-ui-tree","observedUtc":"{now}","gameId":"wizard101"}},"aliases":[{aliases}],"unavailable":[]}}"#
        );
        let dir = tempfile::tempdir().unwrap();
        let snapshot_path = dir.path().join("snapshot.json");
        std::fs::write(&snapshot_path, snapshot).unwrap();
        let red = file("red.bgra", &[0u8, 0, 255, 255].repeat(32 * 32));
        let slots = file("slots.json", b"[[0.0, 0.0, 1.0, 1.0]]");
        let command = |slots: &str| {
            let (snapshot, red) = (snapshot_path.to_str().unwrap(), red.to_str().unwrap());
            ask(
                &live,
                &[
                    "--fuse-hand",
                    snapshot,
                    "--frame",
                    red,
                    "--width",
                    "32",
                    "--height",
                    "32",
                    "--slots",
                    slots,
                ],
            )
        };
        let fused = command(slots.to_str().unwrap()).unwrap();
        assert_eq!(fused["conflict"], "visual-occupied-but-host-not-in-combat");
        assert_eq!(fused["in_combat"], false);
        assert_eq!(fused["castable_slots"], 1);
        let none = file("none.json", b"[]");
        assert!(command(none.to_str().unwrap()).is_err());
        let mut without = registry();
        assert!(without.unregister("maelstrom_platform::combat_fusion"));
        let (snap, red) = (snapshot_path.to_str().unwrap(), red.to_str().unwrap());
        let slots = slots.to_str().unwrap();
        let refused = ask(
            &without,
            &[
                "--fuse-hand",
                snap,
                "--frame",
                red,
                "--width",
                "32",
                "--height",
                "32",
                "--slots",
                slots,
            ],
        );
        assert!(refused
            .unwrap_err()
            .starts_with("refused by the module registry"));
    }

    #[cfg(feature = "w101-builtin")]
    #[test]
    fn adapter_check_stays_ui_only() {
        let live = registry();
        let offline = ask(&live, &["--check-adapter", "wizdiff"]).unwrap();
        assert_eq!(offline["permitted"], true);
        for tool in ["wiztype", "deimos", "unheard-of"] {
            assert_eq!(
                ask(&live, &["--check-adapter", tool]).unwrap()["permitted"],
                false
            );
        }
        let mut without = registry();
        assert!(without.unregister("maelstrom_w101::interaction_policy"));
        assert!(ask(&without, &["--check-adapter", "wizdiff"]).is_err());
    }
}
