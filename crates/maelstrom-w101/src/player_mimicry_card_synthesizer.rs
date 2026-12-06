//! `player_mimicry_card_synthesizer`: Wizard101 adapter over `maelstrom_core::mimicry`.
//!
//! Bridges `VisualReflexInput` to game-agnostic `ObservationSnapshot`s, delegates
//! recording, replay, and primitive decomposition to `GenericDemonstrationTrace`
//! and `GenericAutoCardSynthesizer`, and maps primitives to `SpellbookCard`s.

use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "w101.mimicry.synthesize-cards",
        inputs: &["demonstration-trace", "visual-reflex"],
        outputs: &["job-cards", "replay-schedule"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

use alloc::string::ToString;
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

use maelstrom_core::mimicry::{
    GenericAutoCardSynthesizer, GenericDemonstrationTrace, ObservationSnapshot,
};
use maelstrom_core::primitives::PrimitiveCommand;
use maelstrom_core::steering::Pose2D;
use maelstrom_core::InputEvent;

use crate::autonomous_game_engine::VisualReflexInput;
use crate::spellbook_controller_schema::{CardSchool, SpellbookCard, SpellbookFolio};

/// Converts a W101 `VisualReflexInput` + pose/zone into a game-agnostic `ObservationSnapshot`.
pub fn to_observation_snapshot(
    timestamp_ms: f64,
    visual: &VisualReflexInput,
    pose: Option<Pose2D>,
    zone: &str,
) -> ObservationSnapshot {
    ObservationSnapshot {
        timestamp_ms,
        pose,
        prompt_text: visual.prompt_text.as_ref().map(|b| b.as_str().to_string()),
        in_combat: visual.in_combat,
        is_loading: visual.is_loading,
        health_ratio: visual.health_ratio,
        mana_ratio: visual.mana_ratio,
        zone: zone.to_string(),
    }
}

/// W101 demonstration trace backed by `maelstrom_core::mimicry::GenericDemonstrationTrace`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DemonstrationTrace {
    pub inner: GenericDemonstrationTrace,
}

impl DemonstrationTrace {
    pub fn new(session_name: &str) -> Self {
        Self {
            inner: GenericDemonstrationTrace::new(session_name),
        }
    }

    pub fn record(
        &mut self,
        timestamp_ms: f64,
        event: InputEvent,
        visual: VisualReflexInput,
        pose: Option<Pose2D>,
        zone: &str,
    ) {
        let obs = to_observation_snapshot(timestamp_ms, &visual, pose, zone);
        self.inner.record(timestamp_ms, event, obs);
    }

    pub fn replay_schedule(&self, start_ms: f64) -> Vec<(f64, InputEvent)> {
        self.inner.replay_schedule(start_ms)
    }

    pub fn session_name(&self) -> &str {
        &self.inner.session_name
    }
}

/// Automatically decomposes a W101 `DemonstrationTrace` into `PrimitiveCommand`s
/// and prebuilt `SpellbookCard`s.
pub struct AutoCardSynthesizer;

impl AutoCardSynthesizer {
    pub fn decompose_to_primitives(trace: &DemonstrationTrace) -> Vec<PrimitiveCommand> {
        GenericAutoCardSynthesizer::decompose_to_primitives(&trace.inner)
    }

    pub fn synthesize_cards(trace: &DemonstrationTrace) -> Vec<SpellbookCard> {
        let primitives = Self::decompose_to_primitives(trace);
        primitives
            .into_iter()
            .enumerate()
            .map(|(idx, prim)| {
                let (title, school) = match &prim {
                    PrimitiveCommand::SoftPath(_) => (
                        alloc::format!("{} Path #{}", trace.session_name(), idx + 1),
                        CardSchool::Balance,
                    ),
                    PrimitiveCommand::Interact(_) => (
                        alloc::format!("{} Interact #{}", trace.session_name(), idx + 1),
                        CardSchool::Myth,
                    ),
                    _ => (
                        alloc::format!("{} Step #{}", trace.session_name(), idx + 1),
                        CardSchool::Sun,
                    ),
                };
                SpellbookCard::new(
                    alloc::format!("auto_card_{}", idx + 1),
                    &title,
                    0,
                    100,
                    school,
                )
            })
            .collect()
    }

