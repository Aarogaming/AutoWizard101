#![cfg(windows)]
use maelstrom_platform::deck_pipe_server::pipe_name_for_root;
use serde_json::{json, Value};
use std::{
    fs::OpenOptions,
    io::{Read, Write},
    path::Path,
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};
/// Exit deadline for a spawned host. Without stop-file polling an idle host never exits, so the
/// bound only has to catch a hang. 2s was missed once on CI, likely while the host was still starting.
const EXIT_DEADLINE: Duration = Duration::from_secs(10);

struct Host(Child);
impl Host {
    fn start(root: &Path) -> Self {
        Self(
            Command::new(env!("CARGO_BIN_EXE_maelstrom-runner"))
                .arg("--serve-pipe")
                .arg(root)
                .stdout(Stdio::null())
                .spawn()
                .unwrap(),
        )
    }
}
impl Drop for Host {
    fn drop(&mut self) {
        let _ = self.0.kill();
        self.0.wait().unwrap();
    }
}
fn call(pipe: &str, req: Value) -> Value {
    let start = Instant::now();
    let mut f = loop {
        match OpenOptions::new().read(true).write(true).open(pipe) {
            Ok(f) => break f,
            Err(e) => {
                assert!(start.elapsed() < Duration::from_secs(10), "{e}");
                thread::sleep(Duration::from_millis(2));
            }
        }
    };
    let mut packet = Vec::new();
    let b = serde_json::to_vec(&req).unwrap();
    packet.extend((b.len() as u32).to_le_bytes());
    packet.extend(b);
    f.write_all(&packet).unwrap();
    let mut size = [0; 4];
    f.read_exact(&mut size).unwrap();
    let mut b = vec![0; u32::from_le_bytes(size) as usize];
    f.read_exact(&mut b).unwrap();
    serde_json::from_slice(&b).unwrap()
}
fn exercise(legacy: bool) {
    let root = tempfile::tempdir().unwrap();
    let p = pipe_name_for_root(root.path());
    let r = format!("{p}-observations");
    let source = json!({"game_id":"fixture","provider_id":"label","target_pid":1,"target_hwnd":2});
    let arm = || {
        call(
            &p,
            json!({"command":"observe-label-once","id":"wait","source":source,"label":"Ready"}),
        )
    };
    let send = |ms: u64, h: u64, label: &str| {
        call(
            &p,
            json!({"command":"data-ingest-adapter-snapshot","snapshot":{"identity":{"game_id":"fixture","provider_id":"label","target_pid":1,"target_hwnd":h,"observation_id":format!("{ms}-{h}"),"provider_present":true,"captured_ms":ms},"active_ui_prompt":label}}),
        )
    };
    let history = || call(&r, json!({"command":"since","after":0}));
    let context = || {
        call(
            &p,
            json!({"command":"data-subscriber-readback","subscriber_id":"verifier"}),
        )
    };
    let latest = || call(&r, json!({"command":"latest","source":source}));
    let h = Host::start(root.path());
    assert_eq!(arm()["ok"], true);
    assert_eq!(send(100, 2, "Waiting")["ok"], true);
    drop(h);
    if legacy {
        rusqlite::Connection::open(root.path().join("resident-observations.sqlite"))
            .unwrap()
            .execute("DROP TABLE ingest_marks", [])
            .unwrap();
    }
    let h = Host::start(root.path());
    assert_eq!(latest(), json!({"ok":true,"latest":null}));
    assert!(arm()["completed_seq"].is_null());
    assert_eq!(send(110, 3, "Ready")["ok"], true);
    let before = (context(), latest(), history(), arm());
    assert_eq!(before.0["ok"], true);
    assert_eq!(before.2["records"].as_array().unwrap().len(), 2);
    assert!(before.3["completed_seq"].is_null());
    let late = send(99, 2, "Ready");
    assert_eq!(late["ok"], false);
    assert!(late.to_string().contains("stale observation"));
    assert_eq!((context(), latest(), history(), arm()), before);
    assert_eq!(send(120, 2, "Ready")["ok"], true);
    let complete = arm();
    assert_eq!(complete["completed_seq"], 3);
    assert_eq!(latest()["latest"]["seq"], 3);
    assert_eq!(history()["records"].as_array().unwrap().len(), 3);
    assert_eq!(send(120, 2, "Ready")["ok"], false);
    assert_eq!(arm(), complete);
    drop(h);
    let _h = Host::start(root.path());
    assert_eq!(arm(), complete);
    assert_eq!(send(120, 2, "Ready")["ok"], false);
    assert_eq!(history()["records"].as_array().unwrap().len(), 3);
    println!("legacy={legacy}: 99 rejected, service/latest/history/card invariant; 120 yielded sole receipt seq 3, duplicate rejected before and after restart");
}
#[test]
fn crash_restores_ordering_without_restoring_facts() {
    exercise(false)
}
#[test]
fn existing_recorder_upgrades_before_accepting_observations() {
    exercise(true)
}

