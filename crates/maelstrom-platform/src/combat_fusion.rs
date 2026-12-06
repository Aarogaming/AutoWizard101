//! combat_fusion — combine qualified host telemetry with pixel-first vision candidates.
//!
//! Host facts are observed-and-qualified; vision results remain candidates. Conflicts are
//! reported, never resolved by invention. No process access, input or live capture here:
//! the caller supplies a bounded BGRA8 frame already captured by the single owner.

use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "platform.combat.fuse-observations",
        inputs: &["host-facts", "vision-candidates"],
        outputs: &["fused-observation"],
        subscribes: &[maelstrom_core::data_service::DataTopic::Context],
        publishes: &[],
    }],
    calls: &[],
};

use std::collections::BTreeMap;

use maelstrom_core::recording_env::{
    ClockAlignment, FieldProvenance, LegalActionCandidate, NeutralRecordedObservation,
    ObservationBinding, PartyVitalEntry, RecordedEncounterProvider, ReplayModalityMask,
    ReplayNamespace, ReplayProviderMode, UiTreeNodeRef,
};
use maelstrom_core::viewport_grid::NormalizedRect;
use maelstrom_reflex::combat_hand_vision::{inspect_combat_hand_slots, HandSlotObservation};

use crate::data_server::MaelstromDataServer;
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

/// Projects a W101 host telemetry snapshot, pixel `FusedObservation`, and captured UI-tree nodes
/// into a game-neutral [`NeutralRecordedObservation`] under an explicit non-dispatchable
/// `replay::*` namespace (`PROP-RECORDING-ENV-01`).
pub fn map_fused_w101_to_recorded_observation(
    namespace: ReplayNamespace,
    binding: ObservationBinding,
    clock: ClockAlignment,
    host: &HostTelemetry,
    fused: &FusedObservation,
    ui_tree_nodes: Vec<UiTreeNodeRef>,
) -> NeutralRecordedObservation {
    let mut field_provenance = BTreeMap::new();
    field_provenance.insert(
        "in_combat".to_string(),
        FieldProvenance {
            source: fused.qualification.to_string(),
            age_ms: clock.uncertainty_ms,
            confidence: if host.in_combat.is_some() { 1.0 } else { 0.0 },
            missing: host.in_combat.is_none(),
            conflict: fused.conflict.map(str::to_string),
        },
    );

    let mut party_vitals = Vec::new();
    if let Some(hp_pct) = host.health_pct {
        let hp = (hp_pct.clamp(0.0, 1.0) * 1000.0).round() as u32;
        party_vitals.push(PartyVitalEntry {
            actor_id: binding.actor_id.clone(),
            is_self: true,
            hp,
            max_hp: 1000,
            incoming_pressure: 0.0,
            provenance: FieldProvenance::observed("host-telemetry", clock.uncertainty_ms, 1.0),
        });
    }

    let mut legal_action_candidates = Vec::new();
    for (idx, slot) in fused.visual_slots.iter().enumerate() {
        legal_action_candidates.push(LegalActionCandidate {
            action_id: format!("slot:{idx}"),
            label: format!("HandSlot{idx}"),
            card_instance_id: None,
            target_actor_id: None,
            legal: slot.is_occupied && slot.is_castable,
            provenance: FieldProvenance::observed(
                "pixel-hand-vision",
                clock.uncertainty_ms,
                if slot.is_occupied { 0.85 } else { 0.50 },
            ),
        });
    }

    NeutralRecordedObservation {
        replay_namespace: namespace,
        binding,
        clock,
        modalities: ReplayModalityMask {
            pixels: !fused.visual_slots.is_empty(),
            ui_tree: !ui_tree_nodes.is_empty(),
            telemetry: host.connected || host.in_combat.is_some(),
        },
        in_combat: host.in_combat,
        entities: Vec::new(),
        party_vitals,
        ordered_interrupts: Vec::new(),
        mitigation_expiries: Vec::new(),
        legal_action_candidates,
        ui_tree_nodes,
        events: fused
            .conflict
            .map(|c| vec![format!("conflict:{c}")])
            .unwrap_or_default(),
        field_provenance,
        raw_unknown_fields: BTreeMap::new(),
    }
}

/// Publishes one deterministic virtual-time observation from a [`RecordedEncounterProvider`]
/// through `MaelstromDataServer`'s normal `CategorizedDataStore` subscriptions while locking
/// physical OS input dispatch off (`GovernanceDomainState::may_dispatch == false`).
pub fn publish_recorded_tick_to_data_server(
    provider: &mut RecordedEncounterProvider,
    server: &mut MaelstromDataServer,
    decision_time_ms: u64,
    mode: ReplayProviderMode,
) -> Result<(u64, NeutralRecordedObservation), String> {
    provider.seek(decision_time_ms);
    let obs = provider
        .observe_up_to(decision_time_ms, mode)
        .map_err(|e| format!("observe_up_to({decision_time_ms}): {e:?}"))?;
    let rev = server.categorized.publish_recorded_observation(&obs)?;
    Ok((rev, obs))
}

/// Contract of `platform.combat.fuse-observations`: set one frame beside one host snapshot.
pub struct FuseHostFrame;