    /// Synthesizes cards from `trace` and registers them directly into `folio`.
    pub fn populate_folio(trace: &DemonstrationTrace, folio: &mut SpellbookFolio) -> usize {
        let cards = Self::synthesize_cards(trace);
        let count = cards.len();
        for card in cards {
            folio.cards.push(card);
        }
        count
    }

    /// Compiles a `DecomposedIntentPlan` directly into playable `SpellbookCard`s in `folio`.
    pub fn populate_folio_from_intent(
        plan: &crate::intent_decomposer::DecomposedIntentPlan,
        folio: &mut SpellbookFolio,
    ) -> usize {
        let count = plan.commands.len();
        for (idx, prim) in plan.commands.iter().enumerate() {
            let (title, school) = match prim {
                PrimitiveCommand::SoftPath(_) => (
                    alloc::format!("Intent Path #{}", idx + 1),
                    CardSchool::Balance,
                ),
                PrimitiveCommand::Interact(_) => (
                    alloc::format!("Intent Interact #{}", idx + 1),
                    CardSchool::Myth,
                ),
                PrimitiveCommand::RunCard(name) => (name.clone(), CardSchool::Fire),
                _ => (alloc::format!("Intent Step #{}", idx + 1), CardSchool::Sun),
            };
            folio.cards.push(SpellbookCard::new(
                alloc::format!("intent_card_{}", idx + 1),
                &title,
                0,
                100,
                school,
            ));
        }
        count
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use maelstrom_core::primitives::{InteractFilter, PathTarget};

    #[test]
    fn test_record_replay_preserves_relative_timing_and_placement() {
        let mut trace = DemonstrationTrace::new("UnicornHarvest");
        let v = VisualReflexInput::new(false, false, true, Some(1.0), Some(1.0));

        trace.record(
            1000.0,
            InputEvent::KeyDown { key_code: 0x57 },
            v,
            None,
            "Unicorn Way",
        );
        trace.record(
            1450.0,
            InputEvent::KeyUp { key_code: 0x57 },
            v,
            None,
            "Unicorn Way",
        );

        let sched = trace.replay_schedule(5000.0);
        assert_eq!(sched.len(), 2);
        assert_eq!(sched[0].0, 5000.0);
        assert_eq!(sched[1].0, 5450.0);
    }

    #[test]
    fn test_auto_card_synthesizer_decomposes_trace_into_primitives_and_cards() {
        let mut trace = DemonstrationTrace::new("LotusRun");
        let v_walk = VisualReflexInput::new(false, false, true, Some(1.0), Some(1.0));
        let v_prompt = v_walk.with_prompt_text("Black Lotus");

        trace.record(
            100.0,
            InputEvent::KeyDown { key_code: 0x57 },
            v_walk,
            Some(Pose2D {
                x: 0.0,
                y: 0.0,
                yaw_rad: 0.0,
            }),
            "Unicorn Way",
        );
        trace.record(
            600.0,
            InputEvent::KeyUp { key_code: 0x57 },
            v_walk,
            Some(Pose2D {
                x: 15.0,
                y: 8.0,
                yaw_rad: 0.0,
            }),
            "Unicorn Way",
        );
        trace.record(
            700.0,
            InputEvent::KeyDown { key_code: 0x58 },
            v_prompt,
            Some(Pose2D {
                x: 15.0,
                y: 8.0,
                yaw_rad: 0.0,
            }),
            "Unicorn Way",
        );

        let prims = AutoCardSynthesizer::decompose_to_primitives(&trace);
        assert_eq!(prims.len(), 2);
        assert!(
            matches!(prims[0], PrimitiveCommand::SoftPath(PathTarget::Coord { x, y, .. }) if x == 15.0 && y == 8.0)
        );
        assert!(matches!(
            prims[1],
            PrimitiveCommand::Interact(InteractFilter::Contains(_))
        ));

        let cards = AutoCardSynthesizer::synthesize_cards(&trace);
        assert_eq!(cards.len(), 2);
        assert!(cards[0].title.contains("Path #1"));
        assert!(cards[1].title.contains("Interact #2"));
    }
}
