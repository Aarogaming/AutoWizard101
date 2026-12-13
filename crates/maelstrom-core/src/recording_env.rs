//! `recording_env`: Game-neutral recorded encounter replay provider (`PROP-RECORDING-ENV-01`)
//! and typed encounter adapter contracts (Beacon Watch escort feedback).
//!
//! # Architecture & Safety Invariants
//! 1. **Immutable Hash-Pinned Inputs:** Every referenced video chunk, UI-tree snapshot/delta,
//!    telemetry snapshot, visible-control list, input record, and outcome label carries a
//!    64-hex SHA-256 digest checked at import time. Corrupt or missing assets fail closed.
//! 2. **Strict Replay Namespace & Zero Physical Input:** Every emitted observation is tagged
//!    with [`ReplayNamespace`] (`"replay::<session_id>"`) whose [`ReplayNamespace::allows_physical_dispatch`]
//!    is unconditionally `false`. Virtual dispatches emit idempotent [`VirtualDispatchReceipt`]s
//!    and never authorize OS input.
//! 3. **Causal Barrier (No Future / Scorer Leakage):** [`RecordedEncounterProvider::observe_up_to`]
//!    exposes only frames with `virtual_time_ms <= decision_time_ms` and strips all out-of-band
//!    [`ScorerTruthLabel`] records.
//! 4. **Single-Provider Ablation & Provenance:** Observations can be emitted with `PixelsOnly`,
//!    `UiTreeOnly`, `TelemetryOnly`, or `FusedAll` modality masks. Every field carries
//!    [`FieldProvenance`] (source, age, confidence, missingness, conflict), and UI-tree ancestry
//!    is reconstructed strictly from captured `parent_id` links without inventing parents.
//! 5. **Filmed Consequence vs. Labeled Simulation:** Matching the filmed action scores against
//!    observed consequences; alternate actions branch into a [`LabeledSimulationBranch`] carrying
//!    explicit ruleset ID, opponent assumptions, and an explicit `unknown_prob` bucket.
//! 6. **Fail-Closed Validation:** Empty timelines, zero-sample calibration summaries, invalid
//!    probability distributions, stale session/window bindings, expired deadlines, or cross-window
//!    leakage always return `Err(RecordingEnvError::...)` rather than `Ok`.
//! 7. **Multi-Window Encounter Arbitration (`PROP-RECORDING-ENV-01` Req. 4 & 5):**
//!    [`MultiWindowEncounterArbiter`] coordinates `N >= 1` simultaneous recorded encounters across
//!    distinct `target_window_id`s. Any registered window may be observed concurrently without
//!    focus churn, while virtual dispatch requires an explicit [`WindowSwitchReceipt`] to the
//!    intended window, exact `(encounter_id, revision)` binding, unexpired [`WindowTurnDeadline`],
//!    and preserves exactly-once virtual receipts across `A -> B -> A` window switches.

use crate::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[crate::data_service::CallSpec {
        capability: "core.replay.recorded-encounter",
        inputs: &["recorded-assets"],
        outputs: &["replay-observations"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

use alloc::collections::{BTreeMap, BTreeSet};
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

/// Prefix enforcing explicit replay isolation in `MaelstromDataService` and pipe streams.
pub const REPLAY_NAMESPACE_PREFIX: &str = "replay::";

/// Maximum allowed deviation from `1.0` for normalized probability simplex checks.
const PROBABILITY_SUM_EPSILON: f64 = 1e-4;

/// Fail-closed error taxonomy for `PROP-RECORDING-ENV-01` import, playback, and scoring.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum RecordingEnvError {
    InvalidManifest(String),
    EmptyTimeline,
    MissingAsset {
        asset_id: String,
    },
    CorruptAssetHash {
        asset_id: String,
        expected: String,
        actual: String,
    },
    StaleIdentity {
        expected_session: String,
        actual_session: String,
    },
    CrossWindowLeakage {
        expected_window: String,
        actual_window: String,
    },
    NoObservationAtTime {
        decision_time_ms: u64,
    },
    FutureObservationRequested {
        decision_time_ms: u64,
        latest_allowed_ms: u64,
    },
    DuplicateVirtualDispatch {
        decision_time_ms: u64,
        revision: u64,
    },
    IllegalAction {
        action_id: String,
    },
    InvalidDistribution(String),
    EmptyCalibrationSample,
    EmptyArbiter,
    UnknownWindow {
        window_id: String,
    },
    DuplicateWindowRegistration {
        window_id: String,
    },
    DuplicateSessionRegistration {
        session_id: String,
    },
    WindowFocusMismatch {
        active_window: String,
        requested_window: String,
    },
    StaleBindingMismatch {
        window_id: String,
        expected_encounter_id: String,
        actual_encounter_id: String,
        expected_revision: u64,
        actual_revision: u64,
    },
    DecisionDeadlineExpired {
        window_id: String,
        decision_time_ms: u64,
        deadline_ms: u64,
    },
}

/// Explicit replay namespace preventing recorded facts from ever dispatching physical input.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct ReplayNamespace(String);

impl ReplayNamespace {
    /// Creates a validated replay namespace `"replay::<session_id>"`.
    pub fn new(session_id: &str) -> Result<Self, RecordingEnvError> {
        let trimmed = session_id.trim();
        if trimmed.is_empty() || trimmed.contains('/') || trimmed.contains('\\') {
            return Err(RecordingEnvError::InvalidManifest(
                "session_id must be non-empty and free of path separators".to_string(),
            ));
        }
        Ok(Self(format!("{REPLAY_NAMESPACE_PREFIX}{trimmed}")))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Recorded replay namespaces NEVER permit physical OS input dispatch.
    pub const fn allows_physical_dispatch(&self) -> bool {
        false
    }
}

/// Kind of immutable asset pinned in a [`RecordingManifest`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum RecordedAssetKind {
    VideoChunk,
    UiTreeSnapshot,
    UiTreeDelta,
    TelemetrySnapshot,
    VisibleControls,
    InputEvent,
    OutcomeLabel,
}

/// Immutable hash-pinned reference to a recorded artifact.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecordedAssetRef {
    pub asset_id: String,
    pub relative_path: String,
    pub sha256: String,
    pub kind: RecordedAssetKind,
    pub byte_len: u64,
}

/// Capture geometry and build/schema provenance preserved on every recording manifest.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ViewportMetadata {
    pub width: u32,
    pub height: u32,
    pub dpi: u32,
    pub build_id: String,
    pub schema_version: u32,
}

/// Clock alignment and uncertainty envelope between source capture clocks and virtual time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClockAlignment {
    pub source_clock_ms: u64,
    pub virtual_time_ms: u64,
    pub uncertainty_ms: u64,
    pub gap_ms: u64,
}

/// Per-field observation provenance (source, age, confidence, missingness, and conflict state).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FieldProvenance {
    pub source: String,
    pub age_ms: u64,
    pub confidence: f64,
    pub missing: bool,
    pub conflict: Option<String>,
}

impl FieldProvenance {
    pub fn observed(source: impl Into<String>, age_ms: u64, confidence: f64) -> Self {
        Self {
            source: source.into(),
            age_ms,
            confidence: confidence.clamp(0.0, 1.0),
            missing: false,
            conflict: None,
        }
    }

    pub fn missing(source: impl Into<String>) -> Self {
        Self {
            source: source.into(),
            age_ms: 0,
            confidence: 0.0,
            missing: true,
            conflict: None,
        }
    }
}

/// Subject, session, encounter, actor, round, revision, and card instance binding.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ObservationBinding {
    pub target_session_id: String,
    pub target_window_id: String,
    pub encounter_id: String,
    pub actor_id: String,
    pub round: Option<u32>,
    pub revision: u64,
    pub card_instance_id: Option<String>,
}

/// Modality mask describing which observation providers contributed to a snapshot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ReplayModalityMask {
    pub pixels: bool,
    pub ui_tree: bool,
    pub telemetry: bool,
}

/// Single-provider ablation or fused playback mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReplayProviderMode {
    PixelsOnly,
    UiTreeOnly,
    TelemetryOnly,
    FusedAll,
}

impl ReplayProviderMode {
    pub const fn mask(self) -> ReplayModalityMask {
        match self {
            Self::PixelsOnly => ReplayModalityMask {
                pixels: true,
                ui_tree: false,
                telemetry: false,
            },
            Self::UiTreeOnly => ReplayModalityMask {
                pixels: false,
                ui_tree: true,
                telemetry: false,
            },
            Self::TelemetryOnly => ReplayModalityMask {
                pixels: false,
                ui_tree: false,
                telemetry: true,
            },
            Self::FusedAll => ReplayModalityMask {
                pixels: true,
                ui_tree: true,
                telemetry: true,
            },
        }
    }
}

/// Ordered interrupt / boss cheat contract (promoted from Beacon Watch escort qualification).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OrderedInterruptSpec {
    pub order_index: u32,
    pub actor_id: String,
    pub trigger_kind: String,
    pub effect_summary: String,
    pub lethal_if_triggered: bool,
    pub provenance: FieldProvenance,
}

/// Timed ward/shield mitigation expiry contract (promoted from Beacon Watch escort qualification).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MitigationExpiry {
    pub subject_id: String,
    pub label: String,
    pub remaining_turns: u32,
    pub absorption_pct: f64,
    pub provenance: FieldProvenance,
}

/// Party or ally vital entry (promoted from Beacon Watch escort qualification).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PartyVitalEntry {
    pub actor_id: String,
    pub is_self: bool,
    pub hp: u32,
    pub max_hp: u32,
    pub incoming_pressure: f64,
    pub provenance: FieldProvenance,
}

impl PartyVitalEntry {
    pub fn hp_ratio(&self) -> f64 {
        if self.max_hp == 0 {
            0.0
        } else {
            (self.hp as f64 / self.max_hp as f64).clamp(0.0, 1.0)
        }
    }
}

/// Three-way win/loss/ongoing + explicit unknown-outcome probability distribution per horizon.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OutcomeDistribution {
    pub horizon_turns: u32,
    pub win_prob: f64,
    pub loss_prob: f64,
    pub ongoing_prob: f64,
    pub unknown_prob: f64,
    pub ruleset_id: String,
    pub opponent_assumptions: Vec<String>,
}