#[test]
fn idle_serve_pipe_exits_quiescently_on_stop_file_without_client_and_executes_no_post_stop_command()
{
    let root = tempfile::tempdir().unwrap();
    let stop_file = root.path().join("resident.stop");
    let pipe = pipe_name_for_root(root.path());

    // 1. Completely idle --serve-pipe host with zero client traffic must exit promptly when
    //    `--stop-file` appears, without requiring a wake-up pipe request.
    let mut idle_child = Command::new(env!("CARGO_BIN_EXE_maelstrom-runner"))
        .arg("--serve-pipe")
        .arg(root.path())
        .arg("--stop-file")
        .arg(&stop_file)
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    thread::sleep(Duration::from_millis(200));
    assert!(
        idle_child.try_wait().unwrap().is_none(),
        "idle host should remain alive before stop-file is created"
    );
    let t0 = Instant::now();
    std::fs::write(&stop_file, b"stop").unwrap();
    let status = loop {
        if let Some(st) = idle_child.try_wait().unwrap() {
            break st;
        }
        if t0.elapsed() >= EXIT_DEADLINE {
            let _ = idle_child.kill();
            let _ = idle_child.wait();
            panic!(
                "idle --serve-pipe host did not exit before the deadline after stop-file creation without a client"
            );
        }
        thread::sleep(Duration::from_millis(15));
    };
    assert!(
        status.success(),
        "idle host exited with non-zero status: {status}"
    );

    // 2. Host that served a real request and then went idle must also exit quiescently on
    //    `--stop-file` without a wake-up client, and must not execute any post-stop command.
    std::fs::remove_file(&stop_file).unwrap();
    let mut active_child = Command::new(env!("CARGO_BIN_EXE_maelstrom-runner"))
        .arg("--serve-pipe")
        .arg(root.path())
        .arg("--stop-file")
        .arg(&stop_file)
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let first = call(
        &pipe,
        json!({
            "command": "data-ingest-adapter-snapshot",
            "snapshot": {
                "identity": {
                    "game_id": "fixture",
                    "provider_id": "label",
                    "target_pid": 1,
                    "target_hwnd": 2,
                    "observation_id": "pre-stop-100",
                    "provider_present": true,
                    "captured_ms": 100
                },
                "active_ui_prompt": "Ready"
            }
        }),
    );
    assert_eq!(first["ok"], true, "{first}");

    thread::sleep(Duration::from_millis(150));
    let t1 = Instant::now();
    std::fs::write(&stop_file, b"stop").unwrap();
    let status2 = loop {
        if let Some(st) = active_child.try_wait().unwrap() {
            break st;
        }
        if t1.elapsed() >= EXIT_DEADLINE {
            let _ = active_child.kill();
            let _ = active_child.wait();
            panic!("active-then-idle --serve-pipe host did not exit before the deadline after stop-file");
        }
        thread::sleep(Duration::from_millis(15));
    };
    assert!(
        status2.success(),
        "active-then-idle host exited with non-zero status: {status2}"
    );

    // 3. Starting with an existing stop-file must exit immediately and leave the observation
    //    store untouched (1 frame total).
    let mut pre_stopped = Command::new(env!("CARGO_BIN_EXE_maelstrom-runner"))
        .arg("--serve-pipe")
        .arg(root.path())
        .arg("--stop-file")
        .arg(&stop_file)
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let t2 = Instant::now();
    let status3 = loop {
        if let Some(st) = pre_stopped.try_wait().unwrap() {
            break st;
        }
        if t2.elapsed() >= EXIT_DEADLINE {
            let _ = pre_stopped.kill();
            let _ = pre_stopped.wait();
            panic!("pre-stopped --serve-pipe host did not exit immediately");
        }
        thread::sleep(Duration::from_millis(15));
    };
    assert!(status3.success(), "pre-stopped host failed: {status3}");
    let conn =
        rusqlite::Connection::open(root.path().join("resident-observations.sqlite")).unwrap();
    let frame_count: i64 = conn
        .query_row("SELECT COUNT(*) FROM frames", [], |r| r.get(0))
        .unwrap();
    assert_eq!(frame_count, 1, "no post-stop command may execute or record");
}

