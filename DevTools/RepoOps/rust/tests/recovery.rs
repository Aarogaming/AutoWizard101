use serde_json::Value;
use std::{
    env, fs,
    io::Write,
    path::Path,
    process::{Command, Stdio},
};
fn invoke(root: &Path, op: &str, args: &[&str], token: &str, expected: bool) -> Value {
    let mut child = Command::new(env!("CARGO_BIN_EXE_maelstrom-live-queue"))
        .arg(op)
        .arg(root)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    if !token.is_empty() {
        writeln!(child.stdin.take().unwrap(), "{token}").unwrap();
    }
    let out = child.wait_with_output().unwrap();
    assert_eq!(
        out.status.success(),
        expected,
        "{op}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    if expected {
        serde_json::from_slice(&out.stdout).unwrap()
    } else {
        assert!(out.stdout.is_empty());
        Value::Null
    }
}
#[test]
fn restart_finish_release_on_snapshot() {
    let repo =
        env::var("MAELSTROM_QUEUE_SOURCE").expect("set the source checkout for this qualification");
    let root = std::env::temp_dir().join(format!(
        "maelstrom-queue-qualification-{}",
        std::process::id()
    ));
    fs::create_dir(&root).unwrap();
    fs::create_dir_all(root.join(".local/repo-ops")).unwrap();
    fs::create_dir_all(root.join("docs/coordination")).unwrap();
    let dest = root.join(".local/repo-ops/queue.sqlite3");
    invoke(
        Path::new(&repo),
        "snapshot",
        &[dest.to_str().unwrap()],
        "",
        true,
    );
    let path = root.join("docs/coordination/PIPELINE.md");
    let mut pipeline =
        fs::read_to_string(Path::new(&repo).join("docs/coordination/PIPELINE.md")).unwrap();
    fs::write(&path, &pipeline).unwrap();
    let original = invoke(&root, "list", &[], "", true);
    assert!(
        original["controller"].is_null(),
        "snapshot contains a reservation; leave it intact"
    );
    let baseline = rusqlite::Connection::open_with_flags(
        Path::new(&repo).join(".local/repo-ops/queue.sqlite3"),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap();
    let mut shared_matches = 0;
    for job in original["ready"].as_array().unwrap() {
        let rev: Result<String, _> = baseline.query_row(
            "SELECT rev FROM jobs WHERE id=?",
            [job["id"].as_str().unwrap()],
            |r| r.get(0),
        );
        if rev.as_deref().ok() == job["rev"].as_str() {
            shared_matches += 1;
        }
    }
    println!(
        "Matched {shared_matches} ready-item revision hashes already recorded by the shared queue."
    );
    let id = "P-98765001";
    let other = "P-98765002";
    for key in [id, other] {
        assert!(!pipeline.contains(key));
        pipeline.push_str(&format!(
            "\n## {key} disposable fixture\nStage: ready-for-live\nBuild one\nCodex result:\n"
        ));
    }
    fs::write(&path, &pipeline).unwrap();
    let claim = invoke(&root, "claim", &[id, "codex"], "", true);
    let token = claim["token"].as_str().unwrap();
    invoke(&root, "claim", &[other, "contender"], "", false);
    invoke(&root, "recover", &["codex"], "incorrect", false);
    invoke(&root, "release", &["other"], token, false);
    let recovered = invoke(&root, "recover", &["codex"], token, true);
    assert_eq!(recovered["revision"], claim["revision"]);
    assert_eq!(recovered["item"], id);
    assert_eq!(recovered["eligible"], true);
    invoke(&root, "finish", &["codex"], token, false);
    invoke(
        &root,
        "finish",
        &["codex", "record:disposable-restart"],
        token,
        true,
    );
    invoke(
        &root,
        "finish",
        &["codex", "record:duplicate"],
        token,
        false,
    );
    let second = invoke(&root, "claim", &[other, "codex"], "", true);
    let second_token = second["token"].as_str().unwrap();
    fs::write(
        &path,
        pipeline.replace(
            &format!("{other} disposable fixture\nStage: ready-for-live\nBuild one"),
            &format!("{other} disposable fixture\nStage: ready-for-live\nBuild two"),
        ),
    )
    .unwrap();
    assert_eq!(
        invoke(&root, "recover", &["codex"], second_token, true)["eligible"],
        false
    );
    invoke(
        &root,
        "finish",
        &["codex", "record:stale"],
        second_token,
        false,
    );
    invoke(&root, "release", &["codex"], second_token, true);
    let after = invoke(&root, "list", &[], "", true);
    assert!(after["controller"].is_null());
    let ready = after["ready"].as_array().unwrap();
    assert!(ready.iter().any(|r| r["id"] == other));
    assert!(!ready.iter().any(|r| r["id"] == id));
    let history = invoke(&root, "history", &[], "", true);
    let events = history.as_array().unwrap();
    let finishes: Vec<_> = events
        .iter()
        .filter(|e| e["event"] == "finish" && e["id"] == id)
        .collect();
    assert_eq!(finishes.len(), 1);
    assert_eq!(finishes[0]["detail"], "record:disposable-restart");
    assert_eq!(
        events
            .iter()
            .filter(|e| e["event"] == "release" && e["id"] == other)
            .count(),
        1
    );
    println!("Snapshot retained at {}. Verified recovery in a fresh process, exactly one finish receipt, and one release after revision drift.",dest.display());
}
