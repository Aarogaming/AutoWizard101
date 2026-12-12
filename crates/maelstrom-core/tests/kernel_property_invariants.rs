#![forbid(unsafe_code)]
//! Deterministic SplitMix64 property-fuzz suite (`PROP-INVARIANT-01`, `PROP-RUST-ECOSYSTEM-01`)
//! exercising `ShadowEcsWorld`, `EmulatorBrain`, `AobSignatureSpec`, `ExternalPriorStore`,
//! `TransitionPlotter`, and `FunctionRequestRouter` across 512+ randomized trials per invariant.

use std::collections::BTreeMap;

use maelstrom_core::adapter_manifest::AdapterManifest;
use maelstrom_core::engine_profiler::TransitionPlotter;
use maelstrom_core::external_prior::{
    ExternalPrior, ExternalPriorStore, PriorKind, PriorProvenance, PriorSourceKind, TrustLevel,
    SOURCE_QUARANTINE_THRESHOLD,
};
use maelstrom_core::logical_contract::{AttachmentPlane, LogicalValue};
use maelstrom_core::memory_plane::AobSignatureSpec;
use maelstrom_core::native_lexicon::{
    AffordanceAction, EmulatorBrain, GameLexiconPack, MacroPhase, NativeLabel, ShadowEcsWorld,
    SpaceModel, SpaceTimeTopology, TimeModel,
};
use maelstrom_core::onboard_packet::OnboardPermissionMode;
use maelstrom_core::operation_envelope::{
    FactEvaluationContext, FactPrecondition, FunctionRequestRouter, FunctionResolutionOutcome,
    OperationEnvelopeV1, TypedFunctionRequest, OPERATION_ENVELOPE_SCHEMA_V1,
};

struct SplitMix64 {
    state: u64,
}

impl SplitMix64 {
    const fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn next_usize(&mut self, upper_exclusive: usize) -> usize {
        if upper_exclusive <= 1 {
            0
        } else {
            (self.next_u64() as usize) % upper_exclusive
        }
    }

    fn next_bool(&mut self) -> bool {
        (self.next_u64() & 1) == 1
    }
}

#[test]
fn prop_shadow_ecs_and_emulator_brain_fail_closed_across_512_random_states() {
    let raw_pack = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../games/w101/lexicon.json"
    ))
    .expect("read w101 lexicon.json");
    let pack = GameLexiconPack::from_json(&raw_pack).expect("parse w101 lexicon");

    let phases = [
        MacroPhase::TitleMenu,
        MacroPhase::Loading,
        MacroPhase::ActiveExploration,
        MacroPhase::ActiveModal {
            modal_id: "spellbook".to_string(),
        },
        MacroPhase::ActiveDialogue,
        MacroPhase::ActiveCombatTurnBased,
        MacroPhase::ActiveCombatRealTime,
        MacroPhase::ActiveMinigame,
        MacroPhase::Unknown,
    ];
    let spaces = [
        SpaceModel::Menu2D,
        SpaceModel::FreeRoam3D,
        SpaceModel::TacticalRing,
        SpaceModel::Grid2D,
        SpaceModel::Arena2D,
    ];
    let times = [
        TimeModel::RealTime,
        TimeModel::TurnBasedPlayerWindow,
        TimeModel::TurnBasedWaiting,
        TimeModel::Paused,
    ];

    let mut rng = SplitMix64::new(0xC0DE_5AFE_2026_1206);
    for trial in 0..512 {
        let mut world = ShadowEcsWorld::from_pack(&pack).expect("world");
        world.macro_phase = phases[rng.next_usize(phases.len())].clone();
        world.topology = SpaceTimeTopology {
            space: spaces[rng.next_usize(spaces.len())],
            time: times[rng.next_usize(times.len())],
        };

        let affordances = world.synthesize_affordances();
        assert!(
            !affordances.is_empty(),
            "trial {trial}: affordances must never be empty (at minimum HoldSafe)"
        );

        let must_hold_safe = matches!(world.macro_phase, MacroPhase::Loading | MacroPhase::Unknown)
            || matches!(
                world.topology.time,
                TimeModel::TurnBasedWaiting | TimeModel::Paused
            );
        if must_hold_safe {
            assert_eq!(
                affordances.len(),
                1,
                "trial {trial}: expected single HoldSafe under {:?}/{:?}",
                world.macro_phase,
                world.topology.time
            );
            assert_eq!(affordances[0].action, AffordanceAction::HoldSafe);
        }

        let intent = EmulatorBrain::select_intent(&world, &affordances);
        if must_hold_safe {
            assert_eq!(intent.action, AffordanceAction::HoldSafe);
        }
    }
}