#[test]
fn resident_observations_endpoint_serves_multi_topic_resources_actions_and_governance() {
    let root = tempfile::tempdir().unwrap();
    let p = pipe_name_for_root(root.path());
    let r = format!("{p}-observations");

    let h = Host::start(root.path());

    // 1. Before any live update, topics-latest must return null for all 4 topics (no boot defaults).
    let initial = call(&r, json!({"command": "topics-latest"}));
    assert_eq!(initial["ok"], true, "{initial}");
    for topic in ["context", "resources", "actions", "governance"] {
        assert!(
            initial["topics"][topic].is_null(),
            "boot default leaked for topic {topic}: {initial}"
        );
    }

    // Unknown topic must fail closed.
    let bad_topic = call(&r, json!({"command": "topics-latest", "topic": "bogus"}));
    assert_eq!(bad_topic["ok"], false, "{bad_topic}");
    let bad_since = call(
        &r,
        json!({"command": "topics-since", "after": 0, "topic": "bogus"}),
    );
    assert_eq!(bad_since["ok"], false, "{bad_since}");

    // 2. Context + observed_vitals snapshot updates both `context` and `resources` topics
    //    and enriches the Context `frames` snapshot with `resources.observed_vitals`.
    let ingest = call(
        &p,
        json!({
            "command": "data-ingest-adapter-snapshot",
            "snapshot": {
                "identity": {
                    "game_id": "w101",
                    "provider_id": "hud-fixture",
                    "target_pid": 100,
                    "target_hwnd": 200,
                    "observation_id": "obs-vitals-1",
                    "provider_present": true,
                    "captured_ms": 5_000
                },
                "zone": "WizardCity/Commons",
                "observed_vitals": {
                    "health_ratio": 0.72,
                    "mana_ratio": 0.55
                }
            }
        }),
    );
    assert_eq!(ingest["ok"], true, "{ingest}");

    let res_latest = call(
        &r,
        json!({"command": "topics-latest", "topic": "resources"}),
    );
    assert_eq!(res_latest["ok"], true, "{res_latest}");
    assert_eq!(
        res_latest["latest"]["payload"]["observed_vitals"]["health_ratio"],
        0.72
    );
    assert_eq!(
        res_latest["latest"]["payload"]["observed_vitals"]["mana_ratio"],
        0.55
    );

    // Boot defaults riding along with the observed vitals are not served as observations.
    for key in [
        "health_ratio",
        "mana_ratio",
        "wizard_school",
        "wizard_level",
    ] {
        assert!(
            res_latest["latest"]["payload"].get(key).is_none(),
            "{key}: {res_latest}"
        );
    }

    // 3. Governance (`pause` -> `resume`) and Actions (`step`) publish into `topic_events`
    //    without polluting Context `frames`.
    assert_eq!(call(&p, json!({"command": "pause"}))["ok"], true);
    let gov_paused = call(
        &r,
        json!({"command": "topics-latest", "topic": "governance"}),
    );
    assert_eq!(gov_paused["ok"], true, "{gov_paused}");
    assert_eq!(gov_paused["latest"]["payload"]["dispatch_state"], "Paused");
    assert_eq!(gov_paused["latest"]["payload"]["may_dispatch"], false);

    assert_eq!(call(&p, json!({"command": "resume"}))["ok"], true);
    let step = call(&p, json!({"command": "step"}));
    assert_eq!(step["ok"], true, "{step}");

    let act_latest = call(&r, json!({"command": "topics-latest", "topic": "actions"}));
    assert_eq!(act_latest["ok"], true, "{act_latest}");
    assert_eq!(
        act_latest["latest"]["payload"]["last_receipt_action"],
        "deck.step"
    );
    assert_eq!(
        act_latest["latest"]["payload"]["last_receipt_accepted"],
        true
    );

    // All four topics now populated in current epoch.
    let all_latest = call(&r, json!({"command": "topics-latest"}));
    for topic in ["context", "resources", "actions", "governance"] {
        assert!(
            all_latest["topics"][topic].is_object(),
            "expected populated topic {topic}: {all_latest}"
        );
    }

    // Context `frames` still contains ONLY the 1 Context-identified observation.
    let frames_since = call(&r, json!({"command": "since", "after": 0}));
    assert_eq!(frames_since["records"].as_array().unwrap().len(), 1);
    assert_eq!(
        frames_since["records"][0]["snapshot"]["resources"]["observed_vitals"]["health_ratio"],
        0.72
    );

    // `topics-since` replays all multi-topic events in durable seq order and supports topic filters.
    let gov_history = call(
        &r,
        json!({"command": "topics-since", "after": 0, "topic": "governance"}),
    );
    assert_eq!(gov_history["ok"], true, "{gov_history}");
    let gov_recs = gov_history["records"].as_array().unwrap();
    assert_eq!(gov_recs.len(), 2, "{gov_history}");
    assert_eq!(gov_recs[0]["payload"]["dispatch_state"], "Paused");
    assert_eq!(gov_recs[1]["payload"]["dispatch_state"], "Observe");

    // 3b. Clearing context (`disconnect`) withdraws `context` from `topics-latest` (`null`) and
    //     appends a withdrawal record (`payload: null`) to `topics-since` (`P-22`).
    assert_eq!(call(&p, json!({"command": "disconnect"}))["ok"], true);
    let ctx_after_clear = call(&r, json!({"command": "topics-latest", "topic": "context"}));
    assert_eq!(ctx_after_clear["ok"], true, "{ctx_after_clear}");
    assert!(
        ctx_after_clear["latest"].is_null(),
        "cleared context must be withdrawn from topics-latest: {ctx_after_clear}"
    );
    let all_after_clear = call(&r, json!({"command": "topics-latest"}));
    assert!(
        all_after_clear["topics"]["context"].is_null(),
        "cleared context must be null in all-topics topics-latest: {all_after_clear}"
    );
    let ctx_history = call(
        &r,
        json!({"command": "topics-since", "after": 0, "topic": "context"}),
    );
    let ctx_recs = ctx_history["records"].as_array().unwrap();
    assert_eq!(ctx_recs.len(), 2, "{ctx_history}");
    assert_eq!(ctx_recs[0]["payload"]["zone"], "WizardCity/Commons");
    assert!(
        ctx_recs[1]["payload"].is_null(),
        "withdrawal event must carry null payload: {ctx_history}"
    );

    // 4. After restart, current-epoch `topics-latest` starts clean (`null` for all 4 topics)
    //    while `topics-since` retains durable history across epochs.
    drop(h);
    let _h2 = Host::start(root.path());
    let restarted_latest = call(&r, json!({"command": "topics-latest"}));
    for topic in ["context", "resources", "actions", "governance"] {
        assert!(
            restarted_latest["topics"][topic].is_null(),
            "prior-epoch {topic} must not leak into restarted topics-latest: {restarted_latest}"
        );
    }
    let restarted_history = call(&r, json!({"command": "topics-since", "after": 0}));
    assert!(
        restarted_history["records"].as_array().unwrap().len() >= 5,
        "expected durable multi-topic history across restart: {restarted_history}"
    );
}

