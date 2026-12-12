//! `maelstrom-core`: Domain types, Arbiter confidence gate, deck model, and observation contracts.
//! Uses `alloc` types and no OS or UI APIs, but it is a `std` library: it does not build with
//! `--no-default-features` (float math such as `floor`/`sin`/`cos` needs `std` or `libm`).

// Retained for a possible future no_std port; not currently supported (see header).
#![cfg_attr(not(feature = "std"), no_std)]

extern crate alloc;

use alloc::string::String;
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};
pub use uuid::Uuid;

pub mod ach_diagnosis;
pub mod achievement_constellation;
pub mod activities;
pub mod adapter_manifest;
pub mod anytime_budget;
#[path = "../../../MaelstromNavigation/rust/core_behavior_tree.rs"]
pub mod behavior_tree;
pub mod belief_state;
#[cfg(feature = "std")]
pub mod binary_bus;
pub mod capability_token;
pub mod card_instance_tracker;
pub mod card_router;
pub mod calibration_restore;
pub mod capture_clock;
pub mod look_servo;
pub mod prediction_ledger;
pub mod reader_scorecard;
pub mod card_stack;
pub mod causal_dag;
pub mod classic_ml;
pub mod combat_round;
pub mod conformal_drift;
#[path = "../../../MaelstromNavigation/rust/core_costmap.rs"]
pub mod costmap;
#[path = "../../../MaelstromNavigation/rust/core_costmap_kinematics.rs"]
pub mod costmap_kinematics;
pub mod data_hub;
pub mod data_service;
pub mod decision_record;
pub mod delta_vision;
pub mod differential_lineage;
pub mod digital_twin;
pub mod dispatch_supervisor;
pub mod durable_scheduler;
pub mod engine_profiler;
pub mod entity_codex;
pub mod epigenetic_traits;
pub mod executive_state;
pub mod external_prior;
pub mod focus_mux;
pub mod folio;
pub mod frame_sensors;
pub mod function_conditions;
pub mod game_card;
pub mod gameplay_pause_clock;
pub mod gamer_cognition;
pub mod goap;
pub mod hardware_profile;
pub mod hypothesis_ledger;
pub mod intelligence_ladder;
#[cfg(feature = "std")]
pub mod ipc_bus;
pub mod kinematics;
pub mod knowledge_index;
pub mod knowledge_tables;
pub mod ladder_logic;
pub mod locomotion_streamer;
pub mod logical_contract;
pub mod maelstrom_vm;
pub mod markov_troubleshooter;
pub mod memory_plane;
pub mod memory_reader;
pub mod metabolic_refinery;
pub mod mimicry;
pub mod mission;
pub mod module_registries;
pub mod mpck;
pub mod mpck_si_bridge;
pub mod multi_radix_frame;
pub mod multiview_agreement;
pub mod native_lexicon;
pub mod negative_contracts;
pub mod normalized_interaction;
pub mod onboard_packet;
pub mod ontology;
pub mod operation_envelope;
#[cfg(feature = "std")]
pub mod pack_store;
pub mod permission_floor;
pub mod plc_watchdog_supervisor;
pub mod policy_tables;
pub mod predictive_rollout;
pub mod primitives;
pub mod privacy_gate;
pub mod recording_env;
pub mod replay_scorecard;
pub mod repro_bundle;
pub mod routine_graph;
pub mod rung_library;
pub mod rubric_frame;
pub mod safety_veto;
pub mod scan_machine;
pub mod signal_cv;
pub mod skeleton_autofill;
pub mod skeleton_coverage;
pub mod skeleton_ladder;
#[path = "../../../MaelstromNavigation/rust/core_spatial_index.rs"]
pub mod spatial_index;
#[path = "../../../MaelstromNavigation/rust/core_spline_path.rs"]
pub mod spline_path;
pub mod state_hash;
#[path = "../../../MaelstromNavigation/rust/core_steering.rs"]
pub mod steering;
pub mod subsystem;
pub mod tag_db;
pub mod ternary_hdc;
pub mod trace_context;
pub mod trajectory_streamer;
pub mod ui_transaction;
pub mod universal_goal;
pub mod memory_carry;
pub mod screen_carry;
pub mod universal_name;
pub mod viewport_grid;
pub mod virtual_patch;
pub mod vlm_som_compositor;
pub mod wasd_modulator;
#[path = "../../../MaelstromNavigation/rust/core_waypoint_feedback.rs"]
pub mod waypoint_feedback;
pub mod windowed_watchdog;

