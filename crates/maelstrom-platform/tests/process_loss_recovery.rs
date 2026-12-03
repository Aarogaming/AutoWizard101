//! Subprocess process-loss recovery integration tests (`P-17`).
//!
//! Spawns a real child process that opens `DurableOperationScheduler` (and optionally
//! `OsGameInputLease`), writes `Queued -> Running` (`sync_all`) for `step-1`, and is forcefully
//! terminated (`TerminateProcess` via `Child::kill`) mid-operation. Verifies that a restarted
//! `RustJobDeckHost` recovers OS locks, reconciles `step-1` as `Interrupted` idempotently,
//! allocates `step-2` without touching `step-1`, and fails closed on `lease-acquire` when the
//! killed process held an unconfirmed input lease (`byte0=0x31`).

use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::Duration;

use maelstrom_platform::deck_pipe_server::RustJobDeckHost;
use maelstrom_platform::input_lease::OsGameInputLease;
use maelstrom_platform::operation_scheduler::DurableOperationScheduler;

const CHILD_DIR_ENV: &str = "MAELSTROM_P17_CHILD_DIR";
const CHILD_LEASE_ENV: &str = "MAELSTROM_P17_ACQUIRE_LEASE";
const READY_MARKER: &str = "MAELSTROM_P17_IN_OPERATION";

/// Child helper entrypoint invoked by the parent tests via `current_exe()`.
/// Returns immediately when `MAELSTROM_P17_CHILD_DIR` is unset so normal `cargo test` runs cleanly.
#[test]
fn child_hold_running_operation() {
    let Ok(dir_str) = std::env::var(CHILD_DIR_ENV) else {
        return;
    };
    let acquire_lease = std::env::var(CHILD_LEASE_ENV).as_deref() == Ok("1");
    let data_root = PathBuf::from(dir_str);

    let _lease = if acquire_lease {
        Some(OsGameInputLease::acquire("p17-child", &data_root).expect("child acquire lease"))
    } else {
        None
    };

    let mut sched = DurableOperationScheduler::open(&data_root, 1_000).expect("child open sched");
    let cancel = Arc::new(AtomicBool::new(false));
    let _ = sched.run_sequential("step-1", "deck.step", &cancel, 1_001, |_| {
        println!("{READY_MARKER}");
        let _ = std::io::stdout().flush();
        // Bounded fallback wait so an orphaned child can never linger if the parent aborts.
        std::thread::sleep(Duration::from_secs(15));
        Ok("unexpected-normal-exit".into())
    });
}

fn spawn_mid_operation_child_and_kill(data_root: &std::path::Path, acquire_lease: bool) {
    let exe = std::env::current_exe().expect("current_exe");
    let mut child = Command::new(exe)
        .args(["--exact", "child_hold_running_operation", "--nocapture"])
        .env(CHILD_DIR_ENV, data_root)
        .env(CHILD_LEASE_ENV, if acquire_lease { "1" } else { "0" })
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .expect("spawn child");

    let stdout = child.stdout.take().expect("child stdout");
    let mut reader = BufReader::new(stdout);
    let mut saw_ready = false;
    let mut line = String::new();
    while reader.read_line(&mut line).expect("read child stdout") > 0 {
        if line.trim() == READY_MARKER {
            saw_ready = true;
            break;
        }
        line.clear();
    }
    assert!(
        saw_ready,
        "child exited before signaling mid-operation readiness"
    );

    // While the child is live inside `step-1`, a second host on the same root must fail closed.
    let concurrent = RustJobDeckHost::open(data_root, None, None, 1_500);
    assert!(
        concurrent.is_err(),
        "concurrent host open must fail while live child holds scheduler.lock"
    );

    // Force-terminate the child process mid-operation (`TerminateProcess` on Windows).
    child.kill().expect("kill child mid-operation");
    let status = child.wait().expect("wait killed child");
    assert!(
        !status.success(),
        "killed child must report abnormal exit status, got {status:?}"
    );
}