#[test]
fn serve_pipe_opt_in_loopback_broadcast_streams_sanitized_domains_and_stops_cleanly() {
    use std::io::BufRead;

    let root = tempfile::tempdir().unwrap();
    let stop_file = root.path().join("broadcast.stop");
    let pipe = pipe_name_for_root(root.path());

    let mut child = Command::new(env!("CARGO_BIN_EXE_maelstrom-runner"))
        .arg("--serve-pipe")
        .arg(root.path())
        .arg("--stop-file")
        .arg(&stop_file)
        .arg("--broadcast-port")
        .arg("0")
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .unwrap();

    let stdout = child.stdout.take().unwrap();
    let mut reader = std::io::BufReader::new(stdout);
    let mut addr: Option<std::net::SocketAddr> = None;
    let mut line = String::new();
    while reader.read_line(&mut line).unwrap() > 0 {
        if let Some(rest) = line
            .trim()
            .strip_prefix("loopback_broadcast: read-only server listening on ")
        {
            addr = Some(rest.parse().expect("parse loopback addr"));
            break;
        }
        line.clear();
    }
    let addr = addr.expect("runner did not print loopback broadcast address");
    assert!(addr.ip().is_loopback());

    let query_tcp = |cmd: &str| -> Value {
        let mut stream = std::net::TcpStream::connect(addr).expect("connect loopback");
        writeln!(stream, "{cmd}").expect("write cmd");
        let mut resp = String::new();
        std::io::BufReader::new(stream)
            .read_line(&mut resp)
            .expect("read loopback reply");
        serde_json::from_str(&resp).expect("parse loopback json")
    };

    // 1. Fresh host withholds boot defaults on loopback broadcast.
    let before = query_tcp("domains");
    assert_eq!(before["ok"], true, "{before}");
    assert_eq!(before["read_only"], true);
    assert!(before.get("resources").is_none(), "{before}");
    assert!(before.get("context").is_none(), "{before}");

    // 2. Live vitals ingestion and pause publish to loopback broadcast with defaults stripped.
    let ingest = call(
        &pipe,
        json!({
            "command": "data-ingest-adapter-snapshot",
            "snapshot": {
                "identity": {
                    "game_id": "w101",
                    "provider_id": "hud-fixture",
                    "target_pid": 55,
                    "target_hwnd": 66,
                    "observation_id": "obs-tcp-1",
                    "provider_present": true,
                    "captured_ms": 9_000
                },
                "zone": "WizardCity/Commons",
                "observed_vitals": {
                    "health_ratio": 0.81,
                    "mana_ratio": 0.44
                }
            }
        }),
    );
    assert_eq!(ingest["ok"], true, "{ingest}");
    assert_eq!(call(&pipe, json!({"command": "pause"}))["ok"], true);

    let after = query_tcp("domains");
    assert_eq!(after["ok"], true, "{after}");
    assert_eq!(after["resources"]["observed_vitals"]["health_ratio"], 0.81);
    assert!(
        after["resources"].get("health_ratio").is_none(),
        "legacy health_ratio must not leak: {after}"
    );
    assert_eq!(after["governance"]["dispatch_state"], "Paused");
    assert_eq!(after["governance"]["may_dispatch"], false);

    // Invalid mask fails closed.
    assert_eq!(query_tcp("domains:invalid")["ok"], false);

    // 3. Stop-file exits cleanly and shuts down the loopback broadcast listener.
    std::fs::write(&stop_file, b"stop").unwrap();
    let t0 = Instant::now();
    let status = loop {
        if let Some(st) = child.try_wait().unwrap() {
            break st;
        }
        if t0.elapsed() >= Duration::from_secs(3) {
            let _ = child.kill();
            let _ = child.wait();
            panic!("host with --broadcast-port did not exit cleanly on stop-file");
        }
        thread::sleep(Duration::from_millis(15));
    };
    assert!(
        status.success(),
        "host exited with non-zero status: {status}"
    );
}