impl OutcomeDistribution {
    /// Fails closed if any probability is non-finite, negative, or does not sum to `1.0`.
    pub fn validate(&self) -> Result<(), RecordingEnvError> {
        let probs = [
            self.win_prob,
            self.loss_prob,
            self.ongoing_prob,
            self.unknown_prob,
        ];
        if probs.iter().any(|p| !p.is_finite() || *p < 0.0 || *p > 1.0) {
            return Err(RecordingEnvError::InvalidDistribution(
                "probabilities must be finite and within [0, 1]".to_string(),
            ));
        }
        let sum: f64 = probs.iter().sum();
        if (sum - 1.0).abs() > PROBABILITY_SUM_EPSILON {
            return Err(RecordingEnvError::InvalidDistribution(format!(
                "probabilities sum to {sum:.6}, expected 1.0"
            )));
        }
        if self.ruleset_id.trim().is_empty() {
            return Err(RecordingEnvError::InvalidDistribution(
                "ruleset_id must be non-empty".to_string(),
            ));
        }
        Ok(())
    }

    /// Canonical Beacon Watch objective utility (`win_prob - loss_prob`).
    pub fn net_victory_margin(&self) -> f64 {
        self.win_prob - self.loss_prob
    }
}

/// Captured UI-tree node; ancestry is reconstructed ONLY from captured `parent_id` links.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiTreeNodeRef {
    pub node_id: String,
    pub parent_id: Option<String>,
    pub name: String,
    pub kind: String,
    pub visible: bool,
    pub enabled: bool,
}

/// Reconstructs an ancestry chain from `node_id` upward strictly using captured `parent_id` edges.
/// Never invents synthetic root or parent nodes; stops on missing parents or cycles.
pub fn reconstruct_captured_ancestry(nodes: &[UiTreeNodeRef], node_id: &str) -> Vec<String> {
    let by_id: BTreeMap<&str, &UiTreeNodeRef> =
        nodes.iter().map(|n| (n.node_id.as_str(), n)).collect();
    let mut chain = Vec::new();
    let mut visited = BTreeSet::new();
    let mut cursor = Some(node_id);
    while let Some(id) = cursor {
        if !visited.insert(id) {
            break;
        }
        let Some(node) = by_id.get(id) else {
            break;
        };
        chain.push(node.node_id.clone());
        cursor = node.parent_id.as_deref();
    }
    chain
}

/// Neutral entity entry mapped from raw W101 or other game observations.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NeutralEntityState {
    pub entity_id: String,
    pub role: String,
    pub label: String,
    pub health_ratio: Option<f64>,
    pub provenance: FieldProvenance,
}

/// Legal action candidate available at decision time.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LegalActionCandidate {
    pub action_id: String,
    pub label: String,
    pub card_instance_id: Option<String>,
    pub target_actor_id: Option<String>,
    pub legal: bool,
    pub provenance: FieldProvenance,
}

/// Synchronized game-neutral observation published into `MaelstromDataService` under `replay::*`.
/// Never contains future frames or out-of-band scorer truth labels.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NeutralRecordedObservation {
    pub replay_namespace: ReplayNamespace,
    pub binding: ObservationBinding,
    pub clock: ClockAlignment,
    pub modalities: ReplayModalityMask,
    pub in_combat: Option<bool>,
    pub entities: Vec<NeutralEntityState>,
    pub party_vitals: Vec<PartyVitalEntry>,
    pub ordered_interrupts: Vec<OrderedInterruptSpec>,
    pub mitigation_expiries: Vec<MitigationExpiry>,
    pub legal_action_candidates: Vec<LegalActionCandidate>,
    pub ui_tree_nodes: Vec<UiTreeNodeRef>,
    pub events: Vec<String>,
    pub field_provenance: BTreeMap<String, FieldProvenance>,
    pub raw_unknown_fields: BTreeMap<String, serde_json::Value>,
}

/// Out-of-band scorer-only truth label (`PROP-ORACLE-01`), strictly isolated from player reads.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScorerTruthLabel {
    pub decision_time_ms: u64,
    pub filmed_action_id: String,
    pub filmed_target_actor_id: Option<String>,
    pub observed_outcome: String,
    pub horizon_turns: u32,
}

/// One recorded frame slice inside a [`RecordingManifest`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecordedFrameRecord {
    pub frame_id: String,
    pub clock: ClockAlignment,
    pub binding: ObservationBinding,
    pub asset_ids: Vec<String>,
    pub pixel_observation: Option<NeutralRecordedObservation>,
    pub ui_tree_observation: Option<NeutralRecordedObservation>,
    pub telemetry_observation: Option<NeutralRecordedObservation>,
    pub raw_unknown_fields: BTreeMap<String, serde_json::Value>,
    /// Scorer-only label, stripped before any observation leaves the provider.
    pub scorer_truth: Option<ScorerTruthLabel>,
}

/// Complete hash-pinned manifest for a recorded encounter session.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecordingManifest {
    pub schema_version: u32,
    pub session_id: String,
    pub target_window_id: String,
    pub game_id: String,
    pub viewport: ViewportMetadata,
    pub assets: Vec<RecordedAssetRef>,
    pub frames: Vec<RecordedFrameRecord>,
}

/// Exactly-once virtual dispatch receipt emitted by replay playback (never physical OS input).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VirtualDispatchReceipt {
    pub replay_namespace: ReplayNamespace,
    pub decision_time_ms: u64,
    /// Virtual time of the recorded frame the decision observed. Receipts and scorer truth are
    /// keyed on this, not on the query time, so retrying a moment later is the same decision.
    #[serde(default)]
    pub observed_frame_time_ms: u64,
    pub revision: u64,
    pub action_id: String,
    pub target_actor_id: Option<String>,
    pub physical_input_dispatched: bool,
}

/// Distinguishes consequences observed in the recording from branched simulation forecasts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ConsequenceSource {
    ObservedFilmedCast {
        observed_outcome: String,
    },
    LabeledSimulation {
        ruleset_id: String,
        opponent_assumptions: Vec<String>,
        distribution: OutcomeDistribution,
    },
}

/// Scoring output comparing a virtual dispatch receipt against isolated scorer truth.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReplayDecisionScore {
    pub decision_time_ms: u64,
    pub action_legal: bool,
    pub matched_filmed_action: bool,
    pub matched_filmed_target: bool,
    pub consequence: ConsequenceSource,
}

/// Deterministic perturbation schedule for controlled difficulty & ablation testing.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReplayPerturbationSchedule {
    pub seed: u64,
    pub observation_lag_ms: u64,
    pub drop_every_n: Option<u64>,
    pub hide_intents: bool,
    pub inject_interrupt_overlap: bool,
    pub scale_shift_ratio: f64,
    pub deadline_ms: Option<u64>,
}

impl Default for ReplayPerturbationSchedule {
    fn default() -> Self {
        Self {
            seed: 0,
            observation_lag_ms: 0,
            drop_every_n: None,
            hide_intents: false,
            inject_interrupt_overlap: false,
            scale_shift_ratio: 1.0,
            deadline_ms: None,
        }
    }
}

/// Preserved failure counterexample recorded during replay calibration.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CalibrationCounterexample {
    pub encounter_id: String,
    pub decision_time_ms: u64,
    pub reason: String,
    pub chosen_action_id: String,
}

/// Aggregated calibration metrics across held-out encounters.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReplayCalibrationSummary {
    pub sample_count: usize,
    pub legality_rate: f64,
    pub target_accuracy: f64,
    pub abstention_rate: f64,
    pub mean_reaction_latency_ms: f64,
    pub mean_three_way_brier: f64,
    pub wilson_95_half_width: f64,
    pub counterexamples: Vec<CalibrationCounterexample>,
}

/// Accumulates held-out replay evaluation metrics and fails closed on zero samples.
#[derive(Debug, Clone, Default)]
pub struct ReplayCalibrationAccumulator {
    total: usize,
    legal_count: usize,
    target_hits: usize,
    abstentions: usize,
    reaction_latency_sum_ms: f64,
    brier_sum: f64,
    counterexamples: Vec<CalibrationCounterexample>,
}

impl ReplayCalibrationAccumulator {
    pub fn record_sample(
        &mut self,
        encounter_id: &str,
        decision_time_ms: u64,
        chosen_action_id: &str,
        action_legal: bool,
        target_matched: bool,
        abstained: bool,
        reaction_latency_ms: f64,
        predicted: &OutcomeDistribution,
        actual_outcome: &str,
    ) -> Result<(), RecordingEnvError> {
        predicted.validate()?;
        self.total += 1;
        if action_legal {
            self.legal_count += 1;
        }
        if target_matched {
            self.target_hits += 1;
        }
        if abstained {
            self.abstentions += 1;
        }
        self.reaction_latency_sum_ms += reaction_latency_ms.max(0.0);

        let (y_win, y_loss, y_ongoing) = match actual_outcome {
            "win" => (1.0, 0.0, 0.0),
            "loss" => (0.0, 1.0, 0.0),
            _ => (0.0, 0.0, 1.0),
        };
        let brier = ((predicted.win_prob - y_win).powi(2)
            + (predicted.loss_prob - y_loss).powi(2)
            + (predicted.ongoing_prob - y_ongoing).powi(2))
            / 3.0;
        self.brier_sum += brier;

        if !action_legal || (!abstained && !target_matched) {
            self.counterexamples.push(CalibrationCounterexample {
                encounter_id: encounter_id.to_string(),
                decision_time_ms,
                reason: if !action_legal {
                    "illegal-action".to_string()
                } else {
                    "target-mismatch".to_string()
                },
                chosen_action_id: chosen_action_id.to_string(),
            });
        }
        Ok(())
    }

    /// Finalizes metrics; fails closed when zero samples were recorded.
    pub fn finalize(&self) -> Result<ReplayCalibrationSummary, RecordingEnvError> {
        if self.total == 0 {
            return Err(RecordingEnvError::EmptyCalibrationSample);
        }
        let n = self.total as f64;
        let p = self.target_hits as f64 / n;
        // Normal-approximation 95% Wilson half-width (z = 1.96).
        let z = 1.96_f64;
        let z2 = z * z;
        let denom = 1.0 + z2 / n;
        let half_width = (z / denom) * ((p * (1.0 - p) / n) + (z2 / (4.0 * n * n))).sqrt();
        Ok(ReplayCalibrationSummary {
            sample_count: self.total,
            legality_rate: self.legal_count as f64 / n,
            target_accuracy: p,
            abstention_rate: self.abstentions as f64 / n,
            mean_reaction_latency_ms: self.reaction_latency_sum_ms / n,
            mean_three_way_brier: self.brier_sum / n,
            wilson_95_half_width: half_width,
            counterexamples: self.counterexamples.clone(),
        })
    }
}