#[test]
fn prop_aob_scanner_never_panics_rejects_multi_hit_and_resolves_rip_relative_across_512_trials() {
    let mut rng = SplitMix64::new(0xA0B0_5CA4_1234_5678);
    for trial in 0..512 {
        let buf_len = 64 + rng.next_usize(192);
        let mut buf: Vec<u8> = (0..buf_len)
            .map(|_| (rng.next_u64() & 0xFF) as u8)
            .collect();
        // Zero out opcode anchor byte 0xFE so random background bytes cannot collide unless planted.
        for b in &mut buf {
            if *b == 0xFE {
                *b = 0x7E;
            }
        }

        let hit_pos = rng.next_usize(buf_len - 12);
        let disp: i32 = (rng.next_usize(4096) as i32) - 512;
        let disp_bytes = disp.to_le_bytes();
        // Plant unique 7-byte RIP-relative pattern: `FE 8B 05 <disp32>`
        buf[hit_pos] = 0xFE;
        buf[hit_pos + 1] = 0x8B;
        buf[hit_pos + 2] = 0x05;
        buf[hit_pos + 3..hit_pos + 7].copy_from_slice(&disp_bytes);

        let spec = AobSignatureSpec {
            pattern: "FE 8B 05 ?? ?? ?? ??".to_string(),
            rip_disp_offset: Some(3),
            rip_insn_len: Some(7),
        };
        let base_rva = 0x10_0000_u64;
        let snapshot_before = buf.clone();
        let expected_rva = ((base_rva + hit_pos as u64 + 7) as i64 + i64::from(disp)) as u64;
        let got = spec
            .scan_unique_rva(base_rva, &buf)
            .unwrap_or_else(|e| panic!("trial {trial}: expected unique RIP RVA, got {e}"));
        assert_eq!(got, expected_rva, "trial {trial}");
        assert_eq!(buf, snapshot_before, "AOB scan must be 100% read-only");

        // Plant a second copy when space permits -> must fail closed on ambiguity.
        if hit_pos + 20 < buf_len {
            let second = hit_pos + 10;
            buf[second] = 0xFE;
            buf[second + 1] = 0x8B;
            buf[second + 2] = 0x05;
            assert!(
                spec.scan_unique_rva(base_rva, &buf).is_err(),
                "trial {trial}: multi-hit AOB must fail closed"
            );
        }
    }
}

#[test]
fn prop_external_prior_store_enforces_hash_demotion_and_source_cascade_quarantine() {
    let sha_a = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    let sha_b = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
    let prop_key = NativeLabel::parse("knowledge.prop.element_or_school").expect("label");

    let mut rng = SplitMix64::new(0xE915_7E31_C001_BEEF);
    for trial in 0..256 {
        let mut store = ExternalPriorStore::new();
        let bad_source = 1_000 + (trial as u64);
        let good_source = 9_000 + (trial as u64);

        let n_priors = 4 + rng.next_usize(5);
        for idx in 1..=n_priors {
            let id = (idx as u64) + 100;
            let trust = if idx == 1 {
                TrustLevel::VerifiedMemory
            } else {
                TrustLevel::ExternalPrior
            };
            store
                .insert(ExternalPrior {
                    id,
                    trust,
                    provenance: PriorProvenance {
                        source_id: bad_source,
                        source_uri: format!("https://wiki.example/{trial}/{idx}"),
                        source_kind: PriorSourceKind::WikiCatalog,
                        app_version_sha256: sha_a.to_string(),
                        confirmations: 0,
                        contradictions: 0,
                        ingested_at_ms: 1_000,
                    },
                    kind: PriorKind::StaticFact {
                        target_archetype: "w101:enemy-variant-924".to_string(),
                        component: None,
                        property_key: Some(prop_key),
                        property_value: Some(LogicalValue::Text("Fire".to_string())),
                    },
                })
                .expect("insert bad_source prior");
        }

        store
            .insert(ExternalPrior {
                id: 999,
                trust: TrustLevel::ObservedSurface,
                provenance: PriorProvenance {
                    source_id: good_source,
                    source_uri: "https://verified.example/ok".to_string(),
                    source_kind: PriorSourceKind::EngineProfiler,
                    app_version_sha256: sha_a.to_string(),
                    confirmations: 2,
                    contradictions: 0,
                    ingested_at_ms: 1_000,
                },
                kind: PriorKind::StaticFact {
                    target_archetype: "w101:enemy-variant-924".to_string(),
                    component: None,
                    property_key: Some(prop_key),
                    property_value: Some(LogicalValue::Text("Ice".to_string())),
                },
            })
            .expect("insert good_source prior");

        // Feed SOURCE_QUARANTINE_THRESHOLD contradictions onto bad_source unverified priors.
        for c in 0..SOURCE_QUARANTINE_THRESHOLD {
            let target_id = 102 + u64::from(c % ((n_priors - 1) as u32));
            let _ = store
                .record_evidence(target_id, false, AttachmentPlane::Surface, sha_a)
                .expect("record contradiction");
        }

        // Every unverified prior from `bad_source` must now be Quarantined, while id=101 (VerifiedMemory)
        // and id=999 (`good_source`) survive!
        for idx in 2..=n_priors {
            let p = store.get((idx as u64) + 100).expect("prior");
            assert_eq!(
                p.trust,
                TrustLevel::Quarantined,
                "trial {trial}: unverified prior from bad_source must cascade-quarantine"
            );
        }
        assert_eq!(store.get(101).unwrap().trust, TrustLevel::VerifiedMemory);
        assert_eq!(store.get(999).unwrap().trust, TrustLevel::ObservedSurface);

        // Binary SHA-256 change demotes both verified priors bound to `sha_a` to `StaleVerified`.
        let demoted = store.on_binary_hash_changed(sha_b);
        assert_eq!(demoted, 2, "trial {trial}");
        assert_eq!(store.get(101).unwrap().trust, TrustLevel::StaleVerified);
        assert_eq!(store.get(999).unwrap().trust, TrustLevel::StaleVerified);
    }
}