/// A host snapshot and a caller-owned BGRA8 frame with the hand slot rectangles to read.
pub struct FuseRequest<'a> {
    pub host: &'a HostTelemetry,
    pub frame: &'a [u8],
    pub width: u32,
    pub height: u32,
    pub slot_rects: &'a [NormalizedRect],
}

/// Answers [`FuseHostFrame`].
pub struct CombatFuser;

impl maelstrom_core::data_service::Capability for FuseHostFrame {
    const ID: &'static str = "platform.combat.fuse-observations";
    type Request<'a> = FuseRequest<'a>;
    type Response = FusedObservation;
}

impl maelstrom_core::data_service::CapabilityProvider<FuseHostFrame> for CombatFuser {
    const REGISTRY: &'static ModuleRegistry = &REGISTRY;
    fn invoke(&self, request: FuseRequest<'_>) -> FusedObservation {
        fuse(
            request.host,
            request.frame,
            request.width,
            request.height,
            request.slot_rects,
        )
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

        let dir = tempfile::tempdir().unwrap();
        let snapshot = dir.path().join("snapshot.json");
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

        let telemetry = from_snapshot_file(dir.path(), &snapshot).expect("recorded snapshot");
        let rects = [NormalizedRect::new(0.0, 0.0, 1.0, 1.0)];
        let fused = fuse(&telemetry, &red_frame(), 2, 2, &rects);
        assert_eq!(fused.in_combat, Some(true)); // host, qualified
        assert_eq!(fused.occupied_slots, 1); // visual candidate
        assert!(fused.conflict.is_none());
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

    #[test]
    fn recorded_encounter_publishes_synchronized_modalities_into_data_server_without_dispatch() {
        use maelstrom_core::recording_env::{
            RecordedAssetKind, RecordedAssetRef, RecordedFrameRecord, RecordingManifest,
            ViewportMetadata,
        };

        let ns = ReplayNamespace::new("w101-night-orb-01").expect("ns");
        let binding = ObservationBinding {
            target_session_id: "w101-night-orb-01".to_string(),
            target_window_id: "hwnd-12345".to_string(),
            encounter_id: "night-orb-raid-1".to_string(),
            actor_id: "wizard-1".to_string(),
            round: Some(1),
            revision: 1,
            card_instance_id: None,
        };
        let clock = ClockAlignment {
            source_clock_ms: 5000,
            virtual_time_ms: 5000,
            uncertainty_ms: 4,
            gap_ms: 0,
        };
        let rects = [NormalizedRect::new(0.0, 0.0, 1.0, 1.0)];
        let h = host(Some(true), Some(false));
        let fused = fuse(&h, &red_frame(), 2, 2, &rects);
        let obs = map_fused_w101_to_recorded_observation(
            ns,
            binding.clone(),
            clock,
            &h,
            &fused,
            vec![UiTreeNodeRef {
                node_id: "hand-slot-0".to_string(),
                parent_id: None,
                name: "SpellSlot0".to_string(),
                kind: "SpellButton".to_string(),
                visible: true,
                enabled: true,
            }],
        );
        let digest = "a".repeat(64);
        let mut hashes = BTreeMap::new();
        hashes.insert("frame-5000".to_string(), digest.clone());

        let manifest = RecordingManifest {
            schema_version: 1,
            session_id: "w101-night-orb-01".to_string(),
            target_window_id: "hwnd-12345".to_string(),
            game_id: "wizard101".to_string(),
            viewport: ViewportMetadata {
                width: 1280,
                height: 720,
                dpi: 96,
                build_id: "w101-fixture".to_string(),
                schema_version: 1,
            },
            assets: vec![RecordedAssetRef {
                asset_id: "frame-5000".to_string(),
                relative_path: "5000.png".to_string(),
                sha256: digest,
                kind: RecordedAssetKind::VideoChunk,
                byte_len: 16,
            }],
            frames: vec![RecordedFrameRecord {
                frame_id: "f-5000".to_string(),
                clock,
                binding,
                asset_ids: vec!["frame-5000".to_string()],
                pixel_observation: Some(obs.clone()),
                ui_tree_observation: Some(obs.clone()),
                telemetry_observation: Some(obs),
                raw_unknown_fields: BTreeMap::new(),
                scorer_truth: None,
            }],
        };

        let mut provider = RecordedEncounterProvider::import(manifest, &hashes).expect("import");
        let mut server = MaelstromDataServer::new("wizard101");
        let (rev, published) = publish_recorded_tick_to_data_server(
            &mut provider,
            &mut server,
            5000,
            ReplayProviderMode::FusedAll,
        )
        .expect("publish recorded tick");

        assert!(rev >= 1);
        assert_eq!(
            published.replay_namespace.as_str(),
            "replay::w101-night-orb-01"
        );
        assert!(
            published.modalities.pixels
                && published.modalities.ui_tree
                && published.modalities.telemetry
        );
        let ctx = server.categorized.context();
        assert_eq!(
            ctx.replay_namespace.as_deref(),
            Some("replay::w101-night-orb-01")
        );
        assert!(ctx.recorded_observation_json.is_some());
        let gov = server.categorized.governance();
        assert_eq!(gov.operating_mode, "ReplayReadOnly");
        assert!(!gov.may_dispatch);
    }
}
