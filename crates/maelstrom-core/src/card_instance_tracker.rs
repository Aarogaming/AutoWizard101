#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! `card_instance_tracker`: Multi-Frame Hovered vs. Selected Card-Instance Tracker & Episode
//! Terminal Outcome Classifier (`PROP-UI-STATE-01`).
//!
//! # Component Ownership & Safety Invariants
//! - **Independent Hover vs. Selection Binding:** Hovered card expansion (upper-edge elevation /
//!   height growth) and selected card binding (non-dimmed slot chroma during target-selection
//!   mode) are resolved strictly independently. Enlarging or hovering a grayed copy of a spell
//!   (for example Fireblade `+35%` instance `1387786`) can never overwrite or clear the bound
//!   selected instance (`+45%` instance `1387867`), and clearing hover leaves selection intact.
//! - **Temporal Overlapping-Expansion Resolution (Fail-Closed on Ambiguity):** When two adjacent
//!   cards are simultaneously above the expansion threshold (for example during a rapid cursor
//!   sweep across Colossal and Satyr `4880285`), single-frame edge scores can be nearly tied.
//!   This tracker resolves overlap using pointer proximity or consecutive-frame height velocity
//!   (rising vs. shrinking card) and retains a resolved hover only while it stays distinctly
//!   taller. Whenever overlap remains ambiguous, it **fails closed** by returning
//!   [`HoverResolution::AmbiguousWithheld`] (`hovered_instance == None`) rather than guessing.
//! - **No Ambient Clocks or I/O:** All timestamps (`captured_ms`) and thresholds
//!   ([`CardInstanceTrackerConfig`]) are caller-injected (`kernel` ring, `0/0/0/0`). Non-monotonic
//!   frames (`captured_ms < last_captured_ms`) are rejected without mutating tracker state.
//! - **Explicit Terminal Outcome Separation:** [`classify_episode_terminal`] keeps observed
//!   [`EpisodeTerminalVerdict::Defeat`] strictly separate from
//!   [`EpisodeTerminalVerdict::ClipEndedMidFight`] and [`EpisodeTerminalVerdict::Timeout`].

use crate::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[crate::data_service::CallSpec {
        capability: "core.cards.instance-track",
        inputs: &["hand-frame-samples"],
        outputs: &["hover-selection", "terminal-outcome"],
        subscribes: &[crate::data_service::DataTopic::Context],
        publishes: &[],
    }],
    calls: &[],
};

use alloc::collections::BTreeMap;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

/// Default minimum upper-edge strength indicating a card is visibly enlarged above resting hand
/// baseline.
///
/// Calibration default (offline replay heuristic; not a game-binary constant). Callers may inject
/// per-resolution thresholds via [`CardInstanceTrackerConfig`].
pub const DEFAULT_MIN_EXPANSION_EDGE_STRENGTH: f64 = 45.0;

/// Default minimum positive frame-over-frame height increase (`px`) required to treat a slot as
/// actively rising during an overlapping card expansion.
///
/// Calibration default chosen above single-pixel subpixel/compression jitter.
pub const DEFAULT_MIN_HEIGHT_RISE_PX: f64 = 2.0;

/// Default minimum score separation required between the top two expanded slots before resolving
/// single-frame or pointer overlap without temporal disambiguation.
///
/// Calibration default: Night Orb 88 s overlapping Colossal/Satyr edge scores differed by only `2`
/// (`108` vs `110`), which must withhold under this `6.0` margin.
pub const DEFAULT_MIN_DOMINANCE_MARGIN: f64 = 6.0;

/// Default maximum horizontal pixel distance (`|pointer_x - slot.center_x|`) for pointer evidence
/// to claim an expanded card during overlap.
///
/// Calibration default (~half a standard hand-card width at 1080p–1440p).
pub const DEFAULT_POINTER_PROXIMITY_MAX_PX: f64 = 48.0;

/// Default minimum chromatic saturation score (`0.0..=1.0`) identifying a colored (non-grayed)
/// selected card while target-selection mode is active.
///
/// Calibration default separating full-color selected cards from dimmed hand slots.
pub const DEFAULT_SELECTION_CHROMA_MIN: f64 = 0.25;

/// Default minimum chroma separation between the top two colored slots during target-selection
/// mode; narrower margins withhold selection rather than guessing.
pub const DEFAULT_SELECTION_CHROMA_MARGIN: f64 = 0.08;

/// Default minimum pixel height advantage allowing a previously bound hovered instance to remain
/// bound across subsequent steady-state frames while a neighbor finishes shrinking.
pub const DEFAULT_RETAIN_HEIGHT_ADVANTAGE_PX: f64 = 4.0;

