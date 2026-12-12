use std::collections::BTreeSet;
use std::path::Path;

use maelstrom_core::adapter_manifest::AdapterManifest;
use maelstrom_core::universal_goal::{
    BuildSpec, CapabilityStep, CapabilityVerb, EvidenceGate, ExactIdentityRef, GoalBudget,
    GoalConstraints, GoalScope, PortfolioCandidate, PortfolioEvalContext, UniversalGoal,
    WorkspacePortfolioScheduler,
};
use maelstrom_platform::data_server::MaelstromDataServer;
use maelstrom_platform::mcp_host::{MaelstromMcpServer, McpToolPrivilege};

#[test]
fn all_three_game_packs_load_validate_schedule_and_score_end_to_end() {
    let repo_root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("crates")
        .parent()
        .expect("repo root");
    let games_dir = repo_root.join("games");

    // 1. Dynamic game-neutral load of all 4 exported W101 knowledge files.
    let mut srv = MaelstromDataServer::new("e2e-pack-test");
    let (has_topo, has_combat, anchors) = srv
        .load_workspace_knowledge_dir("w101", &games_dir.join("w101"))
        .expect("load w101 knowledge");
    assert!(has_topo && has_combat && anchors > 0);
    let kn = srv.categorized.knowledge();
    assert!(kn.quest_anchors_json.is_some());
    assert!(kn.activity_catalog_json.is_some());

    // 2. Validate build-specs.json against manifest capabilities for all 3 games.
    for slug in ["w101", "minecraft", "dodge"] {
        let ws = games_dir.join(slug);
        let manifest_raw = std::fs::read_to_string(ws.join("manifest.json")).expect("manifest");
        let manifest = AdapterManifest::from_json(&manifest_raw).expect("parse manifest");
        let mut caps: BTreeSet<String> = manifest
            .requires_functions
            .keys()
            .chain(manifest.provides_data.keys())
            .cloned()
            .collect();
        caps.extend(manifest.skeleton_slots.keys().cloned());
        let cap_vec: Vec<String> = caps.into_iter().collect();

        let specs_raw = std::fs::read_to_string(ws.join("build-specs.json")).expect("build-specs");
        let specs: Vec<BuildSpec> = serde_json::from_str(&specs_raw).expect("parse build-specs");
        assert!(!specs.is_empty(), "{slug} must declare BuildSpecs");
        for spec in &specs {
            let rep = spec.validate(&cap_vec);
            assert!(rep.ok, "{slug}/{} invalid: {:?}", spec.spec_id, rep.errors);
        }
    }

    // 3. Portfolio scheduling across all 3 workspaces selects strictly 1 winning verified goal.
    let make_cand = |slug: &str, val: f64| PortfolioCandidate {
        goal: UniversalGoal {
            goal_id: format!("{slug}.e2e"),
            workspace_id: slug.into(),
            scope: GoalScope::Activity,
            verb_steps: vec![CapabilityStep {
                verb: CapabilityVerb::Observe,
                adapter_capability_id: "hud.prompt_text".into(),
                target_label: None,
            }],
            exact_identity: Some(ExactIdentityRef {
                workspace_id: slug.into(),
                entity_id: format!("{slug}-id"),
                display_name: slug.into(),
                observed_epoch_ms: 1_000,
                verified: true,
            }),
            target_predicates: vec!["ok".into()],
            constraints: GoalConstraints {
                forbidden_actions: vec![],
                locked_inventory_tags: vec![],
                require_exact_identity: true,
                require_verified_postcondition: true,
            },
            budget: GoalBudget {
                max_duration_ms: 5_000,
                max_attempts: 2,
                max_energy_cost: 2.0,
                cooldown_ms: 500,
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
        value: val,
        time_cost: 1.0,
        energy_cost: 1.0,
        risk_cost: 0.1,
        uncertainty_cost: 0.1,
        deadline_bonus: 0.0,
        cooldown_readiness_bonus: 0.0,
        last_verified_success_ms: None,
        last_failed_attempt_ms: None,
    };

    let eval = WorkspacePortfolioScheduler::evaluate(
        &[
            make_cand("w101", 30.0),
            make_cand("minecraft", 85.0),
            make_cand("dodge", 50.0),
        ],
        &PortfolioEvalContext {
            now_ms: 2_000,
            active_lease_owner: None,
            safety_veto_active: false,
            recovery_hold_active: false,
        },
    );
    assert_eq!(eval.selected_goal_id.as_deref(), Some("minecraft.e2e"));

    // 4. Observe-only MCP scorecard comparison against baseline fixture passes without regression.
    let baseline = std::fs::read_to_string(
        repo_root
            .join("tools")
            .join("fixtures")
            .join("replay_scorecard_baseline.json"),
    )
    .expect("read baseline");
    let mcp =
        MaelstromMcpServer::with_privilege_ceiling(vec![], None, None, McpToolPrivilege::Observe);
    let cmp_resp =
        mcp.evaluate_replay_scorecard_with_baseline_sync(&baseline, Some(&baseline), 20, 0.5, 0.95);
    assert!(cmp_resp.contains(r#""ok":true"#));
    assert!(cmp_resp.contains(r#""regressed":false"#));
}
