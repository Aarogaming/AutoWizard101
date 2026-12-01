//! End-to-end Pure-Rust integration test verifying:
//! 1. Per-user installer staging, SHA-256 verification, and clean uninstall (`rust_installer`).
//! 2. Stateful `RustJobDeckHost` lifecycle across adapter selection, OS byte-0 lease,
//!    GlassBox `leaf-execute-sequence`, W101 fishing/gardening/hook dry-run, and cleanup verification.

use std::fs;

use maelstrom_platform::deck_pipe_server::RustJobDeckHost;
use maelstrom_platform::rust_installer::{
    stage_per_user_install, uninstall_per_user_install, verify_per_user_install,
};

#[test]
fn pure_rust_host_and_installer_end_to_end() {
    let tmp = tempfile::tempdir().expect("tempdir");

    // 1. Stage, verify, and uninstall a Pure-Rust per-user bundle.
    let src_dir = tmp.path().join("src_bin");
    let install_dir = tmp.path().join("install");
    fs::create_dir_all(&src_dir).expect("mkdir src_bin");
    let dummy_runner = src_dir.join("maelstrom-runner.exe");
    fs::write(&dummy_runner, b"RUST-NATIVE-RUNNER-PAYLOAD").expect("write dummy");

    let manifest = stage_per_user_install(
        &[(dummy_runner.as_path(), "bin/maelstrom-runner.exe")],
        &install_dir,
        "0.9.0-rust",
    )
    .expect("stage");
    assert_eq!(manifest.files.len(), 1);
    verify_per_user_install(&install_dir).expect("verify");
    let removed = uninstall_per_user_install(&install_dir).expect("uninstall");
    assert_eq!(removed.len(), 2);

    // 2. Drive RustJobDeckHost through adapter-select -> lease -> leaf-execute-sequence -> W101 -> cleanup.
    let data_dir = tmp.path().join("data");
    let games_dir = tmp.path().join("games");
    let mc_dir = games_dir.join("minecraft");
    fs::create_dir_all(&mc_dir).expect("mkdir games/minecraft");
    fs::write(
        mc_dir.join("manifest.json"),
        r#"{
            "schema_version": 1,
            "game_id": "minecraft",
            "pack_revision": "0.2.0",
            "game_build_fingerprint": "mc-1.21.4-pinned",
            "requires_functions": {
                "MoveForward": { "trigger": { "Key": 87 }, "revision": 1, "status": "Verified", "provenance": "ManualSeed" }
            }
        }"#,
    )
    .expect("write manifest");

    let mut host = RustJobDeckHost::open(&data_dir, Some(games_dir), None, 1000).expect("open host");
    assert!(host
        .handle_command(r#"{"command":"adapter-select","slug":"minecraft","require_live_ready":true}"#, 1001)
        .contains(r#""live_ready":true"#));
    assert!(host
        .handle_command(r#"{"command":"connect","hwnd":4096}"#, 1002)
        .contains(r#""ok":true"#));
    assert!(host
        .handle_command(r#"{"command":"lease-acquire","owner":"e2e-test"}"#, 1003)
        .contains(r#""ok":true"#));

    let seq = host.handle_command(
        r#"{"command":"leaf-execute-sequence","actions":["MoveForward"],"dry_run":true}"#,
        1004,
    );
    assert!(seq.contains(r#""ok":true"#) && seq.contains("simulated"));

    let fish = host.handle_command(
        r#"{"command":"w101-fishing-step","current_energy":50,"max_energy":100,"verified":true}"#,
        1005,
    );
    assert!(fish.contains(r#""ok":true"#));

    let garden = host.handle_command(r#"{"command":"w101-gardening-status"}"#, 1006);
    assert!(garden.contains(r#""ok":true"#) && garden.contains("min_energy_reserve"));

    assert!(host
        .handle_command(r#"{"command":"lease-release"}"#, 1007)
        .contains(r#""held":false"#));
    assert!(host
        .handle_command(r#"{"command":"cleanup-verify"}"#, 1008)
        .contains(r#""ok":true"#));
}
