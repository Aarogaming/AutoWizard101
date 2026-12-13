#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! `attachment_lifecycle`: Single authoritative Host-owned attach/detach state machine uniting
//! Maelstrom (`Surface`) and Marionette (`Process`) planes (`PROP-M2M-BUS-01`).
//!
//! # Architectural & Safety Invariants
//! 1. **Single Authoritative Lifecycle:** Neither Maelstrom nor Marionette hunts for PIDs on its
//!    own. [`HostAttachmentLifecycle`] owns [`TargetDescriptor`] and monotonic `epoch_generation`.
//! 2. **Atomic Dual-Plane Teardown:** On target exit, crash, recycled-HWND PID mismatch, or image
//!    SHA-256 drift, [`HostAttachmentLifecycle::poll_liveness`] detaches **both** Surface and
//!    Process planes and calls [`LogicalBlackboard::detach_and_clear`] so stale readings from a
//!    dead process never leak into subsequent runs.
//! 3. **Policy-Gated Memory Reads:** [`HostAttachmentLifecycle::poll_memory_plane`] enforces
//!    [`crate::telemetry_oracle::MemoryTelemetryPolicy::is_permitted`] before invoking
//!    `"core.memory.profile-bindings"`.

use std::collections::BTreeMap;

use maelstrom_core::adapter_manifest::AdapterManifest;
use maelstrom_core::data_service::{
    CallSpec, Capability, CapabilityProvider, DataTopic, MasterRegistry, ModuleRegistry,
};
use maelstrom_core::external_prior::ExternalPriorStore;
use maelstrom_core::logical_contract::{
    AttachmentPlane, Command, IngestLogicalObservations, LogicalBlackboard, LogicalIngestRequest,
    TargetDescriptor,
};
use maelstrom_core::memory_plane::{
    evaluate_memory_profile, AobRecoveryCandidate, MemoryEvaluationContext, MemoryPlaneProfile,
    MemoryPlaneReadReport, ModuleRegion,
};
use maelstrom_core::memory_reader::MemoryReader;
use maelstrom_core::mimicry::BindingStatus;
use maelstrom_core::multi_radix_frame::MultiRadixStateFrame;
use maelstrom_core::native_lexicon::{
    AbstractIntent, EmulatorBrain, LegalAffordance, ShadowEcsWorld,
};
use serde::{Deserialize, Serialize};

use crate::client_probe::{
    check_window_owner, verify_target_identity, ClientProcessProbe, TargetIdentityRule,
};
use crate::telemetry_oracle::MemoryTelemetryPolicy;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[CallSpec {
        capability: "platform.lifecycle.host-attach",
        inputs: &["target-identity-rule", "client-probe", "blackboard"],
        outputs: &["attachment-state", "liveness-verdict"],
        subscribes: &[DataTopic::Context, DataTopic::Governance],
        publishes: &[DataTopic::Context],
    }],
    calls: &[
        "platform.client.identity-probe",
        "platform.onboard.attach",
        "core.contract.logical-blackboard",
        "core.memory.profile-bindings",
    ],
};

/// Current state of the single authoritative Host attachment controller.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum AttachmentLifecycleState {
    /// No external process is attached; both Surface and Process planes are idle.
    Detached,
    /// Verified target process bound across both Maelstrom (`Surface`) and Marionette (`Process`).
    Attached {
        /// Verified immutable process identity for this epoch.
        target: TargetDescriptor,
        /// Whether Maelstrom surface capture/UI plane is bound.
        surface_attached: bool,
        /// Whether Marionette background process plane is bound.
        process_attached: bool,
    },
    /// Target crashed, exited, recycled HWND, or drifted SHA-256; both planes detached and wiped.
    FaultDetached {
        /// Epoch generation that was invalidated.
        invalidated_epoch: u64,
        /// Fail-closed detachment reason.
        reason: String,
    },
}

/// Result returned by [`HostAttachmentLifecycle::poll_liveness`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LivenessVerdict {
    /// Controller is not attached.
    NotAttached,
    /// Target PID, HWND owner, and executable SHA-256 remain verified at `epoch_generation`.
    Healthy {
        /// Active attach epoch generation.
        epoch_generation: u64,
    },
    /// Target exited, crashed, or changed identity; both planes were detached and blackboard wiped.
    DetachedOnFault {
        /// Epoch generation that was torn down.
        invalidated_epoch: u64,
        /// Exact fault reason.
        reason: String,
    },
}