/// Constructor-injected thresholds controlling hover expansion, temporal disambiguation, and
/// target-mode selection binding.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CardInstanceTrackerConfig {
    /// Minimum `edge_strength` required for a slot to be considered expanded/enlarged.
    pub min_expansion_edge_strength: f64,
    /// Minimum positive height delta (`px`) for a slot to count as actively rising.
    pub min_height_rise_px: f64,
    /// Minimum edge or pointer-distance margin required to declare an unambiguous winner.
    pub min_dominance_margin: f64,
    /// Maximum horizontal distance (`px`) from observed pointer `x` to a slot center.
    pub pointer_proximity_max_px: f64,
    /// Minimum chroma score for a non-dimmed slot to qualify as the selected card in target mode.
    pub selection_chroma_min: f64,
    /// Minimum chroma lead over the second-highest non-dimmed slot during target mode.
    pub selection_chroma_margin: f64,
    /// Minimum height lead (`px`) over rivals required to retain an already-bound hover.
    pub retain_height_advantage_px: f64,
}

impl Default for CardInstanceTrackerConfig {
    fn default() -> Self {
        Self {
            min_expansion_edge_strength: DEFAULT_MIN_EXPANSION_EDGE_STRENGTH,
            min_height_rise_px: DEFAULT_MIN_HEIGHT_RISE_PX,
            min_dominance_margin: DEFAULT_MIN_DOMINANCE_MARGIN,
            pointer_proximity_max_px: DEFAULT_POINTER_PROXIMITY_MAX_PX,
            selection_chroma_min: DEFAULT_SELECTION_CHROMA_MIN,
            selection_chroma_margin: DEFAULT_SELECTION_CHROMA_MARGIN,
            retain_height_advantage_px: DEFAULT_RETAIN_HEIGHT_ADVANTAGE_PX,
        }
    }
}

/// Observed visual and UI-tree attributes for one card instance in a combat hand frame.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CardSlotObservation {
    /// Stable instance identifier (e.g. UI-tree card instance ID distinguishing duplicate copies).
    pub instance_id: String,
    /// Optional human-readable card title (may be `None` when OCR is unreadable).
    pub card_name: Option<String>,
    /// Left-to-right hand slot index (`0`-based).
    pub slot_index: usize,
    /// Observed horizontal slot center in frame pixel coordinates.
    pub center_x: f64,
    /// Observed upper card edge `y` coordinate in frame pixels (smaller `y` = taller rise).
    pub top_y: f64,
    /// Observed card height in pixels (`>= 0.0`).
    pub height_px: f64,
    /// Upper-edge strength score distinguishing expanded cards from resting hand cards.
    pub edge_strength: f64,
    /// Normalized slot chroma score (`0.0..=1.0`) distinguishing colored vs. grayed cards.
    pub chroma_score: f64,
    /// Whether the card slot is visibly dimmed/grayed out (e.g. non-selected card in target mode).
    pub dimmed: bool,
}

impl CardSlotObservation {
    /// Returns `true` when all geometric and visual measurements are finite and non-negative where
    /// physically required. Malformed observations are ignored fail-closed.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        !self.instance_id.is_empty()
            && self.center_x.is_finite()
            && self.top_y.is_finite()
            && self.height_px.is_finite()
            && self.height_px >= 0.0
            && self.edge_strength.is_finite()
            && self.chroma_score.is_finite()
    }
}

/// One time-stamped hand observation fed into [`MultiFrameCardInstanceTracker`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HandFrameSample {
    /// Caller-supplied monotonic capture timestamp in milliseconds.
    pub captured_ms: u64,
    /// True when the friendly/enemy target-selection prompt is active on this frame.
    pub target_prompt_active: bool,
    /// Optional cursor `(x, y)` coordinates in the same pixel coordinate space as [`CardSlotObservation`].
    pub pointer_xy: Option<(f64, f64)>,
    /// Observed card slots for this frame.
    pub slots: Vec<CardSlotObservation>,
}