/// Checks whether a string is a canonical 64-character lowercase/uppercase hex SHA-256 digest.
fn is_valid_sha256_hex(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// True when `path` is a plain relative path that stays inside the recording directory: not
/// empty, no leading `/` or `\` (a rooted path replaces the base on `Path::join`), no `:`
/// (drive letters, alternate data streams) and no `..` segment. Callers check this before
/// reading an asset from disk; [`RecordedEncounterProvider::import`] checks it again.
pub fn is_safe_relative_asset_path(path: &str) -> bool {
    !path.is_empty()
        && !path.starts_with(['/', '\\'])
        && !path.contains(':')
        && path.split(['/', '\\']).all(|seg| seg != "..")
}

/// Deterministic virtual-time provider over a hash-pinned [`RecordingManifest`].
#[derive(Debug, Clone)]
pub struct RecordedEncounterProvider {
    namespace: ReplayNamespace,
    manifest: RecordingManifest,
    virtual_time_ms: u64,
    scorer_truth: BTreeMap<u64, ScorerTruthLabel>,
    emitted_receipts: BTreeSet<(u64, u64)>,
}

impl RecordedEncounterProvider {
    /// Imports and validates a [`RecordingManifest`] against externally verified SHA-256 digests.
    /// Fails closed on empty timelines, corrupt/missing asset hashes, stale session IDs, or
    /// cross-window leakage.
    pub fn import(
        mut manifest: RecordingManifest,
        verified_asset_hashes: &BTreeMap<String, String>,
    ) -> Result<Self, RecordingEnvError> {
        let namespace = ReplayNamespace::new(&manifest.session_id)?;
        if manifest.target_window_id.trim().is_empty() || manifest.game_id.trim().is_empty() {
            return Err(RecordingEnvError::InvalidManifest(
                "target_window_id and game_id must be non-empty".to_string(),
            ));
        }
        if manifest.viewport.width == 0
            || manifest.viewport.height == 0
            || manifest.viewport.dpi == 0
        {
            return Err(RecordingEnvError::InvalidManifest(
                "viewport width, height, and dpi must be positive".to_string(),
            ));
        }
        if manifest.frames.is_empty() {
            return Err(RecordingEnvError::EmptyTimeline);
        }

        // Verify all declared asset digests against supplied verified hashes.
        let mut declared_assets = BTreeSet::new();
        for asset in &manifest.assets {
            if !is_safe_relative_asset_path(&asset.relative_path) {
                return Err(RecordingEnvError::InvalidManifest(format!(
                    "asset '{}' has unsafe relative_path '{}'",
                    asset.asset_id, asset.relative_path
                )));
            }
            if !is_valid_sha256_hex(&asset.sha256) {
                return Err(RecordingEnvError::InvalidManifest(format!(
                    "asset '{}' has invalid sha256 digest",
                    asset.asset_id
                )));
            }
            let Some(actual) = verified_asset_hashes.get(&asset.asset_id) else {
                return Err(RecordingEnvError::MissingAsset {
                    asset_id: asset.asset_id.clone(),
                });
            };
            if !actual.eq_ignore_ascii_case(&asset.sha256) {
                return Err(RecordingEnvError::CorruptAssetHash {
                    asset_id: asset.asset_id.clone(),
                    expected: asset.sha256.clone(),
                    actual: actual.clone(),
                });
            }
            declared_assets.insert(asset.asset_id.clone());
        }

        // Verify monotonicity, session/window binding, asset references, and strip scorer truth.
        let mut prev_t: Option<u64> = None;
        let mut frame_ids = BTreeSet::new();
        let mut scorer_truth = BTreeMap::new();
        for frame in &mut manifest.frames {
            if !frame_ids.insert(frame.frame_id.clone()) {
                return Err(RecordingEnvError::InvalidManifest(format!(
                    "duplicate frame_id '{}'",
                    frame.frame_id
                )));
            }
            if let Some(prev) = prev_t {
                if frame.clock.virtual_time_ms < prev {
                    return Err(RecordingEnvError::InvalidManifest(format!(
                        "non-monotonic virtual_time_ms: {} < {}",
                        frame.clock.virtual_time_ms, prev
                    )));
                }
            }
            prev_t = Some(frame.clock.virtual_time_ms);

            if frame.binding.target_session_id != manifest.session_id {
                return Err(RecordingEnvError::StaleIdentity {
                    expected_session: manifest.session_id.clone(),
                    actual_session: frame.binding.target_session_id.clone(),
                });
            }
            if frame.binding.target_window_id != manifest.target_window_id {
                return Err(RecordingEnvError::CrossWindowLeakage {
                    expected_window: manifest.target_window_id.clone(),
                    actual_window: frame.binding.target_window_id.clone(),
                });
            }
            for asset_id in &frame.asset_ids {
                if !declared_assets.contains(asset_id) {
                    return Err(RecordingEnvError::MissingAsset {
                        asset_id: asset_id.clone(),
                    });
                }
            }
            // Keyed on the frame's time so scoring finds the label for the frame a decision
            // observed, whatever query time the caller used.
            if let Some(truth) = frame.scorer_truth.take() {
                scorer_truth.insert(frame.clock.virtual_time_ms, truth);
            }
        }

        let start_t = manifest.frames[0].clock.virtual_time_ms;
        Ok(Self {
            namespace,
            manifest,
            virtual_time_ms: start_t,
            scorer_truth,
            emitted_receipts: BTreeSet::new(),
        })
    }

    pub fn namespace(&self) -> &ReplayNamespace {
        &self.namespace
    }

    pub fn manifest(&self) -> &RecordingManifest {
        &self.manifest
    }

    pub fn virtual_time_ms(&self) -> u64 {
        self.virtual_time_ms
    }

    pub fn seek(&mut self, time_ms: u64) {
        self.virtual_time_ms = time_ms;
    }

    pub fn reset(&mut self) {
        self.virtual_time_ms = self
            .manifest
            .frames
            .first()
            .map(|f| f.clock.virtual_time_ms)
            .unwrap_or(0);
        self.emitted_receipts.clear();
    }

    /// Returns the latest observation visible at or before `decision_time_ms` under the requested
    /// provider ablation mode. Strictly enforces causal isolation: frames after `decision_time_ms`
    /// and all scorer truth labels are never exposed.
    pub fn observe_up_to(
        &self,
        decision_time_ms: u64,
        mode: ReplayProviderMode,
    ) -> Result<NeutralRecordedObservation, RecordingEnvError> {
        let eligible = self
            .manifest
            .frames
            .iter()
            .rev()
            .find(|f| f.clock.virtual_time_ms <= decision_time_ms);
        let Some(frame) = eligible else {
            return Err(RecordingEnvError::NoObservationAtTime { decision_time_ms });
        };

        let mask = mode.mask();
        let mut merged = NeutralRecordedObservation {
            replay_namespace: self.namespace.clone(),
            binding: frame.binding.clone(),
            clock: frame.clock,
            modalities: ReplayModalityMask::default(),
            in_combat: None,
            entities: Vec::new(),
            party_vitals: Vec::new(),
            ordered_interrupts: Vec::new(),
            mitigation_expiries: Vec::new(),
            legal_action_candidates: Vec::new(),
            ui_tree_nodes: Vec::new(),
            events: Vec::new(),
            field_provenance: BTreeMap::new(),
            raw_unknown_fields: frame.raw_unknown_fields.clone(),
        };

        let mut sources_applied = 0usize;
        if mask.pixels {
            if let Some(ref pix) = frame.pixel_observation {
                merge_observation(&mut merged, pix);
                merged.modalities.pixels = true;
                sources_applied += 1;
            }
        }
        if mask.ui_tree {
            if let Some(ref tree) = frame.ui_tree_observation {
                merge_observation(&mut merged, tree);
                merged.modalities.ui_tree = true;
                sources_applied += 1;
            }
        }
        if mask.telemetry {
            if let Some(ref tel) = frame.telemetry_observation {
                merge_observation(&mut merged, tel);
                merged.modalities.telemetry = true;
                sources_applied += 1;
            }
        }

        if sources_applied == 0 {
            return Err(RecordingEnvError::NoObservationAtTime { decision_time_ms });
        }
        Ok(merged)
    }

    /// Applies deterministic perturbations (lag, drop, hidden intents, interrupt overlap) before
    /// returning an observation for ablation/stress testing.
    pub fn observe_perturbed(
        &self,
        decision_time_ms: u64,
        mode: ReplayProviderMode,
        schedule: &ReplayPerturbationSchedule,
        step_index: u64,
    ) -> Result<NeutralRecordedObservation, RecordingEnvError> {
        if let Some(drop_n) = schedule.drop_every_n {
            if drop_n > 0 && step_index.wrapping_add(schedule.seed) % drop_n == 0 {
                return Err(RecordingEnvError::NoObservationAtTime { decision_time_ms });
            }
        }
        let lagged_t = decision_time_ms.saturating_sub(schedule.observation_lag_ms);
        let mut obs = self.observe_up_to(lagged_t, mode)?;
        if schedule.hide_intents {
            obs.events.retain(|e| !e.starts_with("intent:"));
        }
        if schedule.inject_interrupt_overlap {
            obs.ordered_interrupts.push(OrderedInterruptSpec {
                order_index: obs.ordered_interrupts.len() as u32,
                actor_id: "perturbed-overlap-boss".to_string(),
                trigger_kind: "aoe-punish-overlap".to_string(),
                effect_summary: "synthetic overlapping interrupt".to_string(),
                lethal_if_triggered: true,
                provenance: FieldProvenance::observed("perturbation-injector", 0, 1.0),
            });
        }
        Ok(obs)
    }

    /// Records an exactly-once virtual dispatch receipt per observed frame and revision: a retry at
    /// a later query time that still observes the same frame is a duplicate. The action and its
    /// target must match one legal candidate exactly (an untargeted candidate needs no target).
    /// Never dispatches physical OS input.
    pub fn record_virtual_dispatch(
        &mut self,
        decision_time_ms: u64,
        mode: ReplayProviderMode,
        action_id: &str,
        target_actor_id: Option<String>,
    ) -> Result<VirtualDispatchReceipt, RecordingEnvError> {
        let obs = self.observe_up_to(decision_time_ms, mode)?;
        let key = (obs.clock.virtual_time_ms, obs.binding.revision);
        if self.emitted_receipts.contains(&key) {
            return Err(RecordingEnvError::DuplicateVirtualDispatch {
                decision_time_ms,
                revision: obs.binding.revision,
            });
        }
        let is_legal = obs
            .legal_action_candidates
            .iter()
            .any(|c| c.legal && c.action_id == action_id && c.target_actor_id == target_actor_id);
        if !is_legal {
            return Err(RecordingEnvError::IllegalAction {
                action_id: action_id.to_string(),
            });
        }
        self.emitted_receipts.insert(key);
        Ok(VirtualDispatchReceipt {
            replay_namespace: self.namespace.clone(),
            decision_time_ms,
            observed_frame_time_ms: obs.clock.virtual_time_ms,
            revision: obs.binding.revision,
            action_id: action_id.to_string(),
            target_actor_id,
            physical_input_dispatched: false,
        })
    }

    /// Returns `true` if a virtual dispatch receipt has already been recorded for the given
    /// `(observed_frame_time_ms, revision)` turn key.
    pub fn has_dispatched_frame(&self, observed_frame_time_ms: u64, revision: u64) -> bool {
        self.emitted_receipts
            .contains(&(observed_frame_time_ms, revision))
    }

    /// Scores a virtual receipt against isolated scorer truth. Fails closed if the receipt belongs
    /// to a different replay namespace. If the action matches the filmed cast, returns the
    /// observed consequence; otherwise labels the outcome as a simulation branch.
    pub fn score_virtual_dispatch(
        &self,
        receipt: &VirtualDispatchReceipt,
        alternate_branch: Option<OutcomeDistribution>,
    ) -> Result<ReplayDecisionScore, RecordingEnvError> {
        if receipt.replay_namespace != self.namespace {
            return Err(RecordingEnvError::StaleIdentity {
                expected_session: self.namespace.as_str().to_string(),
                actual_session: receipt.replay_namespace.as_str().to_string(),
            });
        }
        let truth = self.scorer_truth.get(&receipt.observed_frame_time_ms);
        match truth {
            Some(label) if label.filmed_action_id == receipt.action_id => Ok(ReplayDecisionScore {
                decision_time_ms: receipt.decision_time_ms,
                action_legal: true,
                matched_filmed_action: true,
                matched_filmed_target: label.filmed_target_actor_id == receipt.target_actor_id,
                consequence: ConsequenceSource::ObservedFilmedCast {
                    observed_outcome: label.observed_outcome.clone(),
                },
            }),
            _ => {
                let dist = match alternate_branch {
                    Some(d) => {
                        d.validate()?;
                        d
                    }
                    None => OutcomeDistribution {
                        horizon_turns: 1,
                        win_prob: 0.0,
                        loss_prob: 0.0,
                        ongoing_prob: 0.0,
                        unknown_prob: 1.0,
                        ruleset_id: "unmodeled-alternate-branch".to_string(),
                        opponent_assumptions: vec!["no-branch-simulator-supplied".to_string()],
                    },
                };
                Ok(ReplayDecisionScore {
                    decision_time_ms: receipt.decision_time_ms,
                    action_legal: true,
                    matched_filmed_action: false,
                    matched_filmed_target: false,
                    consequence: ConsequenceSource::LabeledSimulation {
                        ruleset_id: dist.ruleset_id.clone(),
                        opponent_assumptions: dist.opponent_assumptions.clone(),
                        distribution: dist,
                    },
                })
            }
        }
    }
}

/// Explicit turn decision deadline bound to a registered encounter window and observed frame.
/// Enforces `PROP-RECORDING-ENV-01` Requirement 4 multi-actor scheduling deadlines.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowTurnDeadline {
    pub window_id: String,
    pub encounter_id: String,
    pub observed_frame_time_ms: u64,
    pub revision: u64,
    pub deadline_ms: u64,
}