#[test]
fn live_serve_pipe_keyed_step_retry_recovers_lost_reply_and_accepts_camel_case_request_id() {
    use maelstrom_platform::deck_pipe_server::{execute_keyed_step_with_retry, KeyedStepOutcome};

    let root = tempfile::tempdir().unwrap();
    let pipe = pipe_name_for_root(root.path());
    let _host = Host::start(root.path());

    // 1. Live named-pipe transport retry: attempt 1 sends the real keyed step frame, waits for
    //    step-1/journal.jsonl to reach terminal state, then closes the pipe without reading the
    //    reply. Attempt 2 retries with the EXACT same request_id and gets `replayed: true`.
    let mut attempts = 0usize;
    let outcome = execute_keyed_step_with_retry("live-retry-key-1", 3, |payload| {
        attempts += 1;
        if attempts == 1 {
            let start = Instant::now();
            let mut f = loop {
                match OpenOptions::new().read(true).write(true).open(&pipe) {
                    Ok(f) => break f,
                    Err(e) => {
                        assert!(start.elapsed() < Duration::from_secs(10), "{e}");
                        thread::sleep(Duration::from_millis(2));
                    }
                }
            };
            let b = payload.as_bytes();
            let mut packet = Vec::with_capacity(4 + b.len());
            packet.extend((b.len() as u32).to_le_bytes());
            packet.extend(b);
            f.write_all(&packet).unwrap();
            let _ = f.flush();
            // Wait until host durably wrote step-1 journal, then drop pipe without reading reply.
            let j1 = root.path().join("operations/step-1/journal.jsonl");
            let wait_start = Instant::now();
            while !j1.is_file()
                || std::fs::read_to_string(&j1)
                    .unwrap_or_default()
                    .lines()
                    .count()
                    < 3
            {
                assert!(
                    wait_start.elapsed() < Duration::from_secs(5),
                    "step-1 journal never finished"
                );
                thread::sleep(Duration::from_millis(5));
            }
            drop(f);
            return Err("simulated-lost-pipe-reply".into());
        }
        let req: Value = serde_json::from_str(payload).unwrap();
        Ok(call(&pipe, req).to_string())
    })
    .expect("keyed step retry");

    assert_eq!(attempts, 2);
    assert_eq!(
        outcome,
        KeyedStepOutcome::Completed {
            operation_id: "step-1".into(),
            request_id: "live-retry-key-1".into(),
            state: "succeeded".into(),
            replayed: true,
        }
    );
    assert!(
        !root.path().join("operations/step-2/journal.jsonl").exists(),
        "lost-reply retry must not create step-2"
    );

    // 2. CamelCase `requestId` (as sent by JobDeckWire / maelstrom_deck_client.py) is accepted
    //    by both `lookup-request` and `step` on the live resident host.
    let lookup_camel = call(
        &pipe,
        json!({"command": "lookup-request", "requestId": "live-retry-key-1"}),
    );
    assert_eq!(lookup_camel["ok"], true, "{lookup_camel}");
    assert_eq!(lookup_camel["found"], true);
    assert_eq!(lookup_camel["operation_id"], "step-1");

    let replay_camel = call(
        &pipe,
        json!({"command": "step", "requestId": "live-retry-key-1"}),
    );
    assert_eq!(replay_camel["ok"], true, "{replay_camel}");
    assert_eq!(replay_camel["operation_id"], "step-1");
    assert_eq!(replay_camel["replayed"], true);

    // Conflicting snake_case and camelCase keys fail closed.
    let conflict = call(
        &pipe,
        json!({"command": "step", "request_id": "key-a", "requestId": "key-b"}),
    );
    assert_eq!(conflict["ok"], false, "{conflict}");
}