/// Evidence explaining why a hover candidate was accepted.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum HoverEvidence {
    /// Only one slot exceeded the expansion threshold.
    SingleExpanded,
    /// Overlapping expansion was resolved by observed pointer horizontal proximity.
    PointerProximity {
        /// Horizontal distance (`px`) between pointer and winning slot center.
        distance_px: f64,
    },
    /// Overlapping expansion was resolved because this slot rose while rivals shrank or stalled.
    ConsecutiveFrameRise {
        /// Frame-over-frame height gain (`px`) of the winning slot.
        delta_height_px: f64,
    },
    /// Previously resolved hover stayed distinctly taller than all other expanded slots.
    RetainedDominantHeight {
        /// Height lead (`px`) above the second-tallest expanded slot.
        height_advantage_px: f64,
    },
    /// One expanded slot clearly dominated rivals in both edge strength and height.
    DominantExpansion {
        /// Edge-strength lead above the runner-up.
        edge_margin: f64,
        /// Height lead (`px`) above the runner-up.
        height_advantage_px: f64,
    },
}

/// Outcome of hover-instance resolution for a single frame.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum HoverResolution {
    /// No card slot exceeded the expansion threshold.
    NoneHovered,
    /// Unambiguous hovered instance with explicit evidence.
    Resolved {
        /// Winning card instance ID.
        instance_id: String,
        /// Evidence justifying the binding.
        evidence: HoverEvidence,
    },
    /// Multiple cards were expanded and could not be disambiguated; hover withheld fail-closed.
    AmbiguousWithheld {
        /// Competing expanded card instance IDs.
        candidates: Vec<String>,
        /// Human-readable reason explaining why hover was withheld.
        reason: String,
    },
}

/// Outcome of target-mode selected-instance resolution for a single frame.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum SelectionResolution {
    /// Target mode is inactive or no colored non-dimmed slot is present.
    NoneSelected,
    /// Unambiguous selected card instance.
    Resolved {
        /// Selected card instance ID.
        instance_id: String,
        /// True when this instance matches the immediately preceding selected instance.
        retained: bool,
    },
    /// Multiple colored non-dimmed slots were within the ambiguity margin; selection withheld.
    AmbiguousWithheld {
        /// Competing non-dimmed colored card instance IDs.
        candidates: Vec<String>,
        /// Human-readable reason explaining why selection was withheld.
        reason: String,
    },
}

/// Per-frame output of [`MultiFrameCardInstanceTracker::observe`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CardInstanceFrameVerdict {
    /// Timestamp copied from the input [`HandFrameSample`].
    pub captured_ms: u64,
    /// Whether target-selection mode was active on this frame.
    pub target_prompt_active: bool,
    /// Resolved hovered card instance ID, or `None` if unhovered or withheld.
    pub hovered_instance: Option<String>,
    /// Resolved selected card instance ID, or `None` if unselected or withheld.
    pub selected_instance: Option<String>,
    /// Full structured hover verdict and evidence.
    pub hover_resolution: HoverResolution,
    /// Full structured selection verdict.
    pub selection_resolution: SelectionResolution,
    /// True when the sample was rejected because `captured_ms < last_captured_ms`.
    pub stale_or_non_monotonic: bool,
}

/// Stateful multi-frame tracker that resolves hovered and selected card instances independently
/// and fails closed on overlapping-expansion ambiguity.
#[derive(Debug, Clone)]
pub struct MultiFrameCardInstanceTracker {
    config: CardInstanceTrackerConfig,
    last_captured_ms: Option<u64>,
    prev_heights: BTreeMap<String, f64>,
    current_hover: Option<String>,
    current_selected: Option<String>,
}

impl Default for MultiFrameCardInstanceTracker {
    fn default() -> Self {
        Self::new(CardInstanceTrackerConfig::default())
    }
}

impl MultiFrameCardInstanceTracker {
    /// Creates a new tracker with caller-supplied thresholds.
    #[must_use]
    pub fn new(config: CardInstanceTrackerConfig) -> Self {
        Self {
            config,
            last_captured_ms: None,
            prev_heights: BTreeMap::new(),
            current_hover: None,
            current_selected: None,
        }
    }

    /// Resets all temporal history (call on round change or hand rebuild).
    pub fn reset(&mut self) {
        self.last_captured_ms = None;
        self.prev_heights.clear();
        self.current_hover = None;
        self.current_selected = None;
    }

    /// Returns the currently bound hovered instance, if any.
    #[must_use]
    pub fn current_hover(&self) -> Option<&str> {
        self.current_hover.as_deref()
    }

    /// Returns the currently bound selected instance, if any.
    #[must_use]
    pub fn current_selected(&self) -> Option<&str> {
        self.current_selected.as_deref()
    }

