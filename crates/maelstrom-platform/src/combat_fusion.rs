//! combat_fusion — combine qualified host telemetry with pixel-first vision candidates.
//!
//! Host facts are observed-and-qualified; vision results remain candidates. Conflicts are
//! reported, never resolved by invention. No process access, input or live capture here:
//! the caller supplies a bounded BGRA8 frame already captured by the single owner.

use maelstrom_core::viewport_grid::NormalizedRect;
use maelstrom_reflex::combat_hand_vision::{inspect_combat_hand_slots, HandSlotObservation};

use crate::host_telemetry::HostTelemetry;

#[derive(Debug, Clone, PartialEq)]
pub struct FusedObservation {
    pub in_combat: Option<bool>,
    pub visual_slots: Vec<HandSlotObservation>,
    pub occupied_slots: usize,
    pub castable_slots: usize,
    pub conflict: Option<&'static str>,
    pub qualification: &'static str,
}

/// Fuse one supplied frame with one host snapshot. Empty frame buffers yield only host facts.
pub fn fuse(
    host: &HostTelemetry,
    frame: &[u8],
    width: u32,
    height: u32,
    slot_rects: &[NormalizedRect],
) -> FusedObservation {
    let visual_slots = inspect_combat_hand_slots(frame, width, height, slot_rects);
    let occupied_slots = visual_slots.iter().filter(|slot| slot.is_occupied).count();
    let castable_slots = visual_slots.iter().filter(|slot| slot.is_castable).count();
    let conflict = match (host.in_combat, host.native_idle, occupied_slots) {
        (Some(false), _, occupied) if occupied > 0 => {
            Some("visual-occupied-but-host-not-in-combat")
        }
        (Some(true), _, 0) if !slot_rects.is_empty() && width > 0 && height > 0 => {
            Some("host-in-combat-but-no-visual-slots")
        }
        (_, Some(true), occupied) if occupied > 0 => Some("native-idle-but-visual-occupied"),
        _ => None,
    };
    FusedObservation {
        in_combat: host.in_combat,
        visual_slots,
        occupied_slots,
        castable_slots,
        conflict,
        qualification: "host-observed+visual-candidate",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn host(in_combat: Option<bool>, idle: Option<bool>) -> HostTelemetry {
        HostTelemetry {
            connected: true,
            bt_status: "Running".into(),
            zone: Some("TheCommons".into()),
            position: Some([1.0, 2.0, 3.0]),
            potions: Some(2),
            native_idle: idle,
            in_combat,
            health_pct: Some(0.5),
            mana_pct: Some(0.5),
            proposed_intent: None,
        }
    }

    fn red_frame() -> Vec<u8> {
        // BGRA8: 2x2 solid red (B=0, G=0, R=255, A=255)
        [0u8, 0, 255, 255].repeat(4)
    }

    #[test]
    fn red_slot_is_occupied_and_castable_candidate() {
        let rects = [NormalizedRect::new(0.0, 0.0, 1.0, 1.0)];
        let result = fuse(&host(Some(true), None), &red_frame(), 2, 2, &rects);
        assert_eq!(result.visual_slots.len(), 1);
        assert!(result.visual_slots[0].is_occupied);
        assert!(result.visual_slots[0].is_castable);
        assert_eq!(result.occupied_slots, 1);
        assert_eq!(result.castable_slots, 1);
        assert!(result.conflict.is_none());
        assert_eq!(result.qualification, "host-observed+visual-candidate");
    }

    #[test]
    fn gray_slot_is_occupied_but_not_castable() {
        let frame = [128u8, 128, 128, 255].repeat(4);
        let rects = [NormalizedRect::new(0.0, 0.0, 1.0, 1.0)];
        let result = fuse(&host(Some(true), None), &frame, 2, 2, &rects);
        assert!(result.visual_slots[0].is_occupied);
        assert!(!result.visual_slots[0].is_castable);
    }

    #[test]
    fn recorded_snapshot_and_frame_drive_one_offline_fusion_tick() {
        use crate::host_telemetry::from_snapshot_file;

        let dir = std::env::temp_dir().join(format!("maelstrom-fusion-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let snapshot = dir.join("snapshot.json");
        let now = chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ");
        let alias = |id: &str, kind: &str, value: &str| -> String {
            format!(
                r#"{{"id":"{id}","dataType":"{kind}","value":{value},"quality":"fresh","targetId":"12345/67890","observedUtc":"{now}","source":"reviewed-w101-ui-tree","gameId":"wizard101"}}"#
            )
        };
        let aliases = [
            alias("combat.active", "BOOL", "true"),
            alias("zone.name", "STRING", r#""TheCommons""#),
            alias("nativeIdle", "BOOL", "false"),
        ]
        .join(",");
        std::fs::write(
            &snapshot,
            format!(
                r#"{{"schemaVersion":1,"connected":true,"facts":{{"targetId":"12345/67890","source":"reviewed-w101-ui-tree","observedUtc":"{now}","gameId":"wizard101"}},"aliases":[{aliases}],"unavailable":[]}}"#
            ),
        )
        .unwrap();

        let telemetry = from_snapshot_file(&dir, &snapshot).expect("recorded snapshot");
        let rects = [NormalizedRect::new(0.0, 0.0, 1.0, 1.0)];
        let fused = fuse(&telemetry, &red_frame(), 2, 2, &rects);
        assert_eq!(fused.in_combat, Some(true)); // host, qualified
        assert_eq!(fused.occupied_slots, 1); // visual candidate
        assert!(fused.conflict.is_none());
        std::fs::remove_file(&snapshot).unwrap();
    }

    #[test]
    fn conflicts_are_reported_not_resolved() {
        let rects = [NormalizedRect::new(0.0, 0.0, 1.0, 1.0)];
        let mismatch = fuse(&host(Some(false), None), &red_frame(), 2, 2, &rects);
        assert_eq!(
            mismatch.conflict,
            Some("visual-occupied-but-host-not-in-combat")
        );
        assert_eq!(mismatch.in_combat, Some(false)); // host fact unchanged
        let idle = fuse(&host(Some(true), Some(true)), &red_frame(), 2, 2, &rects);
        assert_eq!(idle.conflict, Some("native-idle-but-visual-occupied"));
        let black = [0u8, 0, 0, 255].repeat(4);
        let empty = fuse(&host(Some(true), None), &black, 2, 2, &rects);
        assert_eq!(empty.conflict, Some("host-in-combat-but-no-visual-slots"));
    }
}
