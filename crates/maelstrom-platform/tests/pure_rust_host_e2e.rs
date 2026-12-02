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

    #[cfg(feature = "w101-builtin")]
    {
        let fish = host.handle_command(
            r#"{"command":"w101-fishing-step","current_energy":50,"max_energy":100,"verified":true}"#,
            1005,
        );
        assert!(fish.contains(r#""ok":true"#));

        let garden = host.handle_command(r#"{"command":"w101-gardening-status"}"#, 1006);
        assert!(garden.contains(r#""ok":true"#) && garden.contains("min_energy_reserve"));
    }

    assert!(host
        .handle_command(r#"{"command":"lease-release"}"#, 1007)
        .contains(r#""held":false"#));
    assert!(host
        .handle_command(r#"{"command":"cleanup-verify"}"#, 1008)
        .contains(r#""ok":true"#));
}

#[test]
fn pre_live_qualification_full_offline_chain_passes_end_to_end() {
    use maelstrom_core::decision_record::EvidenceChain;
    use maelstrom_core::maelstrom_vm::ShadowDisagreementBookmark;
    use maelstrom_core::repro_bundle::{EpisodeOutcome, EpisodeProvenanceHeader};
    use maelstrom_platform::replay_index::ReplayIndexStore;

    let tmp = tempfile::tempdir().expect("tempdir");
    let data_dir = tmp.path().join("data");
    let db_path = tmp.path().join("replay.sqlite");
    let repo_games = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(std::path::Path::parent)
        .expect("repo root")
        .join("games");

    // 1. Open host (auto-probes real hardware) and inspect hardware auto-scale plan.
    let mut host =
        RustJobDeckHost::open(&data_dir, Some(repo_games), Some(db_path.clone()), 2_000)
            .expect("open host");
    let hw = host.handle_command(r#"{"command":"hardware-profile"}"#, 2_001);
    assert!(hw.contains(r#""ok":true"#) && hw.contains(r#""autoscale_plan""#));

    // 2. Run a bounded closed-loop tick verifying AnytimeTickBudget + LoanedFramePool + MultiView.
    let rois = std::collections::BTreeMap::new();
    let frame = vec![0x7Fu8; 16 * 16 * 4];
    let tick = host.run_bounded_tick(&rois, Some((&frame, 16, 16)), 2_016);
    assert!(tick.contains(r#""ok":true"#));
    assert!(tick.contains(r#""anytime_budget""#));
    assert!(tick.contains(r#""multiview_verdict""#));
    assert!(tick.contains(r#""frame_pool""#));

    // 3. Run DST fault simulation (including SlowFrameConsumer, MissingFrame, TimeSkewedProvider).
    let dst = host.handle_command(
        r#"{"command":"dst-soak-replay","seed":777,"virtual_ticks":240}"#,
        2_032,
    );
    assert!(dst.contains(r#""ok":true"#) && dst.contains(r#""stuck_keys_remaining":0"#));

    // 4. Evaluate Split-Conformal + Page-Hinkley drift detection.
    let drift = host.handle_command(
        r#"{"command":"conformal-drift-eval","calibration_residuals":[0.01,0.02,0.015,0.025,0.018],"live_residuals":[0.012,0.019,0.014]}"#,
        2_048,
    );
    assert!(drift.contains(r#""ok":true"#) && drift.contains(r#""Stable""#));

    // 5. Populate ReplayIndexStore and export unified JSONL episode timeline.
    let store = ReplayIndexStore::open(&db_path).expect("open replay db");
    store
        .upsert_episode(
            "minecraft",
            &EpisodeProvenanceHeader {
                episode_id: "ep_prelive_1".into(),
                pack_version: "0.2.0".into(),
                game_build: "1.21".into(),
                lighting_regime: "day".into(),
                p99_latency_ms: 14.0,
                outcome: EpisodeOutcome::Success,
                bytes: 2048,
                last_accessed_ms: 2_050,
                pinned_golden: true,
            },
            None,
        )
        .expect("upsert ep");
    store
        .upsert_evidence_chain(
            "minecraft",
            "dec-prelive-1",
            &EvidenceChain {
                observation_id: "obs-1".into(),
                fact_revision: 2_055,
                proposal_id: "prop-1".into(),
                receipt_id: "rcpt-1".into(),
                outcome_id: Some("out-1".into()),
                trace_id: Some("trace-1".into()),
            },
        )
        .expect("upsert chain");
    store
        .upsert_shadow_bookmarks(
            "minecraft",
            "ep_prelive_1",
            &[ShadowDisagreementBookmark {
                timestamp_ms: 2_060.0,
                predicted_heading_rad: 0.1,
                human_heading_rad: 0.2,
                angular_error_deg: 5.7,
            }],
        )
        .expect("upsert shadow");

    let tl_req = serde_json::json!({
        "command": "replay-export-timeline",
        "db_path": db_path.to_string_lossy(),
        "workspace_slug": "minecraft",
        "episode_id": "ep_prelive_1",
    })
    .to_string();
    let tl = host.handle_command(&tl_req, 2_070);
    assert!(tl.contains(r#""ok":true"#));
    assert!(tl.contains("/episode/provenance"));
    assert!(tl.contains("/evidence/chain"));
    assert!(tl.contains("/shadow/disagreement"));
}

#[test]
fn universal_goal_build_spec_and_portfolio_eval_work_over_pipe_and_observe_mcp() {
    use maelstrom_core::universal_goal::{
        BuildPhase, BuildSpec, CapabilityStep, CapabilityVerb, EvidenceGate, ExactIdentityRef,
        GoalBudget, GoalConstraints, GoalScope, MaterialRequirement, PortfolioCandidate,
        PortfolioEvalContext, UniversalGoal, BUILD_SPEC_SCHEMA_VERSION,
    };
    use maelstrom_platform::mcp_host::{MaelstromMcpServer, McpToolPrivilege};

    let tmp = std::env::temp_dir().join("maelstrom_universal_goal_e2e");
    let _ = std::fs::remove_dir_all(&tmp);
    let mut host = RustJobDeckHost::open(&tmp, None, None, 2_000).expect("open host");
    let spec = BuildSpec {
        spec_id: "mc.wheat_farm.v1".into(),
        schema_version: BUILD_SPEC_SCHEMA_VERSION,
        workspace_id: "minecraft".into(),
        title: "Wheat Farm".into(),
        materials: vec![MaterialRequirement {
            item_id: "minecraft:wheat_seeds".into(),
            quantity: 16,
        }],
        tools: vec!["iron_hoe".into()],
        phases: vec![BuildPhase {
            phase_id: "plant".into(),
            description: "Till and plant".into(),
            steps: vec![CapabilityStep {
                verb: CapabilityVerb::Manipulate,
                adapter_capability_id: "mc.place_block".into(),
                target_label: None,
            }],
            postconditions: vec!["seeds_planted".into()],
        }],
        acceptance_predicates: vec!["seeds_planted".into()],
        failure_modes: vec![],
    };

    let req = serde_json::json!({
        "command": "build-spec-validate",
        "build_spec": spec,
        "bound_capabilities": ["mc.place_block"],
    })
    .to_string();
    let resp = host.handle_command(&req, 3_000);
    assert!(resp.contains(r#""ok":true"#));

    let cand = PortfolioCandidate {
        goal: UniversalGoal {
            goal_id: "w101.garden.1".into(),
            workspace_id: "w101".into(),
            scope: GoalScope::Activity,
            verb_steps: vec![CapabilityStep {
                verb: CapabilityVerb::Manipulate,
                adapter_capability_id: "w101.cast_garden_aoe".into(),
                target_label: None,
            }],
            exact_identity: Some(ExactIdentityRef {
                workspace_id: "w101".into(),
                entity_id: "wiz_1".into(),
                display_name: "Wiz 1".into(),
                observed_epoch_ms: 2_900,
                verified: true,
            }),
            target_predicates: vec!["garden_clean".into()],
            constraints: GoalConstraints {
                forbidden_actions: vec!["crown_shop_purchase".into()],
                locked_inventory_tags: vec![],
                require_exact_identity: true,
                require_verified_postcondition: true,
            },
            budget: GoalBudget {
                max_duration_ms: 60_000,
                max_attempts: 2,
                max_energy_cost: 40.0,
                cooldown_ms: 60_000,
            },
            evidence_gate: EvidenceGate {
                require_replay_verification: true,
                min_postcondition_confidence: 0.9,
                require_receipt_chain: true,
            },
            priority_weight: 1.0,
            is_custom_unverified: false,
        },
        soft_profile: None,
        value: 80.0,
        time_cost: 2.0,
        energy_cost: 2.0,
        risk_cost: 0.0,
        uncertainty_cost: 0.0,
        deadline_bonus: 1.0,
        cooldown_readiness_bonus: 0.0,
        last_verified_success_ms: None,
        last_failed_attempt_ms: Some(2_950),
    };
    let ctx = PortfolioEvalContext {
        now_ms: 3_000,
        active_lease_owner: None,
        safety_veto_active: false,
        recovery_hold_active: false,
    };

    let port_req = serde_json::json!({
        "command": "portfolio-schedule-eval",
        "candidates": [&cand],
        "context": &ctx,
    })
    .to_string();
    let port_resp = host.handle_command(&port_req, 3_000);
    assert!(port_resp.contains(r#""ok":true"#));
    assert!(port_resp.contains(r#""selected_goal_id":"w101.garden.1""#));

    // Verify Observe-only MCP server permits both read-only tools.
    let mcp = MaelstromMcpServer::with_privilege_ceiling(
        vec![],
        None,
        None,
        McpToolPrivilege::Observe,
    );
    let mcp_bs = mcp.validate_build_spec_sync(
        &serde_json::to_string(&spec).unwrap(),
        Some(r#"["mc.place_block"]"#),
    );
    assert!(mcp_bs.contains(r#""ok":true"#));
    let mcp_pe = mcp.evaluate_portfolio_schedule_sync(
        &serde_json::to_string(&vec![cand]).unwrap(),
        &serde_json::to_string(&ctx).unwrap(),
    );
    assert!(mcp_pe.contains(r#""selected_goal_id":"w101.garden.1""#));

    // Verify pack-driven workspace knowledge loader reads real games/w101/*.json dynamically.
    let repo_root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("crates")
        .parent()
        .expect("repo root");
    let w101_dir = repo_root.join("games").join("w101");
    let kn_req = serde_json::json!({
        "command": "data-load-workspace-knowledge",
        "game_id": "w101",
        "workspace_dir": w101_dir.to_string_lossy(),
    })
    .to_string();
    let kn_resp = host.handle_command(&kn_req, 3_010);
    assert!(kn_resp.contains(r#""ok":true"#));
    assert!(kn_resp.contains(r#""loaded_world_topology":true"#));
    assert!(kn_resp.contains(r#""loaded_combat_knowledge":true"#));

    // Compile real W101 + Minecraft workspaces with real `.wat` WASM capability sidecars
    // and execute them strictly inside `WasmAdapterHost` via `"mpck-invoke-wasm"` and MCP `Propose`.
    let games_dir = repo_root.join("games");
    let w101_mpck = tmp.join("w101_wasm.mpck");
    maelstrom_platform::mpck_tools::compile_workspace_to_mpck_file(
        &games_dir,
        "w101",
        &maelstrom_platform::mpck_tools::WorkspaceMpckCompileSpec {
            pack_id: "w101-wasm-adapter-e2e".into(),
            external_sidecars: vec![maelstrom_platform::mpck_tools::WorkspaceSidecarInput {
                blob_id: "wasm.w101_minigame".into(),
                relative_path: "sidecars/w101_minigame_adapter.wat".into(),
                license_spdx: "MIT".into(),
            }],
            ..Default::default()
        },
        &w101_mpck,
    )
    .expect("compile w101 with wat sidecar");

    let mc_mpck = tmp.join("mc_wasm.mpck");
    maelstrom_platform::mpck_tools::compile_workspace_to_mpck_file(
        &games_dir,
        "minecraft",
        &maelstrom_platform::mpck_tools::WorkspaceMpckCompileSpec {
            pack_id: "mc-wasm-adapter-e2e".into(),
            external_sidecars: vec![maelstrom_platform::mpck_tools::WorkspaceSidecarInput {
                blob_id: "wasm.mc_redstone".into(),
                relative_path: "sidecars/mc_redstone_adapter.wat".into(),
                license_spdx: "MIT".into(),
            }],
            ..Default::default()
        },
        &mc_mpck,
    )
    .expect("compile mc with wat sidecar");

    let w101_exit_resp = host.handle_command(
        &serde_json::json!({
            "command": "mpck-invoke-wasm",
            "mpck_path": w101_mpck.to_string_lossy(),
            "workspace_dir": w101_dir.to_string_lossy(),
            "blob_id": "wasm.w101_minigame",
            "payload": "4",
        })
        .to_string(),
        3_020,
    );
    assert!(w101_exit_resp.contains(r#""ok":true"#));
    assert!(w101_exit_resp.contains("ExitAfterMaxXp"));

    let w101_cont_resp = host.handle_command(
        &serde_json::json!({
            "command": "mpck-invoke-wasm",
            "mpck_path": w101_mpck.to_string_lossy(),
            "workspace_dir": w101_dir.to_string_lossy(),
            "blob_id": "wasm.w101_minigame",
            "payload": "2",
        })
        .to_string(),
        3_025,
    );
    assert!(w101_cont_resp.contains("ContinueWinning"));

    // Observe-only MCP must deny `mpck_invoke_wasm` (Propose ceiling); Propose MCP must execute Minecraft WASM!
    let denied_mcp = mcp.mpck_invoke_wasm_sync(
        &mc_mpck.to_string_lossy(),
        &games_dir.join("minecraft").to_string_lossy(),
        "wasm.mc_redstone",
        "1",
        50_000,
    );
    assert!(denied_mcp.contains("privilege_denied"));

    let propose_mcp = MaelstromMcpServer::with_privilege_ceiling(
        vec![],
        None,
        None,
        McpToolPrivilege::Propose,
    );
    let mc_ok = propose_mcp.mpck_invoke_wasm_sync(
        &mc_mpck.to_string_lossy(),
        &games_dir.join("minecraft").to_string_lossy(),
        "wasm.mc_redstone",
        "1",
        50_000,
    );
    assert!(mc_ok.contains(r#""ok":true"#));
    assert!(mc_ok.contains("FlushWater"));

    // Verify all 3 real game packs (incl. W101 gardening + Dodge survival lane WASM sidecars)
    // execute end-to-end strictly through `.mpck` + `WasmAdapterHost` with zero W101 crate deps.
    let w101_garden_mpck = tmp.join("w101_garden_wasm.mpck");
    maelstrom_platform::mpck_tools::compile_workspace_to_mpck_file(
        &games_dir,
        "w101",
        &maelstrom_platform::mpck_tools::WorkspaceMpckCompileSpec {
            pack_id: "w101-garden-wasm-e2e".into(),
            external_sidecars: vec![maelstrom_platform::mpck_tools::WorkspaceSidecarInput {
                blob_id: "wasm.w101_gardening".into(),
                relative_path: "sidecars/w101_gardening_adapter.wat".into(),
                license_spdx: "MIT".into(),
            }],
            ..Default::default()
        },
        &w101_garden_mpck,
    )
    .expect("compile w101 garden wat");
    let g_cast = propose_mcp.mpck_invoke_wasm_sync(
        &w101_garden_mpck.to_string_lossy(),
        &w101_dir.to_string_lossy(),
        "wasm.w101_gardening",
        "5",
        50_000,
    );
    assert!(g_cast.contains("CastGardenAoE"));
    let g_hold = propose_mcp.mpck_invoke_wasm_sync(
        &w101_garden_mpck.to_string_lossy(),
        &w101_dir.to_string_lossy(),
        "wasm.w101_gardening",
        "1",
        50_000,
    );
    assert!(g_hold.contains("HoldInsufficientEnergy"));

    let dodge_dir = games_dir.join("dodge");
    let dodge_mpck = tmp.join("dodge_wasm.mpck");
    maelstrom_platform::mpck_tools::compile_workspace_to_mpck_file(
        &games_dir,
        "dodge",
        &maelstrom_platform::mpck_tools::WorkspaceMpckCompileSpec {
            pack_id: "dodge-wasm-e2e".into(),
            external_sidecars: vec![maelstrom_platform::mpck_tools::WorkspaceSidecarInput {
                blob_id: "wasm.dodge_lane".into(),
                relative_path: "sidecars/dodge_lane_adapter.wat".into(),
                license_spdx: "MIT".into(),
            }],
            ..Default::default()
        },
        &dodge_mpck,
    )
    .expect("compile dodge wat");
    let d_right = propose_mcp.mpck_invoke_wasm_sync(
        &dodge_mpck.to_string_lossy(),
        &dodge_dir.to_string_lossy(),
        "wasm.dodge_lane",
        "L",
        50_000,
    );
    assert!(d_right.contains("MoveRight"));
    let d_left = propose_mcp.mpck_invoke_wasm_sync(
        &dodge_mpck.to_string_lossy(),
        &dodge_dir.to_string_lossy(),
        "wasm.dodge_lane",
        "R",
        50_000,
    );
    assert!(d_left.contains("MoveLeft"));
}

#[test]
fn full_game_neutral_rust_operations_e2e_chain() {
    use maelstrom_platform::deck_pipe_server::RustJobDeckHost;
    use maelstrom_platform::mcp_host::{MaelstromMcpServer, McpToolPrivilege};

    let tmp = tempfile::tempdir().expect("tempdir");
    let repo_root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("crates")
        .parent()
        .expect("repo root");
    let games_dir = repo_root.join("games");

    let mut host = RustJobDeckHost::open(tmp.path(), Some(games_dir.clone()), None, 128).expect("open host");

    // 1. Capabilities + hardware profile probe
    let caps = host.handle_command(r#"{"command":"capabilities"}"#, 10);
    assert!(caps.contains("dst-multi-game"));
    assert!(caps.contains("mpck-invoke-wasm"));
    let hw = host.handle_command(r#"{"command":"hardware-profile"}"#, 20);
    assert!(hw.contains(r#""ok":true"#));

    // 2. Pack & verify all 3 real games (w101, minecraft, dodge) + inspect routines + invoke WASM
    let w101_combat_mpck = tmp.path().join("w101_combat.mpck");
    maelstrom_platform::mpck_tools::compile_workspace_to_mpck_file(
        &games_dir,
        "w101",
        &maelstrom_platform::mpck_tools::WorkspaceMpckCompileSpec {
            pack_id: "w101-combat-e2e".into(),
            external_sidecars: vec![maelstrom_platform::mpck_tools::WorkspaceSidecarInput {
                blob_id: "wasm.w101_combat".into(),
                relative_path: "sidecars/w101_combat_scorer.wat".into(),
                license_spdx: "MIT".into(),
            }],
            ..Default::default()
        },
        &w101_combat_mpck,
    )
    .expect("compile w101 combat mpck");

    for slug in ["w101", "minecraft", "dodge"] {
        let out_mpck = tmp.path().join(format!("{slug}.mpck"));
        let pack_req = serde_json::json!({
            "command": "mpck-pack-workspace",
            "games_dir": games_dir.to_string_lossy(),
            "slug": slug,
            "output_path": out_mpck.to_string_lossy(),
        })
        .to_string();
        let pack_resp = host.handle_command(&pack_req, 30);
        assert!(pack_resp.contains(r#""ok":true"#), "pack {slug}: {pack_resp}");

        let ver_req = serde_json::json!({
            "command": "mpck-verify",
            "path": out_mpck.to_string_lossy(),
        })
        .to_string();
        let ver_resp = host.handle_command(&ver_req, 35);
        assert!(ver_resp.contains(r#""ok":true"#), "verify {slug}: {ver_resp}");

        let routines_req = serde_json::json!({
            "command": "mpck-inspect-routines",
            "mpck_path": out_mpck.to_string_lossy(),
        })
        .to_string();
        let routines_resp = host.handle_command(&routines_req, 40);
        assert!(routines_resp.contains(r#""ok":true"#), "routines {slug}: {routines_resp}");
    }

    // 3. Invoke W101 combat scorer WASM sidecar through pipe & MCP
    let propose_mcp = MaelstromMcpServer::with_privilege_ceiling(
        vec![],
        None,
        None,
        McpToolPrivilege::Propose,
    );
    let heal = propose_mcp.mpck_invoke_wasm_sync(
        &w101_combat_mpck.to_string_lossy(),
        &games_dir.join("w101").to_string_lossy(),
        "wasm.w101_combat",
        "L",
        50_000,
    );
    assert!(heal.contains("CastHeal"));
    let aoe = propose_mcp.mpck_invoke_wasm_sync(
        &w101_combat_mpck.to_string_lossy(),
        &games_dir.join("w101").to_string_lossy(),
        "wasm.w101_combat",
        "5",
        50_000,
    );
    assert!(aoe.contains("CastAoe"));

    // 4. Bounded host-tick + multi-game closed-loop DST + scorecard parity over pipe & MCP
    let tick_resp = host.handle_command(r#"{"command":"host-tick"}"#, 100);
    assert!(tick_resp.contains(r#""ok":true"#), "host-tick: {tick_resp}");

    let dst_pipe = host.handle_command(
        r#"{"command":"dst-multi-game","seed":2026,"ticks_per_game":120}"#,
        110,
    );
    assert!(dst_pipe.contains(r#""ok":true"#), "dst-multi-game pipe: {dst_pipe}");
    assert!(dst_pipe.contains(r#""total_ticks":360"#));

    let dst_mcp = propose_mcp.run_multi_game_dst_sync(2026, 120);
    assert!(dst_mcp.contains(r#""ok":true"#), "dst-multi-game mcp: {dst_mcp}");

    let baseline_json = std::fs::read_to_string(
        repo_root
            .join("tools")
            .join("fixtures")
            .join("replay_scorecard_baseline.json"),
    )
    .expect("read baseline");
    let sc_req = serde_json::json!({
        "command": "replay-scorecard-eval",
        "report_json": baseline_json,
    })
    .to_string();
    let sc_resp = host.handle_command(&sc_req, 120);
    assert!(sc_resp.contains(r#""ok":true"#), "scorecard: {sc_resp}");
}