    /// Processes one [`HandFrameSample`] and returns independent hover and selection verdicts.
    ///
    /// Non-monotonic samples (`captured_ms < last_captured_ms`) are rejected fail-closed without
    /// modifying tracker state.
    pub fn observe(&mut self, sample: &HandFrameSample) -> CardInstanceFrameVerdict {
        if let Some(prev_ms) = self.last_captured_ms {
            if sample.captured_ms < prev_ms {
                return CardInstanceFrameVerdict {
                    captured_ms: sample.captured_ms,
                    target_prompt_active: sample.target_prompt_active,
                    hovered_instance: None,
                    selected_instance: None,
                    hover_resolution: HoverResolution::AmbiguousWithheld {
                        candidates: Vec::new(),
                        reason: "non-monotonic frame timestamp rejected".to_string(),
                    },
                    selection_resolution: SelectionResolution::AmbiguousWithheld {
                        candidates: Vec::new(),
                        reason: "non-monotonic frame timestamp rejected".to_string(),
                    },
                    stale_or_non_monotonic: true,
                };
            }
        }

        let valid_slots: Vec<&CardSlotObservation> =
            sample.slots.iter().filter(|s| s.is_valid()).collect();

        let hover_resolution = self.resolve_hover(&valid_slots, sample.pointer_xy);
        let hovered_instance = match &hover_resolution {
            HoverResolution::Resolved { instance_id, .. } => Some(instance_id.clone()),
            HoverResolution::NoneHovered | HoverResolution::AmbiguousWithheld { .. } => None,
        };
        self.current_hover = hovered_instance.clone();

        let selection_resolution =
            self.resolve_selection(&valid_slots, sample.target_prompt_active);
        let selected_instance = match &selection_resolution {
            SelectionResolution::Resolved { instance_id, .. } => Some(instance_id.clone()),
            SelectionResolution::NoneSelected | SelectionResolution::AmbiguousWithheld { .. } => {
                None
            }
        };
        self.current_selected = selected_instance.clone();

        self.prev_heights.clear();
        for slot in &valid_slots {
            self.prev_heights
                .insert(slot.instance_id.clone(), slot.height_px);
        }
        self.last_captured_ms = Some(sample.captured_ms);

        CardInstanceFrameVerdict {
            captured_ms: sample.captured_ms,
            target_prompt_active: sample.target_prompt_active,
            hovered_instance,
            selected_instance,
            hover_resolution,
            selection_resolution,
            stale_or_non_monotonic: false,
        }
    }

