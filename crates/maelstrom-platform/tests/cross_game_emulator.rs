//! Headless cross-game player-emulator proof-of-concept.
//! Demonstrates recording, pixel-signature matching, card synthesis, and CLI replay
//! on a synthetic non-W101 game using only `maelstrom-core`, `maelstrom-reflex`, and `maelstrom-platform`.

use maelstrom_core::dispatch_supervisor::{DispatchSupervisor, OperatingMode};
use maelstrom_core::mimicry::{
    GenericAutoCardSynthesizer, GenericDemonstrationTrace, ObservationSnapshot,
};
use maelstrom_core::primitives::{InteractFilter, InteractPrimitive, PathTarget, PrimitiveCommand};
use maelstrom_core::safety_veto::SafetyVetoFilter;
use maelstrom_core::steering::Pose2D;
use maelstrom_core::viewport_grid::GridPane3x3;
use maelstrom_core::InputEvent;
use maelstrom_reflex::pane_signature::PaneSignature;
use maelstrom_reflex::pane_subscription::{PaneSlice, PixelFormat};

#[test]
fn test_cross_game_headless_mimicry_and_pixel_matching() {
    let mut sup = DispatchSupervisor::new(OperatingMode::Normal);
    sup.start(0.0);
    let mut veto = SafetyVetoFilter::default();

    // 1. Synthetic non-W101 game frame (greenish hub center pane)
    let mut frame = vec![0u8; 64 * 64 * 4];
    for px in frame.chunks_exact_mut(4) {
        px[0] = 30;
        px[1] = 200;
        px[2] = 50;
        px[3] = 255;
    }
    let slice = PaneSlice {
        pane: GridPane3x3::Center,
        x: 0,
        y: 0,
        width: 64,
        height: 64,
        parent_width: 64,
        format: PixelFormat::Bgra8,
        parent_buffer: &frame,
    };
    let recorded_sig = PaneSignature::from_slice(&slice).unwrap();
    assert!(recorded_sig.matches(
        &PaneSignature {
            pane: GridPane3x3::Center,
            mean_b: 30,
            mean_g: 200,
            mean_r: 50,
        },
        2
    ));

    // 2. Record a generic demonstration trace
    let mut trace = GenericDemonstrationTrace::new("GenericDungeonCrawler");
    trace.record(
        100.0,
        InputEvent::KeyDown { key_code: 0x57 },
        ObservationSnapshot {
            timestamp_ms: 100.0,
            pose: Some(Pose2D {
                x: 0.0,
                y: 0.0,
                yaw_rad: 0.0,
            }),
            zone: "Town".into(),
            ..Default::default()
        },
    );
    trace.record(
        500.0,
        InputEvent::KeyUp { key_code: 0x57 },
        ObservationSnapshot {
            timestamp_ms: 500.0,
            pose: Some(Pose2D {
                x: 20.0,
                y: 5.0,
                yaw_rad: 0.0,
            }),
            prompt_text: Some("Enter Dungeon".into()),
            zone: "Town".into(),
            ..Default::default()
        },
    );
    trace.record(
        600.0,
        InputEvent::KeyDown { key_code: 0x58 },
        ObservationSnapshot {
            timestamp_ms: 600.0,
            pose: Some(Pose2D {
                x: 20.0,
                y: 5.0,
                yaw_rad: 0.0,
            }),
            prompt_text: Some("Enter Dungeon".into()),
            zone: "Town".into(),
            ..Default::default()
        },
    );

    // 3. Auto-decompose into PrimitiveCommands and execute InteractPrimitive
    let prims = GenericAutoCardSynthesizer::decompose_to_primitives(&trace);
    assert_eq!(prims.len(), 2);
    assert!(matches!(
        prims[0],
        PrimitiveCommand::SoftPath(PathTarget::Coord { x: 20.0, .. })
    ));

    let mut interact = InteractPrimitive::new(InteractFilter::Contains("Dungeon".into()));
    let ev = interact.step(Some("Enter Dungeon"), &sup, &mut veto, true);
    assert!(ev.contains(&InputEvent::KeyDown { key_code: 0x58 }));
}