pub use adapter_manifest::{
    AdapterManifest, FailedSlotObservation, FunctionBinding, ManifestError, SensorBinding,
    SkeletonSlotState,
};
pub use costmap_kinematics::{
    CostmapKinematicConfig, CostmapKinematicPlanner, KinematicLimits, KinematicTrajectory,
    TrajectoryEvaluation,
};
pub use decision_record::{
    CandidateActionFeatures, CounterfactualReplayDiff, DecisionOutcomeRecord, DecisionRecord,
    EvidenceChain, FeatureValue, OutcomeLabel,
};
pub use dispatch_supervisor::{
    DispatchSnapshot, DispatchState, DispatchSupervisor, OperatingMode, PauseTrigger,
};
pub use knowledge_index::{
    KnowledgeEntityRecord, KnowledgeRelationshipRecord, KnowledgeRevisionIndex,
};
pub use locomotion_streamer::{LocomotionKey, LocomotionPhase, LocomotionStep, LocomotionStreamer};
pub use mimicry::{
    BindingDiscoveryEngine, BindingRollbackReport, BindingStatus, BindingTrigger,
    ControlBindingProfile, DiscoveredBindingCandidate, GenericAutoCardSynthesizer,
    GenericDemoSample, GenericDemonstrationTrace, ObservationSnapshot, VersionedBindingRegistry,
};
pub use normalized_interaction::{
    InteractionError, InteractionViewport, MotionProfile, NormalizedInteractionScaler,
};
pub use primitives::{
    EventBuffer, InteractFilter, InteractPhase, InteractPrimitive, ObservePredicate, PathTarget,
    PrimitiveCommand, SoftPathTo,
};
pub use routine_graph::{
    RoutineBinding, RoutineDecision, RoutineEdge, RoutineError, RoutineGraph, RoutineNode,
    RoutineObservation, RoutineReceipt, RoutineRunner,
};
pub use rubric_frame::TickRubricFrame;
pub use safety_veto::{SafetyVetoFilter, SafetyVetoOutcome, SafetyVetoReason, SafetyVetoStats};
pub use spline_path::{
    path_length, plan_corridor_speed_profile, plan_speed_profile, smooth_polyline,
    CorridorWaypoint, SpeedProfileSample,
};
pub use trajectory_streamer::{MotionIntent, StreamStep, StreamerPhase, TrajectoryStreamer};
pub use viewport_grid::{
    GridPane3x3, NormalizedPoint, NormalizedRect, ViewFidelity, ViewportScaler,
};