/// Host-owned coordinator managing single-target attach, liveness fencing, and dual-plane teardown.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HostAttachmentLifecycle {
    state: AttachmentLifecycleState,
    next_epoch_generation: u64,
}

impl Default for HostAttachmentLifecycle {
    fn default() -> Self {
        Self::new()
    }
}

impl HostAttachmentLifecycle {
    /// Creates a new detached [`HostAttachmentLifecycle`] starting at epoch `1`.
    pub fn new() -> Self {
        Self {
            state: AttachmentLifecycleState::Detached,
            next_epoch_generation: 1,
        }
    }

    /// Borrows the current [`AttachmentLifecycleState`].
    pub fn state(&self) -> &AttachmentLifecycleState {
        &self.state
    }

    /// Borrows the active [`TargetDescriptor`] when in [`AttachmentLifecycleState::Attached`].
    pub fn active_target(&self) -> Option<&TargetDescriptor> {
        match &self.state {
            AttachmentLifecycleState::Attached { target, .. } => Some(target),
            _ => None,
        }
    }

    /// Explicitly detaches both Maelstrom and Marionette planes and wipes `blackboard`.
    pub fn detach(&mut self, blackboard: &mut LogicalBlackboard) {
        blackboard.detach_and_clear();
        self.state = AttachmentLifecycleState::Detached;
    }

    /// Verifies `hwnd` against `manifest` via `probe`, detaching any prior session first, and binds
    /// a fresh monotonic `epoch_generation` onto `blackboard`.
    pub fn attach_verified(
        &mut self,
        probe: &dyn ClientProcessProbe,
        manifest: &AdapterManifest,
        game_id: &str,
        process_name: &str,
        hwnd: u64,
        blackboard: &mut LogicalBlackboard,
    ) -> Result<TargetDescriptor, String> {
        // Always detach and clear any prior session before attempting a new bind.
        self.detach(blackboard);

        let pinned_fp = manifest
            .game_build_fingerprint
            .as_deref()
            .ok_or_else(|| "manifest missing game_build_fingerprint".to_string())?;
        let rule = TargetIdentityRule {
            expected_build_fingerprint: pinned_fp.to_string(),
            expected_image_sha256: None,
        };
        let sample = verify_target_identity(probe, hwnd, manifest, &rule)?;

        let epoch = self.next_epoch_generation;
        self.next_epoch_generation = self.next_epoch_generation.saturating_add(1);

        let descriptor = TargetDescriptor {
            game_id: game_id.to_string(),
            pid: sample.process_id,
            window_handle: Some(hwnd),
            process_name: process_name.to_string(),
            image_sha256: sample.image_hash.to_ascii_lowercase(),
            build_fingerprint: pinned_fp.to_string(),
            epoch_generation: epoch,
        };
        blackboard.bind_target(descriptor.clone())?;
        self.state = AttachmentLifecycleState::Attached {
            target: descriptor.clone(),
            surface_attached: true,
            process_attached: true,
        };
        Ok(descriptor)
    }

    /// Polls target liveness through `probe`. On crash, exit, recycled HWND, or binary SHA-256
    /// mismatch, detaches both planes, clears `blackboard`, and invokes `on_teardown`.
    pub fn poll_liveness<F>(
        &mut self,
        probe: &dyn ClientProcessProbe,
        blackboard: &mut LogicalBlackboard,
        on_teardown: F,
    ) -> LivenessVerdict
    where
        F: FnOnce(&TargetDescriptor, &str),
    {
        let Some(target) = self.active_target().cloned() else {
            return LivenessVerdict::NotAttached;
        };
        let Some(hwnd) = target.window_handle else {
            return LivenessVerdict::Healthy {
                epoch_generation: target.epoch_generation,
            };
        };

        let fault_reason = match probe.sample_hwnd(hwnd) {
            None => Some(format!("target-window-or-process-gone:hwnd=0x{hwnd:X}")),
            Some(sample) if sample.process_id == 0 => Some("target-sampled-pid-0".to_string()),
            Some(sample) => {
                if let Err(owner_err) = check_window_owner(
                    hwnd,
                    sample.process_id,
                    Some((hwnd, target.pid)),
                    Some(u64::from(target.pid)),
                ) {
                    Some(owner_err)
                } else if !sample.image_hash.eq_ignore_ascii_case(&target.image_sha256) {
                    Some(format!(
                        "target-image-hash-drifted:{}!={}",
                        sample.image_hash, target.image_sha256
                    ))
                } else {
                    None
                }
            }
        };

        if let Some(reason) = fault_reason {
            on_teardown(&target, &reason);
            blackboard.detach_and_clear();
            let invalidated_epoch = target.epoch_generation;
            self.state = AttachmentLifecycleState::FaultDetached {
                invalidated_epoch,
                reason: reason.clone(),
            };
            LivenessVerdict::DetachedOnFault {
                invalidated_epoch,
                reason,
            }
        } else {
            LivenessVerdict::Healthy {
                epoch_generation: target.epoch_generation,
            }
        }
    }