    fn resolve_hover(
        &self,
        valid_slots: &[&CardSlotObservation],
        pointer_xy: Option<(f64, f64)>,
    ) -> HoverResolution {
        let expanded: Vec<&CardSlotObservation> = valid_slots
            .iter()
            .copied()
            .filter(|s| s.edge_strength >= self.config.min_expansion_edge_strength)
            .collect();

        if expanded.is_empty() {
            return HoverResolution::NoneHovered;
        }

        if expanded.len() == 1 {
            return HoverResolution::Resolved {
                instance_id: expanded[0].instance_id.clone(),
                evidence: HoverEvidence::SingleExpanded,
            };
        }

        // 1. Optional pointer proximity disambiguation (when pointer coordinates are valid).
        if let Some((px, py)) = pointer_xy {
            if px.is_finite() && py.is_finite() {
                let mut by_dist: Vec<(&CardSlotObservation, f64)> = expanded
                    .iter()
                    .copied()
                    .map(|s| (s, (px - s.center_x).abs()))
                    .collect();
                by_dist.sort_by(|a, b| a.1.total_cmp(&b.1));
                if let (Some((best, best_dist)), Some((_, second_dist))) =
                    (by_dist.first(), by_dist.get(1))
                {
                    // In the card's column but above or below it is not pointing at it.
                    if (best.top_y..=best.top_y + best.height_px).contains(&py)
                        && *best_dist <= self.config.pointer_proximity_max_px
                        && (*second_dist - *best_dist) >= self.config.min_dominance_margin
                    {
                        return HoverResolution::Resolved {
                            instance_id: best.instance_id.clone(),
                            evidence: HoverEvidence::PointerProximity {
                                distance_px: *best_dist,
                            },
                        };
                    }
                }
            }
        }

        // 2. Consecutive-frame height velocity: pick a uniquely rising slot over shrinking/flat rivals.
        let mut deltas: Vec<(&CardSlotObservation, f64)> = Vec::new();
        for slot in &expanded {
            if let Some(prev_h) = self.prev_heights.get(&slot.instance_id) {
                deltas.push((slot, slot.height_px - *prev_h));
            }
        }
        if deltas.len() == expanded.len() {
            deltas.sort_by(|a, b| b.1.total_cmp(&a.1));
            if let (Some((leader, leader_delta)), Some((_, runner_delta))) =
                (deltas.first(), deltas.get(1))
            {
                let clearly_rising = *leader_delta >= self.config.min_height_rise_px;
                let rival_shrinking_or_behind = *runner_delta <= 0.0
                    || (*leader_delta - *runner_delta) >= self.config.min_height_rise_px;
                if clearly_rising && rival_shrinking_or_behind {
                    return HoverResolution::Resolved {
                        instance_id: leader.instance_id.clone(),
                        evidence: HoverEvidence::ConsecutiveFrameRise {
                            delta_height_px: *leader_delta,
                        },
                    };
                }
            }
        }

        // 3. Retain previously bound hover if it stays distinctly taller than every expanded rival.
        let mut by_height: Vec<&CardSlotObservation> = expanded.clone();
        by_height.sort_by(|a, b| b.height_px.total_cmp(&a.height_px));
        if let (Some(tallest), Some(second_tallest)) = (by_height.first(), by_height.get(1)) {
            let height_adv = tallest.height_px - second_tallest.height_px;
            if let Some(prev_hover) = self.current_hover.as_deref() {
                if tallest.instance_id == prev_hover
                    && height_adv >= self.config.retain_height_advantage_px
                {
                    return HoverResolution::Resolved {
                        instance_id: tallest.instance_id.clone(),
                        evidence: HoverEvidence::RetainedDominantHeight {
                            height_advantage_px: height_adv,
                        },
                    };
                }
            }

            // 4. Single-frame dominance requires clear separation in BOTH edge strength and height.
            let mut by_edge: Vec<&CardSlotObservation> = expanded.clone();
            by_edge.sort_by(|a, b| b.edge_strength.total_cmp(&a.edge_strength));
            if let (Some(strongest), Some(second_strongest)) = (by_edge.first(), by_edge.get(1)) {
                let edge_margin = strongest.edge_strength - second_strongest.edge_strength;
                if strongest.instance_id == tallest.instance_id
                    && edge_margin >= self.config.min_dominance_margin
                    && height_adv >= self.config.retain_height_advantage_px
                {
                    return HoverResolution::Resolved {
                        instance_id: strongest.instance_id.clone(),
                        evidence: HoverEvidence::DominantExpansion {
                            edge_margin,
                            height_advantage_px: height_adv,
                        },
                    };
                }
            }
        }

        // Fail closed on overlapping expansion ambiguity.
        let candidates = expanded.iter().map(|s| s.instance_id.clone()).collect();
        HoverResolution::AmbiguousWithheld {
            candidates,
            reason: "overlapping expanded cards without pointer or height-rise disambiguation"
                .to_string(),
        }
    }

    fn resolve_selection(
        &self,
        valid_slots: &[&CardSlotObservation],
        target_prompt_active: bool,
    ) -> SelectionResolution {
        if !target_prompt_active {
            return SelectionResolution::NoneSelected;
        }

        let mut colored: Vec<&CardSlotObservation> = valid_slots
            .iter()
            .copied()
            .filter(|s| !s.dimmed && s.chroma_score >= self.config.selection_chroma_min)
            .collect();

        if colored.is_empty() {
            return SelectionResolution::NoneSelected;
        }

        colored.sort_by(|a, b| b.chroma_score.total_cmp(&a.chroma_score));
        let top = colored[0];
        if let Some(second) = colored.get(1) {
            if (top.chroma_score - second.chroma_score) < self.config.selection_chroma_margin {
                return SelectionResolution::AmbiguousWithheld {
                    candidates: colored.iter().map(|s| s.instance_id.clone()).collect(),
                    reason: "multiple non-dimmed colored cards within selection chroma margin"
                        .to_string(),
                };
            }
        }

        let retained = self.current_selected.as_deref() == Some(top.instance_id.as_str());
        SelectionResolution::Resolved {
            instance_id: top.instance_id.clone(),
            retained,
        }
    }
}

/// Terminal classification of a combat episode or recording clip.
///
/// Enforces the invariant that a clip ending mid-fight or an execution timeout is never reported
/// as an observed [`EpisodeTerminalVerdict::Defeat`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum EpisodeTerminalVerdict {
    /// All opposing combatants reached `<= 0` HP while player remained alive.
    Victory,
    /// Player HP was directly observed at `<= 0`.
    Defeat,
    /// Source capture/replay ended while combat was still active (no observed duel outcome).
    ClipEndedMidFight,
    /// Bounded episode/round horizon elapsed before a duel outcome was observed.
    Timeout,
    /// Episode is still active or terminal evidence is absent.
    Unknown,
}

