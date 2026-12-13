//! Cross-game mimicry integration tests proving one unchanged `Approach -> Interact -> Verify`
//! primitive flow across two differently controlled offline environments.

use maelstrom_core::mimicry::{
    BindingDiscoveryEngine, BindingStatus, BindingTrigger, ControlBindingProfile,
    GenericAutoCardSynthesizer, GenericDemonstrationTrace, ObservationSnapshot,
    VersionedBindingRegistry,
};
use maelstrom_core::primitives::{InteractFilter, PathTarget, PrimitiveCommand};
use maelstrom_core::steering::Pose2D;
use maelstrom_core::InputEvent;

fn run_unchanged_approach_interact_verify(
    commands: &[PrimitiveCommand],
    env_label: &str,
) -> (&'static str, String) {
    assert_eq!(commands.len(), 2, "{env_label}: expected SoftPath + Interact");
    let arrival_mode = match &commands[0] {
        PrimitiveCommand::SoftPath(PathTarget::Coord { .. }) => "coord",
        PrimitiveCommand::SoftPath(PathTarget::NearestEntity(_)) => "visual-entity",
        other => panic!("{env_label}: unexpected path command {other:?}"),
    };
    let interact_target = match &commands[1] {
        PrimitiveCommand::Interact(InteractFilter::Contains(t)) => t.clone(),
        other => panic!("{env_label}: unexpected interact command {other:?}"),
    };
    (arrival_mode, interact_target)
}

#[test]
fn test_unchanged_primitive_flow_across_wx_pose_and_remapped_vision_only_environments() {
    // Environment A: W/X + 3D pose coordinates
    let mut trace_a = GenericDemonstrationTrace::new("EnvA_Coords");
    trace_a.record(
        10.0,
        InputEvent::KeyDown { key_code: 0x57 },
        ObservationSnapshot {
            timestamp_ms: 10.0,
            pose: Some(Pose2D {
                x: 0.0,
                y: 0.0,
                yaw_rad: 0.0,
            }),
            zone: "Hub".into(),
            ..Default::default()
        },
    );
    trace_a.record(
        400.0,
        InputEvent::KeyUp { key_code: 0x57 },
        ObservationSnapshot {
            timestamp_ms: 400.0,
            pose: Some(Pose2D {
                x: 15.0,
                y: 3.0,
                yaw_rad: 0.0,
            }),
            prompt_text: Some("Open Gate".into()),
            zone: "Hub".into(),
            ..Default::default()
        },
    );
    trace_a.record(
        450.0,
        InputEvent::KeyDown { key_code: 0x58 },
        ObservationSnapshot {
            timestamp_ms: 450.0,
            pose: Some(Pose2D {
                x: 15.0,
                y: 3.0,
                yaw_rad: 0.0,
            }),
            prompt_text: Some("Open Gate".into()),
            zone: "Hub".into(),
            ..Default::default()
        },
    );

    let cmds_a = GenericAutoCardSynthesizer::decompose_with_profile(
        &trace_a,
        &ControlBindingProfile::default(),
    );
    let (mode_a, target_a) = run_unchanged_approach_interact_verify(&cmds_a, "EnvA");
    assert_eq!(mode_a, "coord");
    assert_eq!(target_a, "Open Gate");

    // Environment B: Remapped Up-Arrow + Right-Click + vision-only arrival (pose = None)
    let mut trace_b = GenericDemonstrationTrace::new("EnvB_VisionOnly");
    trace_b.record(
        10.0,
        InputEvent::KeyDown { key_code: 0x26 },
        ObservationSnapshot {
            timestamp_ms: 10.0,
            pose: None,
            prompt_text: None,
            zone: "Village".into(),
            ..Default::default()
        },
    );
    trace_b.record(
        420.0,
        InputEvent::KeyUp { key_code: 0x26 },
        ObservationSnapshot {
            timestamp_ms: 420.0,
            pose: None,
            prompt_text: Some("Open Gate".into()),
            zone: "Village".into(),
            ..Default::default()
        },
    );
    trace_b.record(
        500.0,
        InputEvent::MouseClick {
            x: 500,
            y: 400,
            button: 2,
        },
        ObservationSnapshot {
            timestamp_ms: 500.0,
            pose: None,
            prompt_text: Some("Open Gate".into()),
            zone: "Village".into(),
            ..Default::default()
        },
    );

    // Discover Env B bindings automatically, promote, and decompose identically
    let candidates = BindingDiscoveryEngine::discover_candidates(&trace_b);
    let mut registry = VersionedBindingRegistry::default();
    for c in &candidates {
        registry.propose_candidate(
            &c.semantic_action,
            c.trigger,
            &c.evidence_note,
            &["card.approach-interact-verify"],
        );
        assert!(registry.promote_active_to_verified(&c.semantic_action));
    }
    assert_eq!(
        registry.slots["MoveForward"].active.status,
        BindingStatus::Verified
    );

    let profile_b = ControlBindingProfile {
        profile_id: "env-b-learned".into(),
        move_forward: registry.slots["MoveForward"].active.trigger,
        interact: registry.slots["Interact"].active.trigger,
    };
    assert_eq!(profile_b.move_forward, BindingTrigger::Key(0x26));
    assert_eq!(profile_b.interact, BindingTrigger::MouseButton(2));

    let cmds_b = GenericAutoCardSynthesizer::decompose_with_profile(&trace_b, &profile_b);
    let (mode_b, target_b) = run_unchanged_approach_interact_verify(&cmds_b, "EnvB");
    assert_eq!(mode_b, "visual-entity");
    assert_eq!(target_b, "Open Gate");
}