    /// Polls read-only Marionette memory bindings into `blackboard` when attached and policy-permitted.
    #[allow(clippy::too_many_arguments)]
    pub fn poll_memory_plane<R: MemoryReader + ?Sized>(
        &self,
        registry: &MasterRegistry,
        policy: &MemoryTelemetryPolicy,
        profile: &MemoryPlaneProfile,
        modules: BTreeMap<String, ModuleRegion>,
        require_verified_status: bool,
        timestamp_ns: u64,
        reader: &mut R,
        blackboard: &mut LogicalBlackboard,
    ) -> Result<MemoryPlaneReadReport, String> {
        let Some(target) = self.active_target() else {
            return Err("cannot poll memory plane while detached".into());
        };
        if !policy.is_permitted() {
            return Err("memory-telemetry-policy-denied:ui-fallback-only".into());
        }
        let ctx = MemoryEvaluationContext {
            observed_image_sha256: target.image_sha256.clone(),
            modules,
            require_verified_status,
            timestamp_ns,
            epoch_generation: target.epoch_generation,
        };
        let report = evaluate_memory_profile(profile, &ctx, reader)?;
        if !report.observations.is_empty() {
            registry
                .call_mut::<IngestLogicalObservations, _>(
                    blackboard,
                    LogicalIngestRequest {
                        observations: &report.observations,
                    },
                )
                .map_err(|e| format!("registry-call-error:{e:?}"))??;
        }
        Ok(report)
    }

    /// Runs one deterministic 5-Domain Shadow-ECS tick over `blackboard`, reconciling Surface +
    /// Process planes, seeding non-clobber [`ExternalPriorStore`] entries, synthesizing
    /// [`LegalAffordance`]s, selecting an [`AbstractIntent`] via [`EmulatorBrain`], lowering it
    /// to a bounded [`Command`], and projecting directly into [`MultiRadixStateFrame`].
    ///
    /// Fails closed if the host lifecycle is not [`AttachmentLifecycleState::Attached`].
    #[allow(clippy::too_many_arguments)]
    pub fn run_shadow_ecs_tick(
        &self,
        tick_seq: u64,
        world: &mut ShadowEcsWorld,
        priors: &ExternalPriorStore,
        blackboard: &LogicalBlackboard,
        frame: &mut MultiRadixStateFrame,
        now_ns: u64,
        max_age_ns: u64,
    ) -> Result<ShadowEcsTickReport, String> {
        let Some(target) = self.active_target() else {
            return Err("cannot run shadow-ecs tick while detached".into());
        };
        if blackboard.target().map(|t| t.epoch_generation) != Some(target.epoch_generation) {
            return Err("blackboard epoch mismatch with HostAttachmentLifecycle".into());
        }

        let mut ingested_observations = 0usize;
        for obs in blackboard
            .observations_for_plane(AttachmentPlane::Surface)
            .into_iter()
            .chain(blackboard.observations_for_plane(AttachmentPlane::Process))
        {
            ingested_observations += world.ingest_observation(&obs)?;
        }

        world.reconcile_planes(now_ns, max_age_ns);
        world.sync_economy_from_hud();
        let seeded_priors = world.apply_external_priors(priors);
        let affordances = world.synthesize_affordances();
        let intent = EmulatorBrain::select_intent(world, &affordances);
        let command = world.lower_intent_to_command(&intent, &affordances)?;
        world.project_to_multiradix(tick_seq, &affordances, frame);

        Ok(ShadowEcsTickReport {
            epoch_generation: target.epoch_generation,
            ingested_observations,
            seeded_priors,
            affordances,
            intent,
            command,
            dirty_multiradix_cells: frame.popcnt_dirty_ro_cells(),
        })
    }