#[test]
fn resident_serve_pipe_answers_bridge_read_only_commands_and_projects_live_observed_facts() {
    use std::time::{SystemTime, UNIX_EPOCH};

    let root = tempfile::tempdir().unwrap();
    let pipe = pipe_name_for_root(root.path());
    let _host = Host::start(root.path());

    // 1. All 4 maelstrom-bridge read-only commands must carry schemaVersion=1 and result.
    for cmd in ["capabilities", "catalog", "state", "snapshot"] {
        let reply = call(&pipe, json!({"command": cmd, "arguments": {}}));
        assert_eq!(reply["schemaVersion"], 1, "{cmd}: {reply}");
        assert_eq!(reply["ok"], true, "{cmd}: {reply}");
        assert!(reply["error"].is_null(), "{cmd}: {reply}");
        assert!(reply["result"].is_object(), "{cmd}: {reply}");
    }

    // Idle host snapshot reports disconnected with zero projected aliases.
    let idle = call(&pipe, json!({"command": "snapshot", "arguments": {}}));
    assert_eq!(idle["result"]["connected"], false, "{idle}");
    assert!(idle["result"]["facts"].is_null(), "{idle}");
    assert_eq!(idle["result"]["aliases"].as_array().unwrap().len(), 0);

    // 2. Ingest a fresh target-attributed observation using current wall-clock UTC ms so
    //    `maelstrom-bridge` freshness (<= 2s) accepts it live over the named pipe.
    let now_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64;
    let ingested = call(
        &pipe,
        json!({
            "command": "data-ingest-adapter-snapshot",
            "snapshot": {
                "identity": {
                    "observation_id": "bridge-live-1",
                    "game_id": "wizard101",
                    "provider_id": "resident-test",
                    "provider_present": true,
                    "target_pid": 4242,
                    "target_hwnd": 8192,
                    "captured_ms": now_ms
                },
                "zone": "WizardCity/WC_Hub",
                "position": [12.5, -4.25, 100.0],
                "booleans": { "in_combat": false }
            }
        }),
    );
    assert_eq!(ingested["ok"], true, "{ingested}");

    let live = call(&pipe, json!({"command": "snapshot", "arguments": {}}));
    assert_eq!(live["schemaVersion"], 1, "{live}");
    assert_eq!(live["ok"], true, "{live}");
    assert_eq!(live["result"]["connected"], true, "{live}");
    assert_eq!(live["result"]["facts"]["targetId"], "hwnd:8192:pid:4242");
    assert_eq!(live["result"]["facts"]["gameId"], "wizard101");
    assert_eq!(live["result"]["facts"]["source"], "resident-test");
    assert_eq!(
        live["result"]["aliases"].as_array().unwrap().len(),
        5,
        "{live}"
    );

    // Under `w101-builtin`, exercise the real `maelstrom-fallback` pipe client directly against
    // this live `maelstrom-runner --serve-pipe` subprocess.
    #[cfg(feature = "w101-builtin")]
    {
        use std::sync::{atomic::AtomicBool, Arc};
        let state = maelstrom_fallback::maelstrom_bridge::poll_snapshot_blocking(
            root.path().to_path_buf(),
            Arc::new(AtomicBool::new(false)),
        )
        .expect("live maelstrom-fallback bridge poll_snapshot_blocking");
        assert!(state.connected);
        assert_eq!(state.zone_name.as_deref(), Some("WizardCity/WC_Hub"));
        assert_eq!(state.combat_active, Some(false));
        assert_eq!(state.position, Some([12.5, -4.25, 100.0]));
        assert_eq!(state.health_current, None);
    }
}