#[test]
fn process_loss_mid_operation_reconciles_interrupted_and_advances_operation_ids() {
    let tmp = tempfile::tempdir().expect("tempdir");
    spawn_mid_operation_child_and_kill(tmp.path(), false);

    // 1. Restarted host acquires OS lock, reconciles step-1 as Interrupted, and advances to step-2.
    {
        let mut host = RustJobDeckHost::open(tmp.path(), None, None, 2_000).expect("restart 1");

        let status: serde_json::Value =
            serde_json::from_str(&host.handle_command(r#"{"command":"status"}"#, 2_001))
                .expect("status");
        assert_eq!(status["ok"], true);
        assert_eq!(status["steps_executed"], 1);
        assert_eq!(status["reconciled_interrupted_count"], 1);
        assert_eq!(status["damaged_journal_count"], 0);

        let rec: serde_json::Value = serde_json::from_str(
            &host.handle_command(r#"{"command":"reconciled-interrupted"}"#, 2_002),
        )
        .expect("reconciled");
        assert_eq!(rec["ok"], true);
        assert_eq!(rec["interrupted"], serde_json::json!(["step-1"]));
        assert_eq!(rec["damaged"], serde_json::json!([]));

        let j1: serde_json::Value = serde_json::from_str(
            &host.handle_command(r#"{"command":"journal","operation_id":"step-1"}"#, 2_003),
        )
        .expect("journal step-1");
        assert_eq!(j1["ok"], true);
        let entries1 = j1["entries"].as_array().expect("entries array");
        assert_eq!(entries1.len(), 3, "{j1}");
        assert_eq!(entries1[0]["state"], "queued");
        assert_eq!(entries1[1]["state"], "running");
        assert_eq!(entries1[2]["state"], "interrupted");
        assert_eq!(entries1[2]["detail"], "reconciled-interrupted-on-startup");

        let step2: serde_json::Value =
            serde_json::from_str(&host.handle_command(r#"{"command":"step"}"#, 2_004))
                .expect("step 2");
        assert_eq!(step2["ok"], true, "{step2}");
        assert_eq!(step2["operation_id"], "step-2");
        assert_eq!(step2["state"], "succeeded");

        // step-1 journal remains untouched after step-2 completes.
        let j1_after: serde_json::Value = serde_json::from_str(
            &host.handle_command(r#"{"command":"journal","operation_id":"step-1"}"#, 2_005),
        )
        .expect("journal step-1 after");
        assert_eq!(j1_after["entries"].as_array().map(Vec::len), Some(3));
    }

    // 2. Second restart is idempotent: step-1 is already terminal Interrupted and not re-appended.
    {
        let mut host2 = RustJobDeckHost::open(tmp.path(), None, None, 3_000).expect("restart 2");
        let rec2: serde_json::Value = serde_json::from_str(
            &host2.handle_command(r#"{"command":"reconciled-interrupted"}"#, 3_001),
        )
        .expect("reconciled 2");
        assert_eq!(rec2["interrupted"], serde_json::json!([]));
        assert_eq!(rec2["damaged"], serde_json::json!([]));

        let j1_second: serde_json::Value = serde_json::from_str(
            &host2.handle_command(r#"{"command":"journal","operation_id":"step-1"}"#, 3_002),
        )
        .expect("journal step-1 second");
        assert_eq!(j1_second["entries"].as_array().map(Vec::len), Some(3));
    }
}

#[test]
fn process_loss_while_holding_input_lease_blocks_lease_reacquire_fail_closed() {
    let tmp = tempfile::tempdir().expect("tempdir");
    spawn_mid_operation_child_and_kill(tmp.path(), true);

    let mut host = RustJobDeckHost::open(tmp.path(), None, None, 2_000).expect("restart leased");

    let rec: serde_json::Value = serde_json::from_str(
        &host.handle_command(r#"{"command":"reconciled-interrupted"}"#, 2_001),
    )
    .expect("reconciled");
    assert_eq!(rec["interrupted"], serde_json::json!(["step-1"]));

    // Because TerminateProcess prevented Drop from disarming game-input.lock byte 0 (0x31 = '1'),
    // acquiring a fresh input lease MUST fail closed until operator recovery confirms cleanup.
    let lease_resp: serde_json::Value = serde_json::from_str(&host.handle_command(
        r#"{"command":"lease-acquire","owner":"restarted-host"}"#,
        2_002,
    ))
    .expect("lease-acquire");
    assert_eq!(lease_resp["ok"], false, "{lease_resp}");
    let err = lease_resp["error"].as_str().unwrap_or("");
    assert!(
        err.contains("unconfirmed prior input ownership"),
        "expected fail-closed unconfirmed lease error, got: {lease_resp}"
    );

    // Observe-only step still advances cleanly to step-2 without touching step-1.
    let step2: serde_json::Value =
        serde_json::from_str(&host.handle_command(r#"{"command":"step"}"#, 2_003))
            .expect("observe step 2");
    assert_eq!(step2["ok"], true, "{step2}");
    assert_eq!(step2["operation_id"], "step-2");
}