    /// Handles binary SHA-256 drift read-only: demotes verified [`ExternalPriorStore`] entries to
    /// `StaleVerified` and scans `profile` bindings carrying `aob_signature` over `module_text_bytes`
    /// to emit `Candidate`-status [`AobRecoveryCandidate`]s.
    pub fn recover_profile_bindings_on_drift(
        profile: &MemoryPlaneProfile,
        section_rva_base: u64,
        module_text_bytes: &[u8],
        priors: &mut ExternalPriorStore,
        new_sha256: &str,
    ) -> DriftRecoveryReport {
        let demoted_priors = priors.on_binary_hash_changed(new_sha256);
        let mut recovered = Vec::new();
        let mut failures = BTreeMap::new();

        for (key, spec) in &profile.bindings {
            let Some(ref aob) = spec.aob_signature else {
                continue;
            };
            match aob.scan_unique_rva(section_rva_base, module_text_bytes) {
                Ok(recovered_rva) => recovered.push(AobRecoveryCandidate {
                    binding_key: key.clone(),
                    recovered_rva,
                    status: BindingStatus::Candidate,
                }),
                Err(why) => {
                    failures.insert(key.to_string(), why);
                }
            }
        }

        DriftRecoveryReport {
            demoted_priors,
            recovered,
            failures,
        }
    }
}

/// Output produced by [`HostAttachmentLifecycle::run_shadow_ecs_tick`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ShadowEcsTickReport {
    /// Active host attach epoch generation.
    pub epoch_generation: u64,
    /// Number of blackboard observations routed into `ShadowEcsWorld`.
    pub ingested_observations: usize,
    /// Number of unobserved archetype slots seeded from `ExternalPriorStore`.
    pub seeded_priors: usize,
    /// Vetted Domain 5 legal affordances synthesized for this tick.
    pub affordances: Vec<LegalAffordance>,
    /// Game-agnostic intent chosen by [`EmulatorBrain`].
    pub intent: AbstractIntent,
    /// Lowered [`Command`] ready for `GameInputLease` (or `InspectOnly` when `HoldSafe`).
    pub command: Command,
    /// Changed cells recorded in `MultiRadixStateFrame`.
    pub dirty_multiradix_cells: u32,
}

/// Read-only recovery report emitted on binary SHA-256 drift.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DriftRecoveryReport {
    /// Number of verified priors demoted to `StaleVerified`.
    pub demoted_priors: usize,
    /// Candidate RVAs recovered via read-only AOB signature scans.
    pub recovered: Vec<AobRecoveryCandidate>,
    /// Per-binding failure diagnostics when AOB scan missed or was ambiguous.
    pub failures: BTreeMap<String, String>,
}

/// Snapshot summary returned by [`InspectAttachmentLifecycle`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttachmentLifecycleSummary {
    /// Current lifecycle state.
    pub state: AttachmentLifecycleState,
    /// Number of active observations currently on the blackboard.
    pub blackboard_key_count: usize,
}

/// Typed `MasterRegistry` capability contract for `"platform.lifecycle.host-attach"`.
pub struct InspectAttachmentLifecycle;

impl Capability for InspectAttachmentLifecycle {
    const ID: &'static str = "platform.lifecycle.host-attach";
    type Request<'a> = (&'a HostAttachmentLifecycle, &'a LogicalBlackboard);
    type Response = AttachmentLifecycleSummary;
}

/// Stateless inspector implementing [`InspectAttachmentLifecycle`].
pub struct AttachmentLifecycleInspector;

impl CapabilityProvider<InspectAttachmentLifecycle> for AttachmentLifecycleInspector {
    const REGISTRY: &'static ModuleRegistry = &REGISTRY;

