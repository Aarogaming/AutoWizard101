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
//!    probability distributions, stale session/window bindings, or cross-window leakage always
//!    return `Err(RecordingEnvError::...)` rather than `Ok`.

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

    /// Scores a virtual receipt against isolated scorer truth. If the action matches the filmed
    /// cast, returns the observed consequence; otherwise labels the outcome as a simulation branch.
    pub fn score_virtual_dispatch(
        &self,
        receipt: &VirtualDispatchReceipt,
        alternate_branch: Option<OutcomeDistribution>,
    ) -> Result<ReplayDecisionScore, RecordingEnvError> {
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
}