/// Classifies an episode's terminal state strictly from observed duel facts, keeping non-terminal
/// recording ends and timeouts separate from observed defeat.
#[must_use]
pub fn classify_episode_terminal(
    player_hp: Option<i32>,
    all_enemies_defeated: Option<bool>,
    clip_ended: bool,
    timed_out: bool,
) -> EpisodeTerminalVerdict {
    if let Some(hp) = player_hp {
        if hp <= 0 {
            return EpisodeTerminalVerdict::Defeat;
        }
        if all_enemies_defeated == Some(true) {
            return EpisodeTerminalVerdict::Victory;
        }
    }
    if timed_out {
        return EpisodeTerminalVerdict::Timeout;
    }
    if clip_ended {
        return EpisodeTerminalVerdict::ClipEndedMidFight;
    }
    EpisodeTerminalVerdict::Unknown
}

/// Contract of `core.cards.instance-track`: resolve one hand frame against the frames before it.
pub struct TrackHand;

impl crate::data_service::Capability for TrackHand {
    const ID: &'static str = "core.cards.instance-track";
    type Request<'a> = &'a HandFrameSample;
    type Response = CardInstanceFrameVerdict;
}

impl crate::data_service::CapabilityProviderMut<TrackHand> for MultiFrameCardInstanceTracker {
    const REGISTRY: &'static ModuleRegistry = &REGISTRY;
    fn invoke_mut(&mut self, sample: &HandFrameSample) -> CardInstanceFrameVerdict {
        self.observe(sample)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slot(
        id: &str,
        name: &str,
        idx: usize,
        center_x: f64,
        height_px: f64,
        edge_strength: f64,
        chroma_score: f64,
        dimmed: bool,
    ) -> CardSlotObservation {
        CardSlotObservation {
            instance_id: id.to_string(),
            card_name: Some(name.to_string()),
            slot_index: idx,
            center_x,
            top_y: 1200.0 - height_px,
            height_px,
            edge_strength,
            chroma_score,
            dimmed,
        }
    }

    #[test]
    fn fireblade_39s_tracks_hovered_and_selected_copies_independently() {
        let mut tracker = MultiFrameCardInstanceTracker::default();

        // 39.0 s: +45% copy 1387867 is selected (colored, resting), while +35% copy 1387786 is
        // dimmed/grayed and simultaneously enlarged under hover.
        let frame_39 = HandFrameSample {
            captured_ms: 39_000,
            target_prompt_active: true,
            pointer_xy: None,
            slots: vec![
                slot("1387867", "Fireblade", 1, 920.0, 140.0, 22.0, 0.78, false),
                slot("1387786", "Fireblade", 2, 1060.0, 178.0, 112.0, 0.08, true),
            ],
        };
        let v39 = tracker.observe(&frame_39);
        assert_eq!(v39.hovered_instance.as_deref(), Some("1387786"));
        assert_eq!(v39.selected_instance.as_deref(), Some("1387867"));
        assert_eq!(
            v39.selection_resolution,
            SelectionResolution::Resolved {
                instance_id: "1387867".to_string(),
                retained: false,
            }
        );

        // 39.5 s & 40.0 s: hover clears while target mode persists; selection stays bound.
        for ts in [39_500u64, 40_000u64] {
            let v = tracker.observe(&HandFrameSample {
                captured_ms: ts,
                target_prompt_active: true,
                pointer_xy: None,
                slots: vec![
                    slot("1387867", "Fireblade", 1, 920.0, 140.0, 22.0, 0.76, false),
                    slot("1387786", "Fireblade", 2, 1060.0, 140.0, 24.0, 0.09, true),
                ],
            });
            assert_eq!(v.hover_resolution, HoverResolution::NoneHovered);
            assert_eq!(v.hovered_instance, None);
            assert_eq!(v.selected_instance.as_deref(), Some("1387867"));
            assert_eq!(
                v.selection_resolution,
                SelectionResolution::Resolved {
                    instance_id: "1387867".to_string(),
                    retained: true,
                }
            );
        }
    }

    #[test]
    fn night_orb_88s_withholds_on_initial_overlap_then_resolves_satyr_rise_and_retains() {
        let mut tracker = MultiFrameCardInstanceTracker::default();

        // seq01 (~87.93 s): Colossal and Satyr both expanded with near-tied edge scores (108 vs 110).
        // No prior frame and no pointer -> MUST withhold fail-closed.
        let seq01 = tracker.observe(&HandFrameSample {
            captured_ms: 87_930,
            target_prompt_active: false,
            pointer_xy: None,
            slots: vec![
                slot("4880282", "Wild Blade", 0, 820.0, 140.0, 20.0, 0.65, false),
                slot("4880284", "Colossal", 1, 960.0, 162.0, 108.0, 0.70, false),
                slot("4880285", "Satyr", 2, 1100.0, 163.0, 110.0, 0.72, false),
            ],
        });
        assert_eq!(seq01.hovered_instance, None);
        assert!(matches!(
            seq01.hover_resolution,
            HoverResolution::AmbiguousWithheld { .. }
        ));
        assert_eq!(seq01.selected_instance, None);

        // seq02 (~87.96 s): Colossal shrinks (-12 px) while Satyr rises (+11 px) -> binds Satyr 4880285.
        let seq02 = tracker.observe(&HandFrameSample {
            captured_ms: 87_965,
            target_prompt_active: false,
            pointer_xy: None,
            slots: vec![
                slot("4880282", "Wild Blade", 0, 820.0, 140.0, 20.0, 0.65, false),
                slot("4880284", "Colossal", 1, 960.0, 150.0, 74.0, 0.70, false),
                slot("4880285", "Satyr", 2, 1100.0, 174.0, 114.0, 0.72, false),
            ],
        });
        assert_eq!(seq02.hovered_instance.as_deref(), Some("4880285"));
        assert!(matches!(
            seq02.hover_resolution,
            HoverResolution::Resolved {
                evidence: HoverEvidence::ConsecutiveFrameRise { .. },
                ..
            }
        ));
        assert_eq!(seq02.selected_instance, None);

        // seq03 (88.00 s): Satyr holds steady taller height while Colossal finishes shrinking -> retained.
        let seq03 = tracker.observe(&HandFrameSample {
            captured_ms: 88_000,
            target_prompt_active: false,
            pointer_xy: None,
            slots: vec![
                slot("4880282", "Wild Blade", 0, 820.0, 140.0, 20.0, 0.65, false),
                slot("4880284", "Colossal", 1, 960.0, 148.0, 60.0, 0.70, false),
                slot("4880285", "Satyr", 2, 1100.0, 174.0, 112.0, 0.72, false),
            ],
        });
        assert_eq!(seq03.hovered_instance.as_deref(), Some("4880285"));
        assert!(matches!(
            seq03.hover_resolution,
            HoverResolution::Resolved {
                evidence: HoverEvidence::RetainedDominantHeight { .. },
                ..
            }
        ));
        assert_eq!(seq03.selected_instance, None);

        // 90.00 s: target mode activates with Wild Blade 4880282 colored and others dimmed.
        let frame_90 = tracker.observe(&HandFrameSample {
            captured_ms: 90_000,
            target_prompt_active: true,
            pointer_xy: None,
            slots: vec![
                slot("4880282", "Wild Blade", 0, 820.0, 142.0, 25.0, 0.80, false),
                slot("4880284", "Colossal", 1, 960.0, 140.0, 20.0, 0.08, true),
                slot("4880285", "Satyr", 2, 1100.0, 140.0, 20.0, 0.09, true),
            ],
        });
        assert_eq!(frame_90.hovered_instance, None);
        assert_eq!(frame_90.selected_instance.as_deref(), Some("4880282"));
    }

    #[test]
    fn equal_rise_without_pointer_withholds_while_pointer_disambiguates() {
        let mut tracker = MultiFrameCardInstanceTracker::default();

        // Baseline frame
        let _ = tracker.observe(&HandFrameSample {
            captured_ms: 1_000,
            target_prompt_active: false,
            pointer_xy: None,
            slots: vec![
                slot("A", "Colossal", 0, 900.0, 140.0, 20.0, 0.7, false),
                slot("B", "Satyr", 1, 1040.0, 140.0, 20.0, 0.7, false),
            ],
        });

        // Both rise equally (+15 px) with no pointer -> fail closed.
        let ambiguous = tracker.observe(&HandFrameSample {
            captured_ms: 1_050,
            target_prompt_active: false,
            pointer_xy: None,
            slots: vec![
                slot("A", "Colossal", 0, 900.0, 155.0, 100.0, 0.7, false),
                slot("B", "Satyr", 1, 1040.0, 155.0, 101.0, 0.7, false),
            ],
        });
        assert_eq!(ambiguous.hovered_instance, None);
        assert!(matches!(
            ambiguous.hover_resolution,
            HoverResolution::AmbiguousWithheld { .. }
        ));

        // A cursor in B's column but off the card (on an enemy above, or below the hand) is not
        // evidence about either card.
        for (ts, y) in [(1_060, 300.0), (1_070, 1_300.0)] {
            let off_card = tracker.observe(&HandFrameSample {
                captured_ms: ts,
                target_prompt_active: false,
                pointer_xy: Some((1038.0, y)),
                slots: vec![
                    slot("A", "Colossal", 0, 900.0, 155.0, 100.0, 0.7, false),
                    slot("B", "Satyr", 1, 1040.0, 155.0, 101.0, 0.7, false),
                ],
            });
            assert_eq!(off_card.hovered_instance, None, "pointer y {y}");
        }

        // Same equal expansion with cursor directly over slot B -> resolved via PointerProximity.
        let with_pointer = tracker.observe(&HandFrameSample {
            captured_ms: 1_100,
            target_prompt_active: false,
            pointer_xy: Some((1038.0, 1080.0)),
            slots: vec![
                slot("A", "Colossal", 0, 900.0, 155.0, 100.0, 0.7, false),
                slot("B", "Satyr", 1, 1040.0, 155.0, 101.0, 0.7, false),
            ],
        });
        assert_eq!(with_pointer.hovered_instance.as_deref(), Some("B"));
        assert!(matches!(
            with_pointer.hover_resolution,
            HoverResolution::Resolved {
                evidence: HoverEvidence::PointerProximity { .. },
                ..
            }
        ));
    }

    #[test]
    fn non_monotonic_timestamp_and_non_finite_slots_fail_closed() {
        let mut tracker = MultiFrameCardInstanceTracker::default();
        let _ = tracker.observe(&HandFrameSample {
            captured_ms: 5_000,
            target_prompt_active: false,
            pointer_xy: None,
            slots: vec![slot("A", "Satyr", 0, 900.0, 175.0, 110.0, 0.7, false)],
        });
        assert_eq!(tracker.current_hover(), Some("A"));

        // Older frame must be rejected without erasing prior state.
        let stale = tracker.observe(&HandFrameSample {
            captured_ms: 4_500,
            target_prompt_active: false,
            pointer_xy: None,
            slots: vec![slot("B", "Colossal", 1, 1040.0, 175.0, 110.0, 0.7, false)],
        });
        assert!(stale.stale_or_non_monotonic);
        assert_eq!(stale.hovered_instance, None);
        assert_eq!(tracker.current_hover(), Some("A"));

        // NaN slot is ignored fail-closed.
        let nan_frame = tracker.observe(&HandFrameSample {
            captured_ms: 5_100,
            target_prompt_active: false,
            pointer_xy: None,
            slots: vec![CardSlotObservation {
                instance_id: "BAD".to_string(),
                card_name: None,
                slot_index: 0,
                center_x: f64::NAN,
                top_y: 1000.0,
                height_px: 180.0,
                edge_strength: 120.0,
                chroma_score: 0.9,
                dimmed: false,
            }],
        });
        assert_eq!(nan_frame.hover_resolution, HoverResolution::NoneHovered);
    }

    #[test]
    fn terminal_verdict_separates_defeat_from_clip_end_and_timeout() {
        assert_eq!(
            classify_episode_terminal(Some(500), Some(true), false, false),
            EpisodeTerminalVerdict::Victory
        );
        assert_eq!(
            classify_episode_terminal(Some(0), Some(false), false, false),
            EpisodeTerminalVerdict::Defeat
        );
        // Clip ending mid-fight (Fireblade enemy anim, Night Orb target prompt) is NOT defeat.
        assert_eq!(
            classify_episode_terminal(Some(5034), Some(false), true, false),
            EpisodeTerminalVerdict::ClipEndedMidFight
        );
        // Timeout is NOT defeat.
        assert_eq!(
            classify_episode_terminal(Some(1200), Some(false), false, true),
            EpisodeTerminalVerdict::Timeout
        );
        assert_eq!(
            classify_episode_terminal(None, None, false, false),
            EpisodeTerminalVerdict::Unknown
        );
        // Unread player HP must NEVER claim Victory even if enemies appear defeated.
        assert_eq!(
            classify_episode_terminal(None, Some(true), false, false),
            EpisodeTerminalVerdict::Unknown
        );
        assert_eq!(
            classify_episode_terminal(None, Some(true), true, false),
            EpisodeTerminalVerdict::ClipEndedMidFight
        );
        assert_eq!(
            classify_episode_terminal(None, Some(true), false, true),
            EpisodeTerminalVerdict::Timeout
        );
    }
}