#[test]
fn prop_transition_plotter_blocks_all_probes_in_observe_and_router_deduplicates_across_512_trials()
{
    let raw_manifest = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../games/minecraft/manifest.json"
    ))
    .expect("read minecraft manifest");
    let manifest: AdapterManifest =
        serde_json::from_str(&raw_manifest).expect("parse minecraft manifest");

    let plotter = TransitionPlotter::new("unknown_tier3_window");
    let mut router = FunctionRequestRouter::new(1024);
    let mut ctx = FactEvaluationContext::default();
    ctx.ratios.insert("vital.health_ratio".to_string(), 1.0);

    let mut rng = SplitMix64::new(0x7777_8888_9999_AAAA);
    for trial in 0..512 {
        // Observe mode NEVER proposes a probe key regardless of history.
        let history: Vec<String> = if rng.next_bool() {
            vec!["W".to_string()]
        } else {
            Vec::new()
        };
        assert_eq!(
            plotter.next_safe_probe(OnboardPermissionMode::Observe, &history),
            None,
            "trial {trial}: Observe mode must emit zero active probe keys"
        );

        // Raw VK/numeric intents always fail validation.
        let bad_req = TypedFunctionRequest {
            intent: if rng.next_bool() {
                format!("{}", rng.next_usize(255))
            } else {
                "VK_RETURN".to_string()
            },
            params: BTreeMap::new(),
            preconditions: Vec::new(),
            postcondition: FactPrecondition::RatioAtLeast {
                fact_id: "vital.health_ratio".to_string(),
                min: 0.5,
            },
            budget_ms: 500,
        };
        assert!(bad_req.validate().is_err(), "trial {trial}");

        // Valid semantic request resolves once, then deduplicates identically on retry.
        let env = OperationEnvelopeV1 {
            schema_version: OPERATION_ENVELOPE_SCHEMA_V1,
            correlation_id: format!("corr-{trial}"),
            causation_id: None,
            idempotency_key: format!("idem-{trial}"),
            deprecation: None,
            payload: TypedFunctionRequest {
                intent: "MoveForward".to_string(),
                params: BTreeMap::new(),
                preconditions: vec![FactPrecondition::RatioAtLeast {
                    fact_id: "vital.health_ratio".to_string(),
                    min: 0.5,
                }],
                postcondition: FactPrecondition::RatioAtLeast {
                    fact_id: "vital.health_ratio".to_string(),
                    min: 0.5,
                },
                budget_ms: 1_000,
            },
        };
        let first = router.resolve(&env, &manifest, &ctx, None);
        assert!(
            matches!(first.outcome, FunctionResolutionOutcome::Resolved { .. }),
            "trial {trial}: {first:?}"
        );
        assert!(
            !first.outcome_verified,
            "resolution must never claim outcome_verified before postcondition check"
        );
        let dup = router.resolve(&env, &manifest, &ctx, None);
        assert_eq!(dup.outcome, FunctionResolutionOutcome::IdempotentDuplicate);
    }
}