/// School theme determining card frame styling, syntax accents, and IDE filtering.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum AutomationSchool {
    Combat,      // Fire/Storm: Duel circle detection, card selection, pass/flee
    Navigation,  // Balance: Waypoint pathing, realm hopping, teleport marks
    Economy,     // Myth/Death: Bazaar sniping, quick-selling, gardening
    Maintenance, // Life/Ice: Potion refill, pet snack minigames, anti-AFK
    MetaLogic,   // Astral (Sun/Star/Moon): Loops, vision branches, nested Sub-Decks
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub enum ExecutionMode {
    OneShot,                             // Fires immediately on click/hotkey and exits
    SequentialStep,                      // Runs inside a Deck queue; yields CardResult
    ContinuousAura { interval_ms: u64 }, // Passive background watcher (e.g. popup dismissal)
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub enum FailPolicy {
    Retry { max_attempts: u8, backoff_ms: u64 },
    SkipCard,
    AbortDeck,
    JumpToSlot(usize),
    JumpToRelative(i32),
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CardEnchantment {
    pub repeat_count: u32,
    pub pre_delay_ms: u64,
    pub post_delay_ms: u64,
    pub jitter_px: u32,
    pub confidence_threshold: Option<f32>,
    pub on_fail: FailPolicy,
}

impl Default for CardEnchantment {
    fn default() -> Self {
        Self {
            repeat_count: 1,
            pre_delay_ms: 0,
            post_delay_ms: 0,
            jitter_px: 0,
            confidence_threshold: None,
            on_fail: FailPolicy::AbortDeck,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub enum InputEvent {
    MouseMove { x: i32, y: i32 },
    MouseDown { button: u8 },
    MouseUp { button: u8 },
    MouseClick { x: i32, y: i32, button: u8 },
    KeyDown { key_code: u32 },
    KeyUp { key_code: u32 },
    KeyPress { key_code: u32 },
    Sleep { duration_ms: u64 },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub enum CardPayload {
    InputSequence(Vec<InputEvent>),
    VisionWait {
        template_id: String,
        confidence: f32,
        timeout_ms: u64,
        click_on_match: bool,
    },
    RegionCheck {
        region: (u32, u32, u32, u32),
        expected_pattern: String,
    },
    SubDeck {
        deck_id: Uuid,
    },
    LegacyExternal {
        command: String,
        args: Vec<String>,
        timeout_ms: u64,
    },
    /// MCP tool call representing a programmable macro action/query dispatched
    /// to the client translator or game observation engine.
    McpFunction {
        tool_name: String,
        arguments_json: String,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct MacroCard {
    pub id: Uuid,
    pub name: String,
    pub school: AutomationSchool,
    pub pip_cost: u8,
    pub description: String,
    pub mode: ExecutionMode,
    pub payload: CardPayload,
    pub default_enchantment: CardEnchantment,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Deck {
    pub id: Uuid,
    pub name: String,
    pub description: String,
    pub cards: Vec<MacroCard>,
    pub loop_count: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Intent {
    pub id: Uuid,
    pub card_id: Uuid,
    pub name: String,
    pub target_description: String,
    pub required_confidence: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CombatTelemetry {
    pub current_hp: i32,
    pub max_hp: i32,
    pub pips: i32,
    pub power_pips: i32,
    pub shadow_pips: i32,
    pub battle_slot: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PlayerPose {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub yaw: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ObservationFrame {
    pub version: u16,
    pub timestamp_ms: u64,
    pub in_combat: bool,
    pub combat: Option<CombatTelemetry>,
    pub pose: Option<PlayerPose>,
    pub raw_features: Vec<f32>,
}

impl Default for ObservationFrame {
    fn default() -> Self {
        Self {
            version: 1,
            timestamp_ms: 0,
            in_combat: false,
            combat: None,
            pose: None,
            raw_features: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum ControlAction {
    CastCard { card_id: Uuid },
    PassTurn,
    FleeCombat,
    MoveTo { x: f32, y: f32, z: f32 },
    Interact,
    NoOp,
}

pub trait PolicyController: Send + Sync {
    fn propose(&mut self, intent: &Intent, obs: &ObservationFrame) -> (ControlAction, f32);
    fn on_outcome(&mut self, intent: &Intent, succeeded: bool);
}

pub struct Arbiter {
    pub confidence_threshold: f32,
}

impl Arbiter {
    pub fn new(threshold: f32) -> Self {
        Self {
            confidence_threshold: threshold,
        }
    }

    pub fn decide(
        &self,
        proposed_action: ControlAction,
        model_confidence: f32,
        required_confidence: f32,
    ) -> ArbiterDecision {
        let effective_req = required_confidence.max(self.confidence_threshold);
        if model_confidence >= effective_req {
            ArbiterDecision::DispatchReflex(proposed_action)
        } else {
            ArbiterDecision::TriggerFallback {
                reason: ArbiterFallbackReason::ConfidenceTooLow {
                    score: model_confidence,
                    required: effective_req,
                },
            }
        }
    }
}

#[derive(Debug, PartialEq)]
pub enum ArbiterFallbackReason {
    ConfidenceTooLow { score: f32, required: f32 },
    SafetyBoundaryTripped(String),
}

#[derive(Debug, PartialEq)]
pub enum ArbiterDecision {
    DispatchReflex(ControlAction),
    TriggerFallback { reason: ArbiterFallbackReason },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_arbiter_reflex_accepts_above_threshold() {
        let arb = Arbiter::new(0.85);
        let dec = arb.decide(ControlAction::PassTurn, 0.90, 0.80);
        assert_eq!(
            dec,
            ArbiterDecision::DispatchReflex(ControlAction::PassTurn)
        );
    }

    #[test]
    fn test_arbiter_fallback_trips_below_threshold() {
        let arb = Arbiter::new(0.85);
        let dec = arb.decide(ControlAction::PassTurn, 0.80, 0.70);
        match dec {
            ArbiterDecision::TriggerFallback { reason } => match reason {
                ArbiterFallbackReason::ConfidenceTooLow { score, required } => {
                    assert_eq!(score, 0.80);
                    assert_eq!(required, 0.85);
                }
                _ => panic!("wrong fallback reason"),
            },
            _ => panic!("expected fallback"),
        }
    }

    #[test]
    fn test_card_serialization_roundtrip() {
        let card = MacroCard {
            id: Uuid::new_v4(),
            name: "Bazaar Snipe".into(),
            school: AutomationSchool::Economy,
            pip_cost: 0,
            description: "Test".into(),
            mode: ExecutionMode::SequentialStep,
            payload: CardPayload::McpFunction {
                tool_name: "inspect_client_state".into(),
                arguments_json: "{}".into(),
            },
            default_enchantment: CardEnchantment::default(),
        };

        let json = serde_json::to_string(&card).expect("serialize");
        let deserialized: MacroCard = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(card.name, deserialized.name);
        assert_eq!(card.payload, deserialized.payload);
    }
}
