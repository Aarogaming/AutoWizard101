//! `maelstrom-w101`: Wizard101-specific domain modules (quest, fishing, minigame, combat
//! evaluation, deck encoding, combat geometry, audio cues, and the canonical behavior tree)
//! built on `maelstrom-core`'s generic, game-neutral engines. Generic engines (GOAP,
//! behavior tree primitives, costmap, kinematics, spatial index, predictive rollout,
//! ontology, capability tokens, mission) stay in `maelstrom-core`; this crate holds only the
//! Wizard101 knowledge and wiring on top of them (the G8 core/domain split).

#![cfg_attr(not(feature = "std"), no_std)]

extern crate alloc;

pub mod audio_cue;
pub mod behavior_tree_w101;
pub mod combat_coach;
pub mod combat_geometry;
pub mod combat_turn_evaluator;
#[cfg(feature = "deck_codec")]
pub mod deck_encoder;
pub mod fishing_domain;
pub mod minigame_domain;
pub mod quest_domain;
pub mod quest_interpreter;