    fn invoke(
        &self,
        (lifecycle, blackboard): (&HostAttachmentLifecycle, &LogicalBlackboard),
    ) -> AttachmentLifecycleSummary {
        AttachmentLifecycleSummary {
            state: lifecycle.state().clone(),
            blackboard_key_count: blackboard.len(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use maelstrom_core::logical_contract::{
        AttachmentPlane, LogicalKey, LogicalValue, Observation,
    };
    use maelstrom_core::maelstrom_vm::ClientMemorySample;
    use maelstrom_core::memory_reader::SparseMockMemory;

    const SHA: &str = "12fe6958c6b4b993856bdadca1a631263666d57c561d373c748360e43c92b960";

    struct MutableMockProbe {
        sample: Option<ClientMemorySample>,
    }

    impl ClientProcessProbe for MutableMockProbe {
        fn sample_hwnd(&self, _hwnd: u64) -> Option<ClientMemorySample> {
            self.sample.clone()
        }
    }

    fn pinned_manifest() -> AdapterManifest {
        let mut m = AdapterManifest::from_json(
            r#"{"schema_version":1,"game_id":"w101","pack_revision":"0.1.0"}"#,
        )
        .unwrap();
        m.pin_build_fingerprint("w101", SHA).unwrap();
        m
    }

    #[test]
    fn host_lifecycle_attaches_fences_epochs_and_wipes_both_planes_on_crash_or_pid_recycle() {
        let mut lc = HostAttachmentLifecycle::new();
        let mut bb = LogicalBlackboard::new();
        let manifest = pinned_manifest();
        let mut probe = MutableMockProbe {
            sample: Some(ClientMemorySample {
                process_id: 7001,
                image_hash: SHA.into(),
                module_base: 0x7FF6_0000_0000,
                observed_blocks: Vec::new(),
            }),
        };

        // 1. Clean attach allocates epoch 1.
        let desc1 = lc
            .attach_verified(
                &probe,
                &manifest,
                "w101",
                "WizardGraphicalClient.exe",
                0xBEEF,
                &mut bb,
            )
            .expect("attach 1");
        assert_eq!(desc1.epoch_generation, 1);

        bb.ingest(Observation {
            key: LogicalKey::new("ui.play.visible").unwrap(),
            value: LogicalValue::Bool(true),
            timestamp_ns: 100,
            plane: AttachmentPlane::Surface,
            source: "maelstrom.uia".into(),
            epoch_generation: 1,
        })
        .unwrap();
        assert_eq!(bb.len(), 1);
        assert_eq!(
            lc.poll_liveness(&probe, &mut bb, |_, _| {}),
            LivenessVerdict::Healthy {
                epoch_generation: 1
            }
        );

        // 2. Process crash (`sample_hwnd` -> None) detaches both planes and wipes blackboard.
        probe.sample = None;
        let mut torn_down_pid = 0u32;
        let verdict = lc.poll_liveness(&probe, &mut bb, |t, _| torn_down_pid = t.pid);
        assert!(matches!(
            verdict,
            LivenessVerdict::DetachedOnFault {
                invalidated_epoch: 1,
                ..
            }
        ));
        assert_eq!(torn_down_pid, 7001);
        assert!(bb.is_empty());
        assert!(lc.active_target().is_none());

        // 3. Restart on new PID 8002 gets epoch 2; stale epoch-1 observations are rejected.
        probe.sample = Some(ClientMemorySample {
            process_id: 8002,
            image_hash: SHA.into(),
            module_base: 0x7FF6_1000_0000,
            observed_blocks: Vec::new(),
        });
        let desc2 = lc
            .attach_verified(
                &probe,
                &manifest,
                "w101",
                "WizardGraphicalClient.exe",
                0xBEEF,
                &mut bb,
            )
            .expect("attach 2");
        assert_eq!(desc2.epoch_generation, 2);
        assert!(bb
            .ingest(Observation {
                key: LogicalKey::new("ui.play.visible").unwrap(),
                value: LogicalValue::Bool(false),
                timestamp_ns: 200,
                plane: AttachmentPlane::Surface,
                source: "maelstrom.uia".into(),
                epoch_generation: 1,
            })
            .is_err());

        // 4. Recycled HWND (PID 8002 -> 9003 without detach) faults immediately!
        probe.sample = Some(ClientMemorySample {
            process_id: 9003,
            image_hash: SHA.into(),
            module_base: 0x7FF6_1000_0000,
            observed_blocks: Vec::new(),
        });
        assert!(matches!(
            lc.poll_liveness(&probe, &mut bb, |_, _| {}),
            LivenessVerdict::DetachedOnFault {
                invalidated_epoch: 2,
                ..
            }
        ));
    }

    #[test]
    fn memory_plane_poll_enforces_telemetry_policy_and_publishes_to_blackboard() {
        let mut reg = MasterRegistry::default();
        reg.register(&[
            &REGISTRY,
            &crate::client_probe::REGISTRY,
            &crate::onboard_attach::REGISTRY,
            &maelstrom_core::logical_contract::REGISTRY,
            &maelstrom_core::memory_plane::REGISTRY,
            &maelstrom_core::memory_reader::REGISTRY,
        ])
        .unwrap();

        let mut lc = HostAttachmentLifecycle::new();
        let mut bb = LogicalBlackboard::new();
        let probe = MutableMockProbe {
            sample: Some(ClientMemorySample {
                process_id: 5000,
                image_hash: SHA.into(),
                module_base: 0x7FF6_0000_0000,
                observed_blocks: Vec::new(),
            }),
        };
        lc.attach_verified(
            &probe,
            &pinned_manifest(),
            "w101",
            "WizardGraphicalClient.exe",
            0x2222,
            &mut bb,
        )
        .unwrap();

        let profile = MemoryPlaneProfile::from_json(&format!(
            r#"{{
              "schema_version": 1,
              "game_id": "w101",
              "pinned_build_fingerprint": "w101-sha256:{SHA}",
              "pointer_width_bytes": 8,
              "bindings": {{
                "world.player.hp": {{
                  "module": "WizardGraphicalClient.exe",
                  "offsets": ["0x200"],
                  "value_type": {{ "kind": "i32_le" }},
                  "status": "Verified"
                }}
              }}
            }}"#
        ))
        .unwrap();

        let mut mem = SparseMockMemory::default();
        mem.write_u32_le(0x7FF6_0000_0200, 2450);
        let mut modules = BTreeMap::new();
        modules.insert(
            "WizardGraphicalClient.exe".into(),
            ModuleRegion {
                base_addr: 0x7FF6_0000_0000,
                image_size: 0x10_000,
            },
        );

        // Default UI-only policy (`allow_memory_telemetry: false`) denies memory poll fail-closed.
        let denied_policy = MemoryTelemetryPolicy::default();
        assert!(lc
            .poll_memory_plane(
                &reg,
                &denied_policy,
                &profile,
                modules.clone(),
                true,
                1_000,
                &mut mem,
                &mut bb,
            )
            .is_err());
        assert!(bb.is_empty());

        // Authorized read-only policy populates blackboard cleanly.
        let allowed_policy = MemoryTelemetryPolicy {
            allow_memory_telemetry: true,
            anti_cheat_detected: false,
            read_only_only: true,
        };
        let rep = lc
            .poll_memory_plane(
                &reg,
                &allowed_policy,
                &profile,
                modules,
                true,
                1_000,
                &mut mem,
                &mut bb,
            )
            .unwrap();
        assert_eq!(rep.observations.len(), 1);
        assert_eq!(
            bb.get(&LogicalKey::new("world.player.hp").unwrap())
                .map(|o| &o.value),
            Some(&LogicalValue::Int(2450))
        );
    }

    #[test]
    fn host_lifecycle_runs_shadow_ecs_tick_and_recovers_aob_on_drift() {
        use maelstrom_core::external_prior::{
            ExternalPrior, PriorKind, PriorProvenance, PriorSourceKind, TrustLevel,
        };
        use maelstrom_core::logical_contract::{CommandAction, Observation};
        use maelstrom_core::memory_plane::{
            AobSignatureSpec, MemoryBindingSpec, MemoryValueType, OffsetSpec,
        };
        use maelstrom_core::native_lexicon::{
            AffordanceAction, GameLexiconPack, MacroPhase, NativeLabel, SpaceModel,
            SpaceTimeTopology, TimeModel,
        };

        let mut lc = HostAttachmentLifecycle::new();
        let mut bb = LogicalBlackboard::new();
        let manifest = pinned_manifest();
        let probe = MutableMockProbe {
            sample: Some(ClientMemorySample {
                process_id: 4242,
                image_hash: SHA.into(),
                module_base: 0x7FF6_0000_0000,
                observed_blocks: Vec::new(),
            }),
        };
        let target = lc
            .attach_verified(
                &probe,
                &manifest,
                "w101",
                "WizardGraphicalClient.exe",
                0x10020,
                &mut bb,
            )
            .expect("attach");

        let pack = GameLexiconPack::from_json(
            r#"{
              "schema_version": 1,
              "workspace_id": "w101",
              "pack_revision": "w101-v1.0.0",
              "game_build_fingerprint": "12fe6958c6b4b993856bdadca1a631263666d57c561d373c748360e43c92b960",
              "presets": ["vital_hud", "spatial_3d_zone"],
              "maelstrom_surface": {
                "ui_mounts": [
                  {
                    "mount_id": "w101.hud.interact",
                    "skeleton_path": "/ui/prompts/interact",
                    "widget_kind": "prompt",
                    "sensor_ref": "hud.prompt_text",
                    "obs_label": "obs.ui.prompt_text"
                  }
                ],
                "action_mounts": [
                  {
                    "binding_ref": "Interact",
                    "verb": "Manipulate",
                    "act_label": "act.manipulate.interact",
                    "target_skeleton_path": "/ui/prompts/interact",
                    "status": "Verified",
                    "provenance": "ManualSeed"
                  }
                ]
              },
              "marionette_process": { "mode": "unsupported", "backend_mounts": [] },
              "archetypes": {},
              "verb_bindings": {}
            }"#,
        )
        .unwrap();
        let mut world = ShadowEcsWorld::from_pack(&pack).unwrap();
        world.macro_phase = MacroPhase::ActiveExploration;
        world.topology = SpaceTimeTopology {
            space: SpaceModel::FreeRoam3D,
            time: TimeModel::RealTime,
        };
        bb.ingest(Observation {
            key: LogicalKey::new("hud.prompt_text").unwrap(),
            value: LogicalValue::Text("Press X".into()),
            timestamp_ns: 2_000,
            plane: AttachmentPlane::Surface,
            source: "surface.ocr".into(),
            epoch_generation: target.epoch_generation,
        })
        .unwrap();

        let mut priors = ExternalPriorStore::new();
        priors
            .insert(ExternalPrior {
                id: 1,
                trust: TrustLevel::VerifiedMemory,
                provenance: PriorProvenance {
                    source_id: 9,
                    source_uri: "https://wiki.example/w101".into(),
                    source_kind: PriorSourceKind::WikiCatalog,
                    app_version_sha256: SHA.into(),
                    confirmations: 2,
                    contradictions: 0,
                    ingested_at_ms: 100,
                },
                kind: PriorKind::StaticFact {
                    target_archetype: "w101:high_loremagus".into(),
                    component: Some(NativeLabel::parse("reality.tier.boss").unwrap()),
                    property_key: None,
                    property_value: None,
                },
            })
            .unwrap();

        let mut frame = MultiRadixStateFrame::new();
        let rep = lc
            .run_shadow_ecs_tick(1, &mut world, &priors, &bb, &mut frame, 2_500, 500_000)
            .expect("shadow tick");
        assert_eq!(rep.ingested_observations, 1);
        assert!(matches!(
            rep.intent.action,
            AffordanceAction::InteractTarget
        ));
        assert!(matches!(rep.command.action, CommandAction::TapKey { .. }));
        assert!(rep.dirty_multiradix_cells > 0);

        // Drift recovery demotes Verified prior to StaleVerified & recovers Candidate AOB RVA.
        let mut bindings = BTreeMap::new();
        bindings.insert(
            LogicalKey::new("world.player.hp").unwrap(),
            MemoryBindingSpec {
                module: "WizardGraphicalClient.exe".into(),
                offsets: vec![OffsetSpec::Unsigned(0x100)],
                value_type: MemoryValueType::I32Le,
                status: BindingStatus::Verified,
                guard: None,
                bounds: None,
                equality_fence: true,
                aob_signature: Some(AobSignatureSpec {
                    pattern: "48 8B 05 ?? ?? ?? ?? 48 85 C0".into(),
                    rip_disp_offset: Some(3),
                    rip_insn_len: Some(7),
                }),
            },
        );
        let drifted_sha = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
        let profile = MemoryPlaneProfile {
            schema_version: 1,
            game_id: "w101".into(),
            pinned_build_fingerprint: format!("w101-sha256:{SHA}"),
            pointer_width_bytes: 8,
            bindings,
            collections: Default::default(),
        };
        let mut text = vec![0x90, 0x48, 0x8B, 0x05];
        text.extend_from_slice(&0x0010_0000i32.to_le_bytes());
        text.extend_from_slice(&[0x48, 0x85, 0xC0]);

        let drift = HostAttachmentLifecycle::recover_profile_bindings_on_drift(
            &profile,
            0x1000,
            &text,
            &mut priors,
            drifted_sha,
        );
        assert_eq!(drift.demoted_priors, 1);
        assert_eq!(drift.recovered.len(), 1);
        assert_eq!(drift.recovered[0].status, BindingStatus::Candidate);
        assert_eq!(drift.recovered[0].recovered_rva, 0x0010_1008);
        assert_eq!(priors.get(1).unwrap().trust, TrustLevel::StaleVerified);
    }
}