/// Immutable audit receipt emitted whenever [`MultiWindowEncounterArbiter`] switches active focus
/// between registered replay windows. Never performs physical OS window activation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowSwitchReceipt {
    pub switch_seq: u64,
    pub from_window_id: Option<String>,
    pub to_window_id: String,
    pub switch_time_ms: u64,
    pub observed_encounter_id: String,
    pub observed_revision: u64,
    pub physical_window_activated: bool,
}

/// Explicitly bound virtual dispatch request for [`MultiWindowEncounterArbiter`].
/// Caller must supply the intended `target_window_id`, `expected_encounter_id`, and
/// `expected_revision` so stale or cross-window dispatches fail closed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MultiWindowDispatchRequest {
    pub target_window_id: String,
    pub expected_encounter_id: String,
    pub expected_revision: u64,
    pub decision_time_ms: u64,
    pub mode: ReplayProviderMode,
    pub action_id: String,
    pub target_actor_id: Option<String>,
}

/// Verified cross-window virtual dispatch receipt tying a [`VirtualDispatchReceipt`] to the
/// active window, encounter ID, actor ID, and switch sequence.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MultiWindowDispatchReceipt {
    pub target_window_id: String,
    pub encounter_id: String,
    pub actor_id: String,
    pub switch_seq: u64,
    pub receipt: VirtualDispatchReceipt,
}

/// Next window selected by the earliest-deadline-first multi-window scheduler.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScheduledWindowSlot {
    pub window_id: String,
    pub encounter_id: String,
    pub revision: u64,
    pub deadline_ms: u64,
    pub slack_ms: u64,
    pub requires_window_switch: bool,
}

/// Read-only diagnostic summary of a [`MultiWindowEncounterArbiter`] session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MultiWindowArbiterSnapshot {
    pub registered_windows: Vec<String>,
    pub active_window_id: Option<String>,
    pub switch_count: u64,
    pub total_dispatches: usize,
    pub dispatches_per_window: BTreeMap<String, usize>,
}

/// Coordinates simultaneous recorded encounters across `N >= 1` distinct windows with strict
/// cross-window isolation, earliest-deadline-first scheduling, and exactly-once virtual receipts.
///
/// # Safety & Fail-Closed Invariants
/// 1. **Concurrent Observe, Exclusive Dispatch Focus:** Any registered window may be observed at
///    any time via [`Self::observe_window`] or [`Self::observe_all_windows`] without changing
///    active focus. Dispatching via [`Self::dispatch_to_window`] requires an explicit prior
///    [`Self::switch_active_window`] targeting the same window; otherwise returns
///    [`RecordingEnvError::WindowFocusMismatch`].
/// 2. **Unique Window & Session Bindings:** Duplicate `target_window_id` or `session_id`
///    registrations are rejected so replay namespaces and window slots never collide.
/// 3. **Exact Binding & Deadline Enforcement:** Every dispatch re-verifies `target_window_id`,
///    `encounter_id`, `revision`, and any active [`WindowTurnDeadline`] before delegating to the
///    window's [`RecordedEncounterProvider::record_virtual_dispatch`].
/// 4. **Zero Physical Actuation:** Neither [`Self::switch_active_window`] nor
///    [`Self::dispatch_to_window`] can trigger OS focus changes or input; receipts always record
///    `physical_window_activated = false` and `physical_input_dispatched = false`.
#[derive(Debug, Clone, Default)]
pub struct MultiWindowEncounterArbiter {
    windows: BTreeMap<String, RecordedEncounterProvider>,
    registered_sessions: BTreeSet<String>,
    active_window_id: Option<String>,
    switch_log: Vec<WindowSwitchReceipt>,
    deadlines: BTreeMap<String, WindowTurnDeadline>,
    dispatch_log: Vec<MultiWindowDispatchReceipt>,
    dispatches_per_window: BTreeMap<String, usize>,
    calibrators: BTreeMap<String, ReplayCalibrationAccumulator>,
}

impl MultiWindowEncounterArbiter {
    /// Creates an empty multi-window encounter arbiter.
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers a validated [`RecordedEncounterProvider`] under its manifest `target_window_id`.
    /// Fails closed on duplicate `target_window_id` or duplicate `session_id`.
    pub fn register_window(
        &mut self,
        provider: RecordedEncounterProvider,
    ) -> Result<(), RecordingEnvError> {
        let window_id = provider.manifest().target_window_id.clone();
        let session_id = provider.manifest().session_id.clone();
        if self.windows.contains_key(&window_id) {
            return Err(RecordingEnvError::DuplicateWindowRegistration { window_id });
        }
        if self.registered_sessions.contains(&session_id) {
            return Err(RecordingEnvError::DuplicateSessionRegistration { session_id });
        }
        self.registered_sessions.insert(session_id);
        self.dispatches_per_window.insert(window_id.clone(), 0);
        self.calibrators
            .insert(window_id.clone(), ReplayCalibrationAccumulator::default());
        self.windows.insert(window_id, provider);
        Ok(())
    }

    pub fn window_count(&self) -> usize {
        self.windows.len()
    }

    pub fn active_window_id(&self) -> Option<&str> {
        self.active_window_id.as_deref()
    }

    pub fn switch_log(&self) -> &[WindowSwitchReceipt] {
        &self.switch_log
    }

    pub fn dispatch_log(&self) -> &[MultiWindowDispatchReceipt] {
        &self.dispatch_log
    }

    /// Returns a read-only summary of registered windows, focus state, switches, and dispatches.
    pub fn snapshot(&self) -> MultiWindowArbiterSnapshot {
        MultiWindowArbiterSnapshot {
            registered_windows: self.windows.keys().cloned().collect(),
            active_window_id: self.active_window_id.clone(),
            switch_count: self.switch_log.len() as u64,
            total_dispatches: self.dispatch_log.len(),
            dispatches_per_window: self.dispatches_per_window.clone(),
        }
    }

    /// Observes a single registered window at `decision_time_ms` without altering active focus.
    /// Re-verifies that the observed binding matches `window_id` to prevent cross-window leakage.
    pub fn observe_window(
        &self,
        window_id: &str,
        decision_time_ms: u64,
        mode: ReplayProviderMode,
    ) -> Result<NeutralRecordedObservation, RecordingEnvError> {
        let Some(provider) = self.windows.get(window_id) else {
            return Err(RecordingEnvError::UnknownWindow {
                window_id: window_id.to_string(),
            });
        };
        let obs = provider.observe_up_to(decision_time_ms, mode)?;
        if obs.binding.target_window_id != window_id {
            return Err(RecordingEnvError::CrossWindowLeakage {
                expected_window: window_id.to_string(),
                actual_window: obs.binding.target_window_id,
            });
        }
        Ok(obs)
    }

