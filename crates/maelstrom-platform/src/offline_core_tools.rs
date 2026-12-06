//! Offline commands over five small core/W101 modules: binary packet round trip, local-socket
//! line loopback, trace-ID minting, gameplay-pause clock replay and PvE challenge predicates.
//! Every answer is obtained through the data service's registry, so withdrawing a provider
//! refuses its command. No capture, process access, input or remote network; the one socket
//! used is a private in-process loopback.

use maelstrom_core::binary_bus::{BinaryCodec, RoundTripPacket, SidecarTelemetryPacket};
use maelstrom_core::data_service::{CallError, CallSpec, MasterRegistry, ModuleRegistry};
use maelstrom_core::gameplay_pause_clock::{
    ClockReplayer, ReplayRequest, ReplayScenes, SceneSample,
};
use maelstrom_core::ipc_bus::{LoopbackBus, LoopbackLine};
use maelstrom_core::trace_context::{MintRequest, MintTrace, TraceMinter};
use serde_json::{json, Value};

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[CallSpec {
        capability: "platform.inspect.core-tools",
        inputs: &["command-line"],
        outputs: &["inspection-report"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[
        "core.telemetry.binary-codec",
        "core.transport.local-lines",
        "core.trace.correlation-ids",
        "core.clock.gameplay-pause-replay",
        "w101.combat.pve-challenge-predicates",
    ],
};

fn refused(error: CallError) -> String {
    format!("refused by the module registry: {error:?}")
}

/// Runs the command named in `args`, or returns `None` when there is none.
pub fn run(args: &[String], registry: &MasterRegistry) -> Option<Result<Value, String>> {
    let flag = |name: &str| {
        args.iter()
            .position(|a| a == name)
            .and_then(|i| args.get(i + 1))
            .map(String::as_str)
    };
    let has = |name: &str| args.iter().any(|a| a == name);
    if has("--packet-roundtrip") {
        Some(packet_roundtrip(registry, flag("--packet-roundtrip")))
    } else if has("--loopback-line") {
        Some(loopback_line(registry, flag("--loopback-line")))
    } else if has("--mint-trace") {
        Some(mint_trace(
            registry,
            flag("--mint-trace"),
            flag("--source"),
            flag("--at-ms"),
        ))
    } else if has("--replay-clock") {
        Some(replay_clock(
            registry,
            flag("--replay-clock"),
            flag("--pause-ms"),
            flag("--play-ms"),
        ))
    } else if has("--challenge") {
        Some(challenge(
            registry,
            flag("--challenge"),
            flag("--arg"),
            flag("--arg2"),
        ))
    } else {
        None
    }
}

/// Parses a decimal into a bounded `u64`.
fn num(value: Option<&str>, name: &str) -> Result<u64, String> {
    value
        .ok_or_else(|| format!("missing {name}"))?
        .parse()
        .map_err(|_| format!("{name} must be an unsigned integer"))
}

/// `--packet-roundtrip "slug,mode,meter,hash"`: archive and validate a sample packet.
fn packet_roundtrip(registry: &MasterRegistry, spec: Option<&str>) -> Result<Value, String> {
    let spec = spec.ok_or("missing --packet-roundtrip slug,mode,meter,hash")?;
    let parts: Vec<&str> = spec.split(',').collect();
    let [slug, mode, meter, hash] = parts[..] else {
        return Err("expected slug,mode,meter,hash".into());
    };
    let packet = SidecarTelemetryPacket {
        schema_version: 1,
        timestamp_ms: 0,
        workspace_slug: slug.to_string(),
        drive_mode: mode.to_string(),
        primary_meter: meter.parse().map_err(|_| "meter must be a number")?,
        state_hash: hash
            .parse()
            .map_err(|_| "hash must be an unsigned integer")?,
    };
    let report = registry
        .call::<RoundTripPacket, _>(&BinaryCodec, &packet)
        .map_err(refused)??;
    Ok(json!({
        "archived_len": report.archived_len,
        "identical": report.packet == packet,
        "workspace_slug": report.packet.workspace_slug,
        "drive_mode": report.packet.drive_mode,
        "state_hash": report.packet.state_hash,
    }))
}

/// `--loopback-line <text>`: carry one line through a private in-process local socket.
fn loopback_line(registry: &MasterRegistry, line: Option<&str>) -> Result<Value, String> {
    let line = line.ok_or("missing --loopback-line <text>")?;
    let echoed = registry
        .call::<LoopbackLine, _>(&LoopbackBus, line)
        .map_err(refused)??;
    Ok(json!({ "sent": line, "received": echoed, "intact": echoed == line }))
}

/// `--mint-trace <operation> --source <s> --at-ms <ms>`: a root span and one child span.
fn mint_trace(
    registry: &MasterRegistry,
    operation: Option<&str>,
    source: Option<&str>,
    at_ms: Option<&str>,
) -> Result<Value, String> {
    let started_ms = num(at_ms, "--at-ms")?;
    let request = MintRequest {
        operation_id: operation.ok_or("missing --mint-trace <operation>")?,
        source: source.ok_or("missing --source <source>")?,
        started_ms,
        child_source: "offline-core-tools",
        child_started_ms: started_ms.saturating_add(1),
    };
    let (root, child) = registry
        .call::<MintTrace, _>(&TraceMinter, request)
        .map_err(refused)??;
    Ok(json!({
        "trace_id": root.trace_hex(),
        "root_span": root.span_hex(),
        "child_span": child.span_hex(),
        "child_parent": child.parent_span_id.map(|s| s.to_string()),
    }))
}

/// `--replay-clock "wall:state;..." --pause-ms N --play-ms N`, state one of
/// `start` (nothing seen), `load` (loading) or `play` (gameplay observed).
fn replay_clock(
    registry: &MasterRegistry,
    spec: Option<&str>,
    pause_ms: Option<&str>,
    play_ms: Option<&str>,
) -> Result<Value, String> {
    let samples = spec
        .ok_or("missing --replay-clock wall:state;...")?
        .split(';')
        .map(|item| {
            let (wall, state) = item
                .split_once(':')
                .ok_or(format!("'{item}' is not wall:state"))?;
            let wall_ms = wall
                .parse::<f64>()
                .map_err(|_| format!("bad wall time '{wall}'"))?;
            let (loading, gameplay_observed) = match state {
                "start" => (false, false),
                "load" => (true, false),
                "play" => (false, true),
                other => return Err(format!("unknown state '{other}'")),
            };
            Ok(SceneSample {
                wall_ms,
                loading,
                gameplay_observed,
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    let request = ReplayRequest {
        pause_budget_ms: num(pause_ms, "--pause-ms")? as f64,
        gameplay_budget_ms: num(play_ms, "--play-ms")? as f64,
        samples: &samples,
    };
    let state = registry
        .call::<ReplayScenes, _>(&ClockReplayer, request)
        .map_err(refused)?
        .map_err(|e| format!("clock rejected the samples: {e:?}"))?;
    Ok(json!({
        "started": state.started,
        "active_ms": state.active_ms,
        "paused_ms": state.paused_ms,
        "stop_reason": state.stop_reason,
        "gameplay_allowed": state.gameplay_allowed,
    }))
}

/// `--challenge aphrodite --arg hit|miss|unknown` or
/// `--challenge shane-vampire --arg alive|dead [--arg2 <wizard index>]`.
#[cfg(feature = "w101-builtin")]
fn challenge(
    registry: &MasterRegistry,
    which: Option<&str>,
    arg: Option<&str>,
    arg2: Option<&str>,
) -> Result<Value, String> {
    use maelstrom_w101::encounter_reactions::{
        ChallengeAnswer, ChallengePredicates, ChallengeQuery, EvaluateChallenge,
    };
    let query = match which.ok_or("missing --challenge <aphrodite|shane-vampire>")? {
        "aphrodite" => ChallengeQuery::AphroditePollinates(match arg {
            Some("hit") => Some(true),
            Some("miss") => Some(false),
            Some("unknown") => None,
            _ => return Err("--arg must be hit, miss or unknown".into()),
        }),
        "shane-vampire" => ChallengeQuery::ShaneVampireTarget {
            shane_alive: match arg {
                Some("alive") => true,
                Some("dead") => false,
                _ => return Err("--arg must be alive or dead".into()),
            },
            healing_wizard: arg2
                .map(|w| w.parse::<usize>().map_err(|_| "--arg2 must be an index"))
                .transpose()?,
        },
        other => return Err(format!("unknown challenge '{other}'")),
    };
    // Resolved-event evidence in, verdict out; nothing is proposed or dispatched.
    let answer = registry
        .call::<EvaluateChallenge, _>(&ChallengePredicates, query)
        .map_err(refused)?;
    Ok(match answer {
        ChallengeAnswer::Pollinates(v) => json!({ "pollinates": v }),
        ChallengeAnswer::VampireTarget(v) => json!({ "vampire_target": v }),
    })
}

#[cfg(not(feature = "w101-builtin"))]
fn challenge(
    _: &MasterRegistry,
    _: Option<&str>,
    _: Option<&str>,
    _: Option<&str>,
) -> Result<Value, String> {
    Err("--challenge needs a build with the w101-builtin feature".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data_server::MaelstromDataServer;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }
    fn ask(registry: &MasterRegistry, list: &[&str]) -> Result<Value, String> {
        run(&args(list), registry).expect("a core-tools command")
    }
    fn registry() -> MasterRegistry {
        MaelstromDataServer::default().categorized.modules().clone()
    }

    #[test]
    fn commands_answer_and_stop_when_the_provider_is_withdrawn() {
        let live = registry();
        let packet = ["--packet-roundtrip", "minecraft,Go,0.5,42"];
        assert_eq!(ask(&live, &packet).unwrap()["identical"], true);
        assert!(ask(&live, &["--packet-roundtrip", "x"]).is_err());
        let line = ["--loopback-line", "hello"];
        assert_eq!(ask(&live, &line).unwrap()["intact"], true);
        let trace = ["--mint-trace", "job", "--source", "host", "--at-ms", "100"];
        let minted = ask(&live, &trace).unwrap();
        assert_eq!(minted["trace_id"].as_str().unwrap().len(), 32);
        assert!(ask(
            &live,
            &["--mint-trace", "job", "--source", "h", "--at-ms", "0"]
        )
        .is_err());
        let clock = [
            "--replay-clock",
            "100:load;200:play;900:play",
            "--pause-ms",
            "500",
            "--play-ms",
            "5000",
        ];
        let state = ask(&live, &clock).unwrap();
        assert_eq!(state["gameplay_allowed"], true);
        assert_eq!(state["active_ms"], 700.0);
        let late = [
            "--replay-clock",
            "100:load;700:play",
            "--pause-ms",
            "500",
            "--play-ms",
            "5000",
        ];
        assert_eq!(
            ask(&live, &late).unwrap()["stop_reason"],
            "loading-wait-limit".to_string().as_str()
        );
        assert!(ask(
            &live,
            &[
                "--replay-clock",
                "5:play;5:play",
                "--pause-ms",
                "9",
                "--play-ms",
                "9"
            ]
        )
        .is_err());

        let commands: [(&str, &[&str]); 4] = [
            ("maelstrom_core::binary_bus", &packet),
            ("maelstrom_core::ipc_bus", &line),
            ("maelstrom_core::trace_context", &trace),
            ("maelstrom_core::gameplay_pause_clock", &clock),
        ];
        for (module, command) in commands {
            let mut without = registry();
            assert!(without.unregister(module), "{module} was not registered");
            let error = ask(&without, command).unwrap_err();
            assert!(
                error.starts_with("refused by the module registry"),
                "{error}"
            );
        }
        assert!(run(&args(&["--status"]), &live).is_none());
    }

    #[cfg(feature = "w101-builtin")]
    #[test]
    fn challenge_predicates_answer_and_can_be_withdrawn() {
        let live = registry();
        let miss = ["--challenge", "aphrodite", "--arg", "miss"];
        assert_eq!(ask(&live, &miss).unwrap()["pollinates"], true);
        let shane = [
            "--challenge",
            "shane-vampire",
            "--arg",
            "alive",
            "--arg2",
            "3",
        ];
        assert_eq!(ask(&live, &shane).unwrap()["vampire_target"], 3);
        assert!(ask(&live, &["--challenge", "nope"]).is_err());
        let mut without = registry();
        assert!(without.unregister("maelstrom_w101::encounter_reactions"));
        assert!(ask(&without, &miss).unwrap_err().starts_with("refused"));
    }
}