    /// Observes all registered windows simultaneously at `decision_time_ms`.
    /// Fails closed with [`RecordingEnvError::EmptyArbiter`] when zero windows are registered.
    pub fn observe_all_windows(
        &self,
        decision_time_ms: u64,
        mode: ReplayProviderMode,
    ) -> Result<BTreeMap<String, NeutralRecordedObservation>, RecordingEnvError> {
        if self.windows.is_empty() {
            return Err(RecordingEnvError::EmptyArbiter);
        }
        let mut out = BTreeMap::new();
        for window_id in self.windows.keys() {
            let obs = self.observe_window(window_id, decision_time_ms, mode)?;
            out.insert(window_id.clone(), obs);
        }
        Ok(out)
    }

    /// Explicitly switches active virtual focus to `window_id` after freshly verifying an
    /// observation is readable at `switch_time_ms`. If verification fails, active focus is left
    /// unchanged.
    pub fn switch_active_window(
        &mut self,
        window_id: &str,
        switch_time_ms: u64,
        mode: ReplayProviderMode,
    ) -> Result<WindowSwitchReceipt, RecordingEnvError> {
        let obs = self.observe_window(window_id, switch_time_ms, mode)?;
        let from_window_id = self.active_window_id.clone();
        let switch_seq = (self.switch_log.len() as u64) + 1;
        let receipt = WindowSwitchReceipt {
            switch_seq,
            from_window_id,
            to_window_id: window_id.to_string(),
            switch_time_ms,
            observed_encounter_id: obs.binding.encounter_id,
            observed_revision: obs.binding.revision,
            physical_window_activated: false,
        };
        self.active_window_id = Some(window_id.to_string());
        self.switch_log.push(receipt.clone());
        Ok(receipt)
    }

    /// Binds a turn decision deadline to the frame currently observed on `window_id` at
    /// `decision_time_ms`. Fails closed if `deadline_ms < decision_time_ms`.
    pub fn set_turn_deadline(
        &mut self,
        window_id: &str,
        decision_time_ms: u64,
        mode: ReplayProviderMode,
        deadline_ms: u64,
    ) -> Result<WindowTurnDeadline, RecordingEnvError> {
        let obs = self.observe_window(window_id, decision_time_ms, mode)?;
        if deadline_ms < decision_time_ms {
            return Err(RecordingEnvError::DecisionDeadlineExpired {
                window_id: window_id.to_string(),
                decision_time_ms,
                deadline_ms,
            });
        }
        let deadline = WindowTurnDeadline {
            window_id: window_id.to_string(),
            encounter_id: obs.binding.encounter_id,
            observed_frame_time_ms: obs.clock.virtual_time_ms,
            revision: obs.binding.revision,
            deadline_ms,
        };
        self.deadlines
            .insert(window_id.to_string(), deadline.clone());
        Ok(deadline)
    }

    /// Earliest-deadline-first scheduler across registered windows.
    ///
    /// - Fails closed with [`RecordingEnvError::EmptyArbiter`] when zero windows are registered.
    /// - Fails closed with [`RecordingEnvError::DecisionDeadlineExpired`] if any undispatched
    ///   turn deadline has already expired (`now_ms > deadline_ms`).
    /// - Breaks equal-deadline ties in favor of the already-active window (avoiding focus churn),
    ///   then lexicographically by `window_id`.
    /// - Returns `Ok(None)` when no undispatched deadlines remain.
    pub fn next_urgent_window(
        &self,
        now_ms: u64,
        mode: ReplayProviderMode,
    ) -> Result<Option<ScheduledWindowSlot>, RecordingEnvError> {
        if self.windows.is_empty() {
            return Err(RecordingEnvError::EmptyArbiter);
        }
        let mut best: Option<ScheduledWindowSlot> = None;
        for (window_id, deadline) in &self.deadlines {
            let Some(provider) = self.windows.get(window_id) else {
                continue;
            };
            if provider.has_dispatched_frame(deadline.observed_frame_time_ms, deadline.revision) {
                continue;
            }
            if now_ms > deadline.deadline_ms {
                return Err(RecordingEnvError::DecisionDeadlineExpired {
                    window_id: window_id.clone(),
                    decision_time_ms: now_ms,
                    deadline_ms: deadline.deadline_ms,
                });
            }
            let obs = self.observe_window(window_id, now_ms, mode)?;
            if obs.binding.encounter_id != deadline.encounter_id
                || obs.binding.revision != deadline.revision
            {
                continue;
            }
            let requires_window_switch = self.active_window_id.as_deref() != Some(window_id);
            let candidate = ScheduledWindowSlot {
                window_id: window_id.clone(),
                encounter_id: deadline.encounter_id.clone(),
                revision: deadline.revision,
                deadline_ms: deadline.deadline_ms,
                slack_ms: deadline.deadline_ms - now_ms,
                requires_window_switch,
            };
            let take = match &best {
                None => true,
                Some(curr) => {
                    (
                        candidate.deadline_ms,
                        candidate.requires_window_switch,
                        &candidate.window_id,
                    ) < (
                        curr.deadline_ms,
                        curr.requires_window_switch,
                        &curr.window_id,
                    )
                }
            };
            if take {
                best = Some(candidate);
            }
        }
        Ok(best)
    }

    /// Executes an exactly-once virtual dispatch on the intended window after enforcing:
    /// 1. Window registration,
    /// 2. Active virtual focus match (`WindowFocusMismatch`),
    /// 3. Fresh observation binding match on `(window_id, encounter_id, revision)`,
    /// 4. Active turn deadline enforcement (`DecisionDeadlineExpired`), and
    /// 5. Provider-level action/target legality and exactly-once turn receipts.
    pub fn dispatch_to_window(
        &mut self,
        req: &MultiWindowDispatchRequest,
    ) -> Result<MultiWindowDispatchReceipt, RecordingEnvError> {
        if !self.windows.contains_key(&req.target_window_id) {
            return Err(RecordingEnvError::UnknownWindow {
                window_id: req.target_window_id.clone(),
            });
        }
        let active = self.active_window_id.as_deref();
        if active != Some(req.target_window_id.as_str()) {
            return Err(RecordingEnvError::WindowFocusMismatch {
                active_window: active.unwrap_or("<none>").to_string(),
                requested_window: req.target_window_id.clone(),
            });
        }

        let obs = self.observe_window(&req.target_window_id, req.decision_time_ms, req.mode)?;
        if obs.binding.encounter_id != req.expected_encounter_id
            || obs.binding.revision != req.expected_revision
        {
            return Err(RecordingEnvError::StaleBindingMismatch {
                window_id: req.target_window_id.clone(),
                expected_encounter_id: req.expected_encounter_id.clone(),
                actual_encounter_id: obs.binding.encounter_id,
                expected_revision: req.expected_revision,
                actual_revision: obs.binding.revision,
            });
        }

        if let Some(deadline) = self.deadlines.get(&req.target_window_id) {
            if deadline.encounter_id == obs.binding.encounter_id
                && deadline.revision == obs.binding.revision
                && req.decision_time_ms > deadline.deadline_ms
            {
                return Err(RecordingEnvError::DecisionDeadlineExpired {
                    window_id: req.target_window_id.clone(),
                    decision_time_ms: req.decision_time_ms,
                    deadline_ms: deadline.deadline_ms,
                });
            }
        }

        let Some(provider) = self.windows.get_mut(&req.target_window_id) else {
            return Err(RecordingEnvError::UnknownWindow {
                window_id: req.target_window_id.clone(),
            });
        };
        let receipt = provider.record_virtual_dispatch(
            req.decision_time_ms,
            req.mode,
            &req.action_id,
            req.target_actor_id.clone(),
        )?;

        let counter = self
            .dispatches_per_window
            .entry(req.target_window_id.clone())
            .or_insert(0);
        *counter += 1;

        let multi_receipt = MultiWindowDispatchReceipt {
            target_window_id: req.target_window_id.clone(),
            encounter_id: obs.binding.encounter_id,
            actor_id: obs.binding.actor_id,
            switch_seq: self.switch_log.len() as u64,
            receipt,
        };
        self.dispatch_log.push(multi_receipt.clone());
        Ok(multi_receipt)
    }

    /// Scores a [`MultiWindowDispatchReceipt`] strictly against its owning window's isolated
    /// scorer truth. Cross-window receipt forgery fails closed via namespace verification.
    pub fn score_dispatch(
        &self,
        receipt: &MultiWindowDispatchReceipt,
        alternate_branch: Option<OutcomeDistribution>,
    ) -> Result<ReplayDecisionScore, RecordingEnvError> {
        let Some(provider) = self.windows.get(&receipt.target_window_id) else {
            return Err(RecordingEnvError::UnknownWindow {
                window_id: receipt.target_window_id.clone(),
            });
        };
        provider.score_virtual_dispatch(&receipt.receipt, alternate_branch)
    }

    /// Records a calibration sample into a specific window's isolated accumulator.
    #[allow(clippy::too_many_arguments)]
    pub fn record_window_calibration(
        &mut self,
        window_id: &str,
        encounter_id: &str,
        decision_time_ms: u64,
        chosen_action_id: &str,
        action_legal: bool,
        target_matched: bool,
        abstained: bool,
        reaction_latency_ms: f64,
        predicted: &OutcomeDistribution,
        actual_outcome: &str,
    ) -> Result<(), RecordingEnvError> {
        let Some(acc) = self.calibrators.get_mut(window_id) else {
            return Err(RecordingEnvError::UnknownWindow {
                window_id: window_id.to_string(),
            });
        };
        acc.record_sample(
            encounter_id,
            decision_time_ms,
            chosen_action_id,
            action_legal,
            target_matched,
            abstained,
            reaction_latency_ms,
            predicted,
            actual_outcome,
        )
    }

    /// Finalizes calibration summaries for every registered window. Fails closed if the arbiter is
    /// empty or if any window has zero calibration samples.
    pub fn finalize_all_calibrations(
        &self,
    ) -> Result<BTreeMap<String, ReplayCalibrationSummary>, RecordingEnvError> {
        if self.windows.is_empty() {
            return Err(RecordingEnvError::EmptyArbiter);
        }
        let mut out = BTreeMap::new();
        for (window_id, acc) in &self.calibrators {
            out.insert(window_id.clone(), acc.finalize()?);
        }
        Ok(out)
    }

    /// Resets all registered providers, focus state, switch audit log, deadlines, dispatches, and
    /// per-window calibrators for deterministic replay reruns.
    pub fn reset_all(&mut self) {
        for provider in self.windows.values_mut() {
            provider.reset();
        }
        self.active_window_id = None;
        self.switch_log.clear();
        self.deadlines.clear();
        self.dispatch_log.clear();
        for count in self.dispatches_per_window.values_mut() {
            *count = 0;
        }
        for acc in self.calibrators.values_mut() {
            *acc = ReplayCalibrationAccumulator::default();
        }
    }
}

fn merge_observation(dst: &mut NeutralRecordedObservation, src: &NeutralRecordedObservation) {
    if dst.in_combat.is_none() {
        dst.in_combat = src.in_combat;
    } else if let (Some(a), Some(b)) = (dst.in_combat, src.in_combat) {
        if a != b {
            dst.field_provenance.insert(
                "in_combat".to_string(),
                FieldProvenance {
                    source: "fusion-conflict".to_string(),
                    age_ms: 0,
                    confidence: 0.0,
                    missing: false,
                    conflict: Some(format!("in_combat disagreement: {a} vs {b}")),
                },
            );
        }
    }
    dst.entities.extend(src.entities.iter().cloned());
    dst.party_vitals.extend(src.party_vitals.iter().cloned());
    dst.ordered_interrupts
        .extend(src.ordered_interrupts.iter().cloned());
    dst.mitigation_expiries
        .extend(src.mitigation_expiries.iter().cloned());
    dst.legal_action_candidates
        .extend(src.legal_action_candidates.iter().cloned());
    dst.ui_tree_nodes.extend(src.ui_tree_nodes.iter().cloned());
    dst.events.extend(src.events.iter().cloned());
    for (k, v) in &src.field_provenance {
        dst.field_provenance
            .entry(k.clone())
            .or_insert_with(|| v.clone());
    }
    for (k, v) in &src.raw_unknown_fields {
        dst.raw_unknown_fields
            .entry(k.clone())
            .or_insert_with(|| v.clone());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex_digest(ch: char) -> String {
        core::iter::repeat(ch).take(64).collect()
    }

    fn sample_binding(session: &str, window: &str, rev: u64) -> ObservationBinding {
        ObservationBinding {
            target_session_id: session.to_string(),
            target_window_id: window.to_string(),
            encounter_id: "duel-night-orb-01".to_string(),
            actor_id: "wizard-self".to_string(),
            round: Some(2),
            revision: rev,
            card_instance_id: Some("card-inst-101".to_string()),
        }
    }

    fn sample_obs(
        ns: &ReplayNamespace,
        binding: ObservationBinding,
        t: u64,
        source: &str,
        in_combat: bool,
    ) -> NeutralRecordedObservation {
        NeutralRecordedObservation {
            replay_namespace: ns.clone(),
            binding,
            clock: ClockAlignment {
                source_clock_ms: t,
                virtual_time_ms: t,
                uncertainty_ms: 8,
                gap_ms: 0,
            },
            modalities: ReplayModalityMask::default(),
            in_combat: Some(in_combat),
            entities: vec![NeutralEntityState {
                entity_id: "boss-sentinel".to_string(),
                role: "enemy".to_string(),
                label: "Sentinel".to_string(),
                health_ratio: Some(0.62),
                provenance: FieldProvenance::observed(source, 5, 0.95),
            }],
            party_vitals: vec![PartyVitalEntry {
                actor_id: "ally-escort".to_string(),
                is_self: false,
                hp: 180,
                max_hp: 1000,
                incoming_pressure: 0.75,
                provenance: FieldProvenance::observed(source, 5, 0.98),
            }],
            ordered_interrupts: vec![OrderedInterruptSpec {
                order_index: 0,
                actor_id: "boss-sentinel".to_string(),
                trigger_kind: "pre-hit-sweep".to_string(),
                effect_summary: "lethal counter on AoE sweep".to_string(),
                lethal_if_triggered: true,
                provenance: FieldProvenance::observed(source, 5, 0.99),
            }],
            mitigation_expiries: vec![MitigationExpiry {
                subject_id: "wizard-self".to_string(),
                label: "pilot-ward".to_string(),
                remaining_turns: 1,
                absorption_pct: 0.50,
                provenance: FieldProvenance::observed(source, 5, 0.95),
            }],
            legal_action_candidates: vec![
                LegalActionCandidate {
                    action_id: "strike:boss-sentinel".to_string(),
                    label: "Strike".to_string(),
                    card_instance_id: Some("card-inst-101".to_string()),
                    target_actor_id: Some("boss-sentinel".to_string()),
                    legal: true,
                    provenance: FieldProvenance::observed(source, 5, 1.0),
                },
                LegalActionCandidate {
                    action_id: "mend:ally-escort".to_string(),
                    label: "Mend".to_string(),
                    card_instance_id: Some("card-inst-102".to_string()),
                    target_actor_id: Some("ally-escort".to_string()),
                    legal: true,
                    provenance: FieldProvenance::observed(source, 5, 1.0),
                },
            ],
            ui_tree_nodes: vec![
                UiTreeNodeRef {
                    node_id: "root-hud".to_string(),
                    parent_id: None,
                    name: "DuelHUD".to_string(),
                    kind: "Panel".to_string(),
                    visible: true,
                    enabled: true,
                },
                UiTreeNodeRef {
                    node_id: "card-slot-0".to_string(),
                    parent_id: Some("root-hud".to_string()),
                    name: "SpellSlot0".to_string(),
                    kind: "Button".to_string(),
                    visible: true,
                    enabled: true,
                },
            ],
            events: vec!["intent:boss-telegraph-sweep-interrupt".to_string()],
            field_provenance: BTreeMap::new(),
            raw_unknown_fields: BTreeMap::new(),
        }
    }

    fn sample_manifest() -> (RecordingManifest, BTreeMap<String, String>) {
        let ns = ReplayNamespace::new("sess-01").expect("ns");
        let d_pix = hex_digest('a');
        let d_tree = hex_digest('b');
        let mut hashes = BTreeMap::new();
        hashes.insert("png-1000".to_string(), d_pix.clone());
        hashes.insert("tree-1000".to_string(), d_tree.clone());

        let b1 = sample_binding("sess-01", "hwnd-99", 1);
        let b2 = sample_binding("sess-01", "hwnd-99", 2);

        let manifest = RecordingManifest {
            schema_version: 1,
            session_id: "sess-01".to_string(),
            target_window_id: "hwnd-99".to_string(),
            game_id: "wizard101".to_string(),
            viewport: ViewportMetadata {
                width: 1280,
                height: 720,
                dpi: 96,
                build_id: "w101-test-build".to_string(),
                schema_version: 1,
            },
            assets: vec![
                RecordedAssetRef {
                    asset_id: "png-1000".to_string(),
                    relative_path: "frames/1000.png".to_string(),
                    sha256: d_pix,
                    kind: RecordedAssetKind::VideoChunk,
                    byte_len: 1024,
                },
                RecordedAssetRef {
                    asset_id: "tree-1000".to_string(),
                    relative_path: "trees/1000.json".to_string(),
                    sha256: d_tree,
                    kind: RecordedAssetKind::UiTreeSnapshot,
                    byte_len: 512,
                },
            ],
            frames: vec![
                RecordedFrameRecord {
                    frame_id: "f-1000".to_string(),
                    clock: ClockAlignment {
                        source_clock_ms: 1000,
                        virtual_time_ms: 1000,
                        uncertainty_ms: 5,
                        gap_ms: 0,
                    },
                    binding: b1.clone(),
                    asset_ids: vec!["png-1000".to_string(), "tree-1000".to_string()],
                    pixel_observation: Some(sample_obs(&ns, b1.clone(), 1000, "pixels", true)),
                    ui_tree_observation: Some(sample_obs(&ns, b1.clone(), 1000, "ui-tree", true)),
                    telemetry_observation: Some(sample_obs(&ns, b1, 1000, "telemetry", true)),
                    raw_unknown_fields: BTreeMap::new(),
                    scorer_truth: Some(ScorerTruthLabel {
                        decision_time_ms: 1000,
                        filmed_action_id: "strike:boss-sentinel".to_string(),
                        filmed_target_actor_id: Some("boss-sentinel".to_string()),
                        observed_outcome: "win".to_string(),
                        horizon_turns: 3,
                    }),
                },
                RecordedFrameRecord {
                    frame_id: "f-2000".to_string(),
                    clock: ClockAlignment {
                        source_clock_ms: 2000,
                        virtual_time_ms: 2000,
                        uncertainty_ms: 5,
                        gap_ms: 1000,
                    },
                    binding: b2.clone(),
                    asset_ids: vec!["png-1000".to_string()],
                    pixel_observation: Some(sample_obs(&ns, b2, 2000, "pixels", false)),
                    ui_tree_observation: None,
                    telemetry_observation: None,
                    raw_unknown_fields: BTreeMap::new(),
                    scorer_truth: None,
                },
            ],
        };
        (manifest, hashes)
    }

    #[test]
    fn admission_deterministic_import_seek_reset_and_no_future_leakage() {
        let (manifest, hashes) = sample_manifest();
        let mut provider = RecordedEncounterProvider::import(manifest, &hashes).expect("import");
        assert!(!provider.namespace().allows_physical_dispatch());
        assert_eq!(provider.virtual_time_ms(), 1000);

        // Causal barrier: observing at t=1000 must NOT see f-2000.
        let obs = provider
            .observe_up_to(1000, ReplayProviderMode::FusedAll)
            .expect("obs at 1000");
        assert_eq!(obs.clock.virtual_time_ms, 1000);
        assert_eq!(obs.in_combat, Some(true));
        assert!(obs.modalities.pixels && obs.modalities.ui_tree && obs.modalities.telemetry);
        assert_eq!(
            reconstruct_captured_ancestry(&obs.ui_tree_nodes, "card-slot-0"),
            vec!["card-slot-0", "root-hud"]
        );

        // Single-provider ablations isolate each modality cleanly.
        let pix_only = provider
            .observe_up_to(1000, ReplayProviderMode::PixelsOnly)
            .expect("pixels only");
        assert!(
            pix_only.modalities.pixels
                && !pix_only.modalities.ui_tree
                && !pix_only.modalities.telemetry
        );
        assert!(provider
            .observe_up_to(2000, ReplayProviderMode::TelemetryOnly)
            .is_err());

        provider.seek(2000);
        assert_eq!(provider.virtual_time_ms(), 2000);
        provider.reset();
        assert_eq!(provider.virtual_time_ms(), 1000);
    }

    #[test]
    fn publishing_a_recording_drops_live_context() {
        use crate::data_service::{AdapterInternalSnapshot, CategorizedDataStore};
        let mut live = AdapterInternalSnapshot::absent_provider(
            "live-1",
            "wizard101",
            "ocr",
            Some(7),
            Some(1),
            1_000,
        );
        live.identity.provider_present = true;
        live.zone = Some("LiveOnlyZone".to_string());
        live.active_ui_prompt = Some("live prompt".to_string());
        live.booleans.dialogue_open = Some(true);
        let mut store = CategorizedDataStore::new();
        store.ingest_adapter_snapshot(&live).expect("live");

        let (manifest, hashes) = sample_manifest();
        let provider = RecordedEncounterProvider::import(manifest, &hashes).expect("import");
        let obs = provider
            .observe_up_to(1000, ReplayProviderMode::FusedAll)
            .expect("obs");
        store.publish_recorded_observation(&obs).expect("publish");

        let ctx = store.context();
        assert!(ctx.replay_namespace.is_some());
        assert_eq!(ctx.observation_identity, None);
        assert_ne!(ctx.zone, "LiveOnlyZone");
        assert_eq!(ctx.active_ui_prompt, None);
        assert_eq!(ctx.observed_booleans.dialogue_open, None);
    }

    #[test]
    fn admission_negative_corrupt_hash_stale_identity_and_cross_window_leakage() {
        let (manifest, mut hashes) = sample_manifest();
        hashes.insert("png-1000".to_string(), hex_digest('f'));
        assert!(matches!(
            RecordedEncounterProvider::import(manifest, &hashes),
            Err(RecordingEnvError::CorruptAssetHash { .. })
        ));

        let (mut manifest2, hashes2) = sample_manifest();
        manifest2.frames[0].binding.target_session_id = "stale-session".to_string();
        assert!(matches!(
            RecordedEncounterProvider::import(manifest2, &hashes2),
            Err(RecordingEnvError::StaleIdentity { .. })
        ));

        let (mut manifest3, hashes3) = sample_manifest();
        manifest3.frames[1].binding.target_window_id = "other-window".to_string();
        assert!(matches!(
            RecordedEncounterProvider::import(manifest3, &hashes3),
            Err(RecordingEnvError::CrossWindowLeakage { .. })
        ));
    }

    #[test]
    fn admission_exactly_once_virtual_receipt_and_branched_simulation_scoring() {
        let (manifest, hashes) = sample_manifest();
        let mut provider = RecordedEncounterProvider::import(manifest, &hashes).expect("import");

        // Illegal action rejected.
        assert!(matches!(
            provider.record_virtual_dispatch(1000, ReplayProviderMode::FusedAll, "sweep:all", None),
            Err(RecordingEnvError::IllegalAction { .. })
        ));

        // Legal filmed action produces exactly-once virtual receipt with zero physical input.
        let receipt = provider
            .record_virtual_dispatch(
                1000,
                ReplayProviderMode::FusedAll,
                "strike:boss-sentinel",
                Some("boss-sentinel".to_string()),
            )
            .expect("first receipt");
        assert!(!receipt.physical_input_dispatched);
        assert!(matches!(
            provider.record_virtual_dispatch(
                1000,
                ReplayProviderMode::FusedAll,
                "strike:boss-sentinel",
                Some("boss-sentinel".to_string()),
            ),
            Err(RecordingEnvError::DuplicateVirtualDispatch { .. })
        ));

        let filmed_score = provider
            .score_virtual_dispatch(&receipt, None)
            .expect("filmed score");
        assert!(filmed_score.matched_filmed_action);
        assert!(matches!(
            filmed_score.consequence,
            ConsequenceSource::ObservedFilmedCast { .. }
        ));

        // Reset and pick an alternate action -> labeled simulation branch with unknown bucket.
        provider.reset();
        let alt_receipt = provider
            .record_virtual_dispatch(
                1000,
                ReplayProviderMode::FusedAll,
                "mend:ally-escort",
                Some("ally-escort".to_string()),
            )
            .expect("alt receipt");
        let alt_score = provider
            .score_virtual_dispatch(&alt_receipt, None)
            .expect("alt score");
        assert!(!alt_score.matched_filmed_action);
        assert!(matches!(
            alt_score.consequence,
            ConsequenceSource::LabeledSimulation { .. }
        ));
    }

    #[test]
    fn asset_paths_must_stay_inside_the_recording_directory() {
        for ok in [
            "frames/1000.png",
            r"trees\1000.json",
            "a..b.json",
            "a/.hidden",
        ] {
            assert!(is_safe_relative_asset_path(ok), "{ok}");
        }
        for bad in [
            "",
            "/etc/passwd",
            r"\Windows\win.ini",
            r"C:\x.json",
            "c:x.json",
            "../up.json",
            r"frames\..\..\up.json",
            "a.json:stream",
        ] {
            assert!(!is_safe_relative_asset_path(bad), "{bad}");
        }
    }

    /// Codex reproducers on 1f053501: a retry 1 ms later on the same frame produced a second
    /// receipt, and a boss-targeted strike was accepted with the ally as its target.
    #[test]
    fn receipts_are_once_per_observed_frame_and_targets_must_match_a_candidate() {
        let (manifest, hashes) = sample_manifest();
        let mut provider = RecordedEncounterProvider::import(manifest, &hashes).expect("import");
        let strike = |t: u64, target: &str, p: &mut RecordedEncounterProvider| {
            p.record_virtual_dispatch(
                t,
                ReplayProviderMode::FusedAll,
                "strike:boss-sentinel",
                Some(target.to_string()),
            )
        };

        assert!(matches!(
            strike(1000, "ally-escort", &mut provider),
            Err(RecordingEnvError::IllegalAction { .. })
        ));
        assert!(matches!(
            provider.record_virtual_dispatch(
                1000,
                ReplayProviderMode::FusedAll,
                "strike:boss-sentinel",
                None
            ),
            Err(RecordingEnvError::IllegalAction { .. })
        ));

        // Query 1 ms after the frame: same frame, so the filmed truth still scores it.
        let receipt = strike(1001, "boss-sentinel", &mut provider).expect("first receipt");
        assert_eq!(receipt.observed_frame_time_ms, 1000);
        let score = provider
            .score_virtual_dispatch(&receipt, None)
            .expect("score");
        assert!(score.matched_filmed_action && score.matched_filmed_target);

        assert!(matches!(
            strike(1002, "boss-sentinel", &mut provider),
            Err(RecordingEnvError::DuplicateVirtualDispatch { .. })
        ));
    }

    #[test]
    fn admission_calibration_fails_closed_when_empty_and_preserves_counterexamples() {
        let mut acc = ReplayCalibrationAccumulator::default();
        assert!(matches!(
            acc.finalize(),
            Err(RecordingEnvError::EmptyCalibrationSample)
        ));

        let dist = OutcomeDistribution {
            horizon_turns: 3,
            win_prob: 0.583,
            loss_prob: 0.054,
            ongoing_prob: 0.363,
            unknown_prob: 0.0,
            ruleset_id: "beacon-escort-v1".to_string(),
            opponent_assumptions: vec!["telegraphed-interrupt".to_string()],
        };
        acc.record_sample(
            "enc-1",
            1000,
            "strike:boss-sentinel",
            true,
            true,
            false,
            42.0,
            &dist,
            "win",
        )
        .expect("sample 1");
        acc.record_sample(
            "enc-2",
            2000,
            "strike:wrong-target",
            true,
            false,
            false,
            55.0,
            &dist,
            "loss",
        )
        .expect("sample 2");

        let summary = acc.finalize().expect("summary");
        assert_eq!(summary.sample_count, 2);
        assert_eq!(summary.counterexamples.len(), 1);
        assert_eq!(summary.counterexamples[0].reason, "target-mismatch");
    }

    fn sample_window_provider(
        session_id: &str,
        window_id: &str,
        encounter_id: &str,
        filmed_action: &str,
        filmed_target: &str,
    ) -> RecordedEncounterProvider {
        let (mut manifest, hashes) = sample_manifest();
        manifest.session_id = session_id.to_string();
        manifest.target_window_id = window_id.to_string();
        let ns = ReplayNamespace::new(session_id).expect("ns");
        for frame in &mut manifest.frames {
            frame.binding.target_session_id = session_id.to_string();
            frame.binding.target_window_id = window_id.to_string();
            frame.binding.encounter_id = encounter_id.to_string();
            for obs in [
                frame.pixel_observation.as_mut(),
                frame.ui_tree_observation.as_mut(),
                frame.telemetry_observation.as_mut(),
            ]
            .into_iter()
            .flatten()
            {
                obs.replay_namespace = ns.clone();
                obs.binding = frame.binding.clone();
            }
            if let Some(truth) = frame.scorer_truth.as_mut() {
                truth.filmed_action_id = filmed_action.to_string();
                truth.filmed_target_actor_id = Some(filmed_target.to_string());
            }
        }
        RecordedEncounterProvider::import(manifest, &hashes).expect("window provider import")
    }

    #[test]
    fn admission_multi_window_two_fight_observe_switch_and_exactly_once_dispatch() {
        let mut arbiter = MultiWindowEncounterArbiter::new();
        arbiter
            .register_window(sample_window_provider(
                "sess-alpha",
                "win-alpha",
                "enc-alpha",
                "strike:boss-sentinel",
                "boss-sentinel",
            ))
            .expect("register alpha");
        arbiter
            .register_window(sample_window_provider(
                "sess-beta",
                "win-beta",
                "enc-beta",
                "mend:ally-escort",
                "ally-escort",
            ))
            .expect("register beta");
        assert_eq!(arbiter.window_count(), 2);
        assert_eq!(arbiter.active_window_id(), None);

        // Both fights are concurrently observable before any window holds dispatch focus.
        let both = arbiter
            .observe_all_windows(1000, ReplayProviderMode::FusedAll)
            .expect("observe all");
        assert_eq!(both.len(), 2);
        assert_eq!(both["win-alpha"].binding.encounter_id, "enc-alpha");
        assert_eq!(both["win-beta"].binding.encounter_id, "enc-beta");

        // Dispatch without switching focus fails closed.
        let req_beta = MultiWindowDispatchRequest {
            target_window_id: "win-beta".to_string(),
            expected_encounter_id: "enc-beta".to_string(),
            expected_revision: 1,
            decision_time_ms: 1050,
            mode: ReplayProviderMode::FusedAll,
            action_id: "mend:ally-escort".to_string(),
            target_actor_id: Some("ally-escort".to_string()),
        };
        assert!(matches!(
            arbiter.dispatch_to_window(&req_beta),
            Err(RecordingEnvError::WindowFocusMismatch { .. })
        ));

        // Earliest-deadline-first scheduler picks win-beta (deadline 1400) before win-alpha (1800).
        arbiter
            .set_turn_deadline("win-alpha", 1000, ReplayProviderMode::FusedAll, 1800)
            .expect("alpha deadline");
        arbiter
            .set_turn_deadline("win-beta", 1000, ReplayProviderMode::FusedAll, 1400)
            .expect("beta deadline");
        let next = arbiter
            .next_urgent_window(1000, ReplayProviderMode::FusedAll)
            .expect("schedule 1")
            .expect("slot 1");
        assert_eq!(next.window_id, "win-beta");
        assert_eq!(next.slack_ms, 400);
        assert!(next.requires_window_switch);

        // Explicit virtual switch to win-beta, then exactly-once virtual dispatch.
        let sw1 = arbiter
            .switch_active_window("win-beta", 1040, ReplayProviderMode::FusedAll)
            .expect("switch beta");
        assert!(!sw1.physical_window_activated);
        assert_eq!(sw1.switch_seq, 1);
        assert_eq!(sw1.from_window_id, None);
        assert_eq!(sw1.to_window_id, "win-beta");

        let rcpt_beta = arbiter
            .dispatch_to_window(&req_beta)
            .expect("dispatch beta");
        assert!(!rcpt_beta.receipt.physical_input_dispatched);
        assert_eq!(rcpt_beta.target_window_id, "win-beta");
        assert_eq!(rcpt_beta.encounter_id, "enc-beta");

        // Attempting to dispatch to win-alpha while win-beta is focused fails closed.
        let req_alpha = MultiWindowDispatchRequest {
            target_window_id: "win-alpha".to_string(),
            expected_encounter_id: "enc-alpha".to_string(),
            expected_revision: 1,
            decision_time_ms: 1120,
            mode: ReplayProviderMode::FusedAll,
            action_id: "strike:boss-sentinel".to_string(),
            target_actor_id: Some("boss-sentinel".to_string()),
        };
        assert!(matches!(
            arbiter.dispatch_to_window(&req_alpha),
            Err(RecordingEnvError::WindowFocusMismatch { .. })
        ));

        // Scheduler now promotes win-alpha; switch and land exactly one action on win-alpha.
        let next2 = arbiter
            .next_urgent_window(1100, ReplayProviderMode::FusedAll)
            .expect("schedule 2")
            .expect("slot 2");
        assert_eq!(next2.window_id, "win-alpha");
        let sw2 = arbiter
            .switch_active_window("win-alpha", 1110, ReplayProviderMode::FusedAll)
            .expect("switch alpha");
        assert_eq!(sw2.from_window_id.as_deref(), Some("win-beta"));
        assert_eq!(sw2.switch_seq, 2);

        let rcpt_alpha = arbiter
            .dispatch_to_window(&req_alpha)
            .expect("dispatch alpha");
        assert_eq!(rcpt_alpha.target_window_id, "win-alpha");
        assert_eq!(
            arbiter
                .next_urgent_window(1200, ReplayProviderMode::FusedAll)
                .expect("all dispatched"),
            None
        );

        // Switching A -> B -> A must NOT allow a second dispatch on the same turn revision.
        arbiter
            .switch_active_window("win-beta", 1210, ReplayProviderMode::FusedAll)
            .expect("switch back to beta");
        arbiter
            .switch_active_window("win-alpha", 1220, ReplayProviderMode::FusedAll)
            .expect("switch back to alpha");
        let mut retry_alpha = req_alpha.clone();
        retry_alpha.decision_time_ms = 1230;
        assert!(matches!(
            arbiter.dispatch_to_window(&retry_alpha),
            Err(RecordingEnvError::DuplicateVirtualDispatch { .. })
        ));

        let snap = arbiter.snapshot();
        assert_eq!(snap.total_dispatches, 2);
        assert_eq!(snap.dispatches_per_window["win-alpha"], 1);
        assert_eq!(snap.dispatches_per_window["win-beta"], 1);

        // Scoring matches isolated per-window truth and rejects forged cross-window receipts.
        let score_alpha = arbiter
            .score_dispatch(&rcpt_alpha, None)
            .expect("score alpha");
        assert!(score_alpha.matched_filmed_action && score_alpha.matched_filmed_target);
        let score_beta = arbiter
            .score_dispatch(&rcpt_beta, None)
            .expect("score beta");
        assert!(score_beta.matched_filmed_action && score_beta.matched_filmed_target);

        let mut forged = rcpt_alpha.clone();
        forged.target_window_id = "win-beta".to_string();
        assert!(matches!(
            arbiter.score_dispatch(&forged, None),
            Err(RecordingEnvError::StaleIdentity { .. })
        ));
    }

    #[test]
    fn admission_multi_window_negative_empty_duplicate_stale_binding_and_expired_deadline() {
        let mut arbiter = MultiWindowEncounterArbiter::new();
        assert!(matches!(
            arbiter.observe_all_windows(1000, ReplayProviderMode::FusedAll),
            Err(RecordingEnvError::EmptyArbiter)
        ));
        assert!(matches!(
            arbiter.next_urgent_window(1000, ReplayProviderMode::FusedAll),
            Err(RecordingEnvError::EmptyArbiter)
        ));
        assert!(matches!(
            arbiter.finalize_all_calibrations(),
            Err(RecordingEnvError::EmptyArbiter)
        ));

        arbiter
            .register_window(sample_window_provider(
                "sess-a",
                "win-a",
                "enc-a",
                "strike:boss-sentinel",
                "boss-sentinel",
            ))
            .expect("register win-a");
        // Duplicate window ID and duplicate session ID both fail closed.
        assert!(matches!(
            arbiter.register_window(sample_window_provider(
                "sess-other",
                "win-a",
                "enc-other",
                "strike:boss-sentinel",
                "boss-sentinel",
            )),
            Err(RecordingEnvError::DuplicateWindowRegistration { .. })
        ));
        assert!(matches!(
            arbiter.register_window(sample_window_provider(
                "sess-a",
                "win-b",
                "enc-b",
                "strike:boss-sentinel",
                "boss-sentinel",
            )),
            Err(RecordingEnvError::DuplicateSessionRegistration { .. })
        ));

        // Failed switch before first frame leaves active focus untouched.
        assert!(matches!(
            arbiter.switch_active_window("win-a", 500, ReplayProviderMode::FusedAll),
            Err(RecordingEnvError::NoObservationAtTime { .. })
        ));
        assert_eq!(arbiter.active_window_id(), None);
        assert!(arbiter.switch_log().is_empty());

        arbiter
            .switch_active_window("win-a", 1000, ReplayProviderMode::FusedAll)
            .expect("switch win-a");
        arbiter
            .set_turn_deadline("win-a", 1000, ReplayProviderMode::FusedAll, 1500)
            .expect("deadline win-a");

        // Wrong encounter ID or stale revision fails closed.
        assert!(matches!(
            arbiter.dispatch_to_window(&MultiWindowDispatchRequest {
                target_window_id: "win-a".to_string(),
                expected_encounter_id: "enc-wrong".to_string(),
                expected_revision: 1,
                decision_time_ms: 1100,
                mode: ReplayProviderMode::FusedAll,
                action_id: "strike:boss-sentinel".to_string(),
                target_actor_id: Some("boss-sentinel".to_string()),
            }),
            Err(RecordingEnvError::StaleBindingMismatch { .. })
        ));
        assert!(matches!(
            arbiter.dispatch_to_window(&MultiWindowDispatchRequest {
                target_window_id: "win-a".to_string(),
                expected_encounter_id: "enc-a".to_string(),
                expected_revision: 99,
                decision_time_ms: 1100,
                mode: ReplayProviderMode::FusedAll,
                action_id: "strike:boss-sentinel".to_string(),
                target_actor_id: Some("boss-sentinel".to_string()),
            }),
            Err(RecordingEnvError::StaleBindingMismatch { .. })
        ));

        // Expired undispatched deadline fails closed in both scheduler and dispatch.
        assert!(matches!(
            arbiter.next_urgent_window(1501, ReplayProviderMode::FusedAll),
            Err(RecordingEnvError::DecisionDeadlineExpired { .. })
        ));
        assert!(matches!(
            arbiter.dispatch_to_window(&MultiWindowDispatchRequest {
                target_window_id: "win-a".to_string(),
                expected_encounter_id: "enc-a".to_string(),
                expected_revision: 1,
                decision_time_ms: 1501,
                mode: ReplayProviderMode::FusedAll,
                action_id: "strike:boss-sentinel".to_string(),
                target_actor_id: Some("boss-sentinel".to_string()),
            }),
            Err(RecordingEnvError::DecisionDeadlineExpired { .. })
        ));

        // Per-window calibration fails closed when empty, succeeds once populated, and clears on reset_all.
        assert!(matches!(
            arbiter.finalize_all_calibrations(),
            Err(RecordingEnvError::EmptyCalibrationSample)
        ));
        let dist = OutcomeDistribution {
            horizon_turns: 2,
            win_prob: 0.7,
            loss_prob: 0.1,
            ongoing_prob: 0.2,
            unknown_prob: 0.0,
            ruleset_id: "beacon-two-window-v1".to_string(),
            opponent_assumptions: vec!["telegraphed-interrupt".to_string()],
        };
        arbiter
            .record_window_calibration(
                "win-a",
                "enc-a",
                1000,
                "strike:boss-sentinel",
                true,
                true,
                false,
                25.0,
                &dist,
                "win",
            )
            .expect("cal sample");
        let summaries = arbiter.finalize_all_calibrations().expect("summaries");
        assert_eq!(summaries["win-a"].sample_count, 1);

        arbiter.reset_all();
        assert_eq!(arbiter.active_window_id(), None);
        assert!(arbiter.switch_log().is_empty());
        assert!(arbiter.dispatch_log().is_empty());
        assert!(matches!(
            arbiter.finalize_all_calibrations(),
            Err(RecordingEnvError::EmptyCalibrationSample)
        ));
    }
}
