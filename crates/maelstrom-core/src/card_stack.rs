#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! `card_stack`: MtG-style LIFO `StackResolver`, `#[repr(C)]` `ActionCardHeader`, relative
//! `16×16` `PatchAnchor` legality, and Poka-Yoke postcondition fizzle checks (`PROP-PLC-01`,
//! `PROP-INTENT-01`, `PROP-SAFETY-REV-01`).
//!
//! # Architecture & Safety Invariants
//! 1. **Durable `GoalIntent` vs. Ephemeral Execution Stack (`PROP-INTENT-01`):**
//!    [`GoalIntent`] outlives transient interrupts and stack flushes. Cards on [`StackResolver`]
//!    are ephemeral steps toward that goal, never authoritative state owners.
//! 2. **Three Timing Speeds (`Sorcery` / `Instant` / `StateBasedAction`):**
//!    - [`CardSpeed::Sorcery`]: Legal *only* when the LIFO stack is empty (`0` in-flight items).
//!    - [`CardSpeed::Instant`]: Preempts in-flight cards via LIFO push (up to [`MAX_STACK_DEPTH`])
//!      to dismiss popups, dodge hazards, or drink emergency potions.
//!    - [`CardSpeed::StateBasedAction`]: Zero-tick safety preemption (`F12` hard-stop,
//!      `GameInputLease` revocation, focus loss) that immediately flushes all queued stack items
//!      while preserving [`GoalIntent`] for post-recovery re-planning.
//! 3. **Trap-1 Defense (Patch-Signature Anchoring, Zero Raw Desktop Coordinates):**
//!    Every spatial card binds to a [`PatchAnchor`] (`64×64` logical grid cell + `u64` local
//!    patch hash + `Q0.16` intra-patch normalized offset) rather than brittle `(x, y)` pixels.
//! 4. **Poka-Yoke Load Gate & MtG Fizzle Semantics:**
//!    Cards with `watchdog_ms == 0` or `postcondition_patch_mask == 0` fail closed at load time
//!    ([`CardValidationError`]). When an [`CardSpeed::Instant`] resolves and control returns to
//!    an interrupted [`CardSpeed::Sorcery`] card beneath it, [`StackResolver`] re-evaluates its
//!    `RO` precondition mask and [`PatchAnchor`] signature: if invalidated, the card **fizzles**
//!    cleanly ([`StackStepOutcome::FizzledPreconditionInvalidated`]) instead of clicking blindly.

use crate::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[crate::data_service::CallSpec {
        capability: "core.cards.stack-resolve",
        inputs: &["action-cards", "pip-budget"],
        outputs: &["resolution", "fizzle-verdict"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

use alloc::string::String;
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

use crate::multi_radix_frame::GRID_SIDE;

/// Maximum bounded depth (`16`) of the LIFO [`StackResolver`] to prevent unbounded recursion.
pub const MAX_STACK_DEPTH: usize = 16;

/// Neutral `Q0.16` center offset (`32,768 / 65,535 ≈ 0.5`) inside a `16×16` logical patch.
pub const PATCH_CENTER_Q16: u16 = 32_768;

/// Default maximum Hamming distance (`6` of `64` bits) tolerated when matching a [`PatchAnchor`].
pub const DEFAULT_PATCH_HAMMING_TOLERANCE: u32 = 6;

/// Execution timing speed governing when a card may enter [`StackResolver`] (`PROP-INTENT-01`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[repr(u8)]
pub enum CardSpeed {
    /// Standard progression/combo step; legal only when the stack is empty.
    Sorcery = 0,
    /// Preemptive interrupt (popup dismiss, dodge, heal) pushed onto a non-empty LIFO stack.
    Instant = 1,
    /// Zero-tick safety flush (`F12`, lease loss, focus loss) clearing all queued stack cards.
    StateBasedAction = 2,
}

impl CardSpeed {
    /// Decodes a raw `u8` wire discriminant into [`CardSpeed`], failing closed to `Sorcery`.
    #[must_use]
    pub const fn from_u8(raw: u8) -> Option<Self> {
        match raw {
            0 => Some(Self::Sorcery),
            1 => Some(Self::Instant),
            2 => Some(Self::StateBasedAction),
            _ => None,
        }
    }
}

/// Reversibility tier (`PROP-SAFETY-REV-01`) gating destructive UI actions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[repr(u8)]
pub enum CardReversibility {
    /// Safe/idempotent camera, hover, or cancel action (`0`).
    Reversible = 0,
    /// Consumes mana, gold, cooldown, or inventory slot (`1`).
    Costly = 1,
    /// Destructive action (delete character, drop locked item, quit); requires explicit confirmation (`2`).
    Irreversible = 2,
}

impl CardReversibility {
    /// Decodes a raw `u8` wire discriminant into [`CardReversibility`].
    #[must_use]
    pub const fn from_u8(raw: u8) -> Option<Self> {
        match raw {
            0 => Some(Self::Reversible),
            1 => Some(Self::Costly),
            2 => Some(Self::Irreversible),
            _ => None,
        }
    }
}

/// Relative `16×16` patch signature + intra-patch `Q0.16` offset replacing raw `(x, y)` pixels.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PatchAnchor {
    /// Expected `64`-bit perceptual/edge signature of the target `16×16` patch cluster.
    pub expected_patch_hash: u64,
    /// Maximum allowed Hamming distance (`count_ones` of XOR) against `expected_patch_hash`.
    pub hash_hamming_tolerance: u32,
    /// Normalized intra-patch X offset (`0..=65535`, `32768` = patch center).
    pub local_offset_x_q16: u16,
    /// Normalized intra-patch Y offset (`0..=65535`, `32768` = patch center).
    pub local_offset_y_q16: u16,
    /// Logical column (`0..64`) in [`crate::multi_radix_frame::MultiRadixStateFrame`].
    pub patch_gx: u8,
    /// Logical row (`0..64`) in [`crate::multi_radix_frame::MultiRadixStateFrame`].
    pub patch_gy: u8,
    /// Reserved alignment padding (`0`).
    pub reserved: [u8; 2],
}

impl PatchAnchor {
    /// Creates a center-targeted [`PatchAnchor`] at logical cell `(patch_gx, patch_gy)`.
    #[must_use]
    pub const fn centered(patch_gx: u8, patch_gy: u8, expected_patch_hash: u64) -> Self {
        Self {
            expected_patch_hash,
            hash_hamming_tolerance: DEFAULT_PATCH_HAMMING_TOLERANCE,
            local_offset_x_q16: PATCH_CENTER_Q16,
            local_offset_y_q16: PATCH_CENTER_Q16,
            patch_gx,
            patch_gy,
            reserved: [0; 2],
        }
    }

    /// hot_path
    ///
    /// Returns `true` when `observed_hash` matches `expected_patch_hash` within `hash_hamming_tolerance`.
    #[inline]
    #[must_use]
    pub const fn matches_signature(&self, observed_hash: u64) -> bool {
        let dist = (self.expected_patch_hash ^ observed_hash).count_ones();
        dist <= self.hash_hamming_tolerance
    }
}

/// Fixed-layout `#[repr(C)]` header describing a bounded, verifiable `ActionCard`.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActionCardHeader {
    /// Stable FNV-1a / deterministic 64-bit identifier of the card definition.
    pub card_id_hash: u64,
    /// Bitmask selecting which `RO` truth summary bits this card inspects before dispatch.
    pub ro_precondition_mask: u64,
    /// Expected bit pattern under `ro_precondition_mask` (`(ro_bits & mask) == expected`).
    pub ro_precondition_expected: u64,
    /// Mandatory non-zero bitmask of patch clusters / facts that *must* flip after actuation.
    pub postcondition_patch_mask: u64,
    /// Execution resource/pip cost in milliseconds deducted from the per-cycle budget.
    pub pip_cost_ms: u32,
    /// Mandatory proper-time watchdog timeout (`> 0` for `Sorcery` and `Instant`).
    pub watchdog_ms: u32,
    /// [`CardSpeed`] discriminant (`0 = Sorcery`, `1 = Instant`, `2 = StateBasedAction`).
    pub speed: u8,
    /// [`CardReversibility`] discriminant (`0 = Reversible`, `1 = Costly`, `2 = Irreversible`).
    pub reversibility: u8,
    /// Explicit alignment padding (`0`).
    pub reserved: [u8; 6],
}

/// Human-inspectable card specification pairing [`ActionCardHeader`] with its [`PatchAnchor`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActionCardSpec {
    /// Stable symbolic card ID (e.g., `"ui.confirm_craft"`, `"popup.dismiss_disconnect"`).
    pub card_id: String,
    /// Semantic intent verb resolved through [`crate::operation_envelope::FunctionRequestRouter`].
    pub intent: String,
    /// Fixed-shape `#[repr(C)]` budget, legality, and postcondition header.
    pub header: ActionCardHeader,
    /// Optional spatial [`PatchAnchor`] for UI/viewport interactions (`None` for pure key-chord intents).
    pub anchor: Option<PatchAnchor>,
}

/// Poka-Yoke card validation error returned at load/registration time (`PROP-INTENT-01`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum CardValidationError {
    /// Card ID or semantic intent string was empty.
    EmptyIdentifier,
    /// Unknown `speed` discriminant in [`ActionCardHeader`].
    InvalidSpeed(u8),
    /// Unknown `reversibility` discriminant in [`ActionCardHeader`].
    InvalidReversibility(u8),
    /// `Sorcery`/`Instant` card omitted a proper-time `watchdog_ms` (`0`).
    MissingWatchdogBudget,
    /// `Sorcery`/`Instant` card omitted a mandatory `postcondition_patch_mask` (`0`).
    MissingPostconditionMask,
    /// [`PatchAnchor`] coordinates exceeded the `64×64` [`GRID_SIDE`] canvas.
    AnchorOutOfBounds {
        /// Invalid column index.
        gx: u8,
        /// Invalid row index.
        gy: u8,
    },
}

impl ActionCardSpec {
    /// Enforces Poka-Yoke load-time invariants so unverified/unbounded cards never enter a deck.
    pub fn validate(&self) -> Result<(), CardValidationError> {
        if self.card_id.trim().is_empty() || self.intent.trim().is_empty() {
            return Err(CardValidationError::EmptyIdentifier);
        }
        let Some(speed) = CardSpeed::from_u8(self.header.speed) else {
            return Err(CardValidationError::InvalidSpeed(self.header.speed));
        };
        if CardReversibility::from_u8(self.header.reversibility).is_none() {
            return Err(CardValidationError::InvalidReversibility(
                self.header.reversibility,
            ));
        }
        if speed != CardSpeed::StateBasedAction {
            if self.header.watchdog_ms == 0 {
                return Err(CardValidationError::MissingWatchdogBudget);
            }
            if self.header.postcondition_patch_mask == 0 {
                return Err(CardValidationError::MissingPostconditionMask);
            }
        }
        if let Some(anchor) = &self.anchor {
            if usize::from(anchor.patch_gx) >= GRID_SIDE
                || usize::from(anchor.patch_gy) >= GRID_SIDE
            {
                return Err(CardValidationError::AnchorOutOfBounds {
                    gx: anchor.patch_gx,
                    gy: anchor.patch_gy,
                });
            }
        }
        Ok(())
    }
}

/// Durable high-level objective that survives [`CardSpeed::Instant`] interrupts and stack flushes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GoalIntent {
    /// Stable goal identifier (e.g., `"goal.refill_potions"`).
    pub goal_id: String,
    /// Required target `RO` truth bitmask for goal completion.
    pub target_ro_mask: u64,
    /// Expected `RO` truth bit values when the goal is satisfied.
    pub target_ro_expected: u64,
    /// Number of times this goal has survived an interrupt or fizzle and requested re-planning.
    pub replan_count: u32,
}

impl GoalIntent {
    /// Returns `true` when `ro_truth_bits` satisfies this durable goal's target mask.
    #[must_use]
    pub const fn is_satisfied(&self, ro_truth_bits: u64) -> bool {
        (ro_truth_bits & self.target_ro_mask) == self.target_ro_expected
    }
}

/// Runtime state of a single card sitting on the LIFO [`StackResolver`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActiveStackEntry {
    /// Validated card specification.
    pub spec: ActionCardSpec,
    /// Whether the card's actuation request has been emitted and is awaiting postcondition delta.
    pub dispatched: bool,
    /// Accumulated simulation proper-time (`ms`) spent waiting for `postcondition_patch_mask`.
    pub elapsed_proper_ms: u32,
}

/// Errors returned when pushing a card onto [`StackResolver`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum StackPushError {
    /// Card failed Poka-Yoke load validation.
    InvalidCard(CardValidationError),
    /// A [`CardSpeed::Sorcery`] card was pushed while the stack was non-empty.
    SorceryRequiresEmptyStack {
        /// Current number of cards on the stack.
        current_depth: usize,
    },
    /// Pushing would exceed [`MAX_STACK_DEPTH`].
    StackOverflow {
        /// Maximum supported LIFO depth.
        max_depth: usize,
    },
    /// Insufficient remaining mana/pip budget (`ms`) for `pip_cost_ms`.
    InsufficientPipBudget {
        /// Card's required `pip_cost_ms`.
        required_ms: u32,
        /// Remaining budget on the resolver.
        available_ms: u32,
    },
    /// Card is [`CardReversibility::Irreversible`] and `human_confirmed` was `false`.
    IrreversibleConfirmationRequired {
        /// Blocked card ID.
        card_id: String,
    },
}

/// Observation snapshot supplied to [`StackResolver::step_top`] on each deterministic scan tick.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct StackObservation {
    /// Current `RO` truth bitmask summary from sensors and lease state.
    pub ro_truth_bits: u64,
    /// Observed `64`-bit signature at the top card's [`PatchAnchor`] (`0` if unanchored).
    pub observed_anchor_hash: u64,
    /// Bitmask of patch clusters / facts that flipped since the card dispatched.
    pub postcondition_delta_mask: u64,
    /// Elapsed proper-time (`ms`, `0` while paused on loading screens) since previous tick.
    pub delta_proper_ms: u32,
    /// Whether an explicit human confirmation token is active for `Irreversible` cards.
    pub human_confirmed: bool,
}

/// Deterministic outcome of one [`StackResolver::step_top`] evaluation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum StackStepOutcome {
    /// Stack has no cards; reports whether the durable [`GoalIntent`] is already satisfied.
    Idle {
        /// `true` if an active [`GoalIntent`] is satisfied by `ro_truth_bits`.
        goal_satisfied: bool,
    },
    /// A [`CardSpeed::StateBasedAction`] flushed `flushed_count` queued cards; [`GoalIntent`] survives.
    FlushedByStateBasedAction {
        /// Triggering state-based action ID.
        trigger_card_id: String,
        /// Number of in-flight cards removed from the stack.
        flushed_count: usize,
        /// Surviving durable goal ID, if set (`replan_count` incremented).
        surviving_goal_id: Option<String>,
    },
    /// Top card passed RO preconditions and [`PatchAnchor`] check and is now dispatched.
    ReadyToActuate {
        /// Dispatched card ID.
        card_id: String,
        /// Semantic intent verb to route.
        intent: String,
    },
    /// Top card was already dispatched and is still within `watchdog_ms` awaiting its postcondition.
    WaitingPostcondition {
        /// In-flight card ID.
        card_id: String,
        /// Accumulated proper-time (`ms`) waited so far.
        elapsed_proper_ms: u32,
        /// Card's `watchdog_ms` ceiling.
        watchdog_ms: u32,
    },
    /// Top card's `postcondition_patch_mask` flipped within `watchdog_ms`; popped as verified.
    ResolvedVerified {
        /// Completed card ID.
        card_id: String,
        /// Proper-time (`ms`) taken to observe the postcondition flip.
        elapsed_proper_ms: u32,
    },
    /// Top card's RO precondition or [`PatchAnchor`] was invalidated (e.g., after an `Instant` interrupt);
    /// popped cleanly without actuating.
    FizzledPreconditionInvalidated {
        /// Fizzled card ID.
        card_id: String,
        /// Reason (`"ro_precondition_mismatch"` or `"patch_anchor_signature_mismatch"`).
        reason: String,
    },
    /// Top card exceeded `watchdog_ms` without flipping `postcondition_patch_mask`; popped as fizzled
    /// so event-gated `Utility::Diagnose` or fallback recovery can inspect the stall.
    FizzledPostconditionTimeout {
        /// Timed-out card ID.
        card_id: String,
        /// Elapsed proper-time (`ms`) at timeout.
        elapsed_proper_ms: u32,
    },
}

/// MtG-style LIFO priority stack resolver with durable [`GoalIntent`] and fizzle verification.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StackResolver {
    goal: Option<GoalIntent>,
    stack: Vec<ActiveStackEntry>,
    pip_budget_ms: u32,
    max_pip_budget_ms: u32,
}

impl StackResolver {
    /// Creates a new [`StackResolver`] with `max_pip_budget_ms` per scan window.
    #[must_use]
    pub fn new(max_pip_budget_ms: u32) -> Self {
        Self {
            goal: None,
            stack: Vec::with_capacity(MAX_STACK_DEPTH),
            pip_budget_ms: max_pip_budget_ms,
            max_pip_budget_ms,
        }
    }

    /// Sets or replaces the durable [`GoalIntent`] without disturbing legal in-flight interrupts.
    pub fn set_goal(&mut self, goal: GoalIntent) {
        self.goal = Some(goal);
    }

    /// Borrows the current durable [`GoalIntent`], if any.
    #[must_use]
    pub fn goal(&self) -> Option<&GoalIntent> {
        self.goal.as_ref()
    }

    /// Current number of active cards on the LIFO stack.
    #[must_use]
    pub fn depth(&self) -> usize {
        self.stack.len()
    }

    /// Remaining mana/pip budget (`ms`) in the current window.
    #[must_use]
    pub const fn remaining_pip_budget_ms(&self) -> u32 {
        self.pip_budget_ms
    }

    /// Refills the mana/pip budget back to `max_pip_budget_ms` at the start of a new window.
    pub fn refill_pip_budget(&mut self) {
        self.pip_budget_ms = self.max_pip_budget_ms;
    }

    /// Pushes `card` onto the stack subject to Poka-Yoke validation, `Sorcery`/`Instant` timing,
    /// `Irreversible` confirmation gating, and `pip_cost_ms` budget checks.
    ///
    /// If `card` is [`CardSpeed::StateBasedAction`], it is placed at the top immediately with zero
    /// pip deduction so the very next [`Self::step_top`] flushes the stack deterministically.
    pub fn push_card(
        &mut self,
        card: ActionCardSpec,
        human_confirmed: bool,
    ) -> Result<usize, StackPushError> {
        card.validate().map_err(StackPushError::InvalidCard)?;
        let speed = CardSpeed::from_u8(card.header.speed).unwrap_or(CardSpeed::Sorcery);

        if speed == CardSpeed::StateBasedAction {
            self.stack.push(ActiveStackEntry {
                spec: card,
                dispatched: false,
                elapsed_proper_ms: 0,
            });
            return Ok(self.stack.len());
        }

        if speed == CardSpeed::Sorcery && !self.stack.is_empty() {
            return Err(StackPushError::SorceryRequiresEmptyStack {
                current_depth: self.stack.len(),
            });
        }
        if self.stack.len() >= MAX_STACK_DEPTH {
            return Err(StackPushError::StackOverflow {
                max_depth: MAX_STACK_DEPTH,
            });
        }
        if card.header.reversibility == CardReversibility::Irreversible as u8 && !human_confirmed {
            return Err(StackPushError::IrreversibleConfirmationRequired {
                card_id: card.card_id,
            });
        }
        if card.header.pip_cost_ms > self.pip_budget_ms {
            return Err(StackPushError::InsufficientPipBudget {
                required_ms: card.header.pip_cost_ms,
                available_ms: self.pip_budget_ms,
            });
        }

        self.pip_budget_ms -= card.header.pip_cost_ms;
        self.stack.push(ActiveStackEntry {
            spec: card,
            dispatched: false,
            elapsed_proper_ms: 0,
        });
        Ok(self.stack.len())
    }

    /// Evaluates or advances the top card of the LIFO stack against `obs`.
    pub fn step_top(&mut self, obs: StackObservation) -> StackStepOutcome {
        let Some(top_speed) = self
            .stack
            .last()
            .and_then(|e| CardSpeed::from_u8(e.spec.header.speed))
        else {
            let goal_satisfied = self
                .goal
                .as_ref()
                .is_some_and(|g| g.is_satisfied(obs.ro_truth_bits));
            return StackStepOutcome::Idle { goal_satisfied };
        };

        if top_speed == CardSpeed::StateBasedAction {
            let trigger_id = self.stack.pop().map(|e| e.spec.card_id).unwrap_or_default();
            let flushed_count = self.stack.len();
            self.stack.clear();
            let surviving_goal_id = self.goal.as_mut().map(|g| {
                g.replan_count = g.replan_count.saturating_add(1);
                g.goal_id.clone()
            });
            return StackStepOutcome::FlushedByStateBasedAction {
                trigger_card_id: trigger_id,
                flushed_count,
                surviving_goal_id,
            };
        }

        let Some(top) = self.stack.last_mut() else {
            return StackStepOutcome::Idle {
                goal_satisfied: false,
            };
        };

        if !top.dispatched {
            let hdr = &top.spec.header;
            if hdr.reversibility == CardReversibility::Irreversible as u8 && !obs.human_confirmed {
                let popped = self.stack.pop();
                let card_id = popped.map(|e| e.spec.card_id).unwrap_or_default();
                self.bump_goal_replan();
                return StackStepOutcome::FizzledPreconditionInvalidated {
                    card_id,
                    reason: String::from("irreversible_confirmation_revoked"),
                };
            }
            if (obs.ro_truth_bits & hdr.ro_precondition_mask) != hdr.ro_precondition_expected {
                let popped = self.stack.pop();
                let card_id = popped.map(|e| e.spec.card_id).unwrap_or_default();
                self.bump_goal_replan();
                return StackStepOutcome::FizzledPreconditionInvalidated {
                    card_id,
                    reason: String::from("ro_precondition_mismatch"),
                };
            }
            if let Some(anchor) = &top.spec.anchor {
                if !anchor.matches_signature(obs.observed_anchor_hash) {
                    let popped = self.stack.pop();
                    let card_id = popped.map(|e| e.spec.card_id).unwrap_or_default();
                    self.bump_goal_replan();
                    return StackStepOutcome::FizzledPreconditionInvalidated {
                        card_id,
                        reason: String::from("patch_anchor_signature_mismatch"),
                    };
                }
            }
            top.dispatched = true;
            return StackStepOutcome::ReadyToActuate {
                card_id: top.spec.card_id.clone(),
                intent: top.spec.intent.clone(),
            };
        }

        top.elapsed_proper_ms = top.elapsed_proper_ms.saturating_add(obs.delta_proper_ms);
        let mask = top.spec.header.postcondition_patch_mask;
        if (obs.postcondition_delta_mask & mask) != 0 {
            let elapsed = top.elapsed_proper_ms;
            let popped = self.stack.pop();
            let card_id = popped.map(|e| e.spec.card_id).unwrap_or_default();
            return StackStepOutcome::ResolvedVerified {
                card_id,
                elapsed_proper_ms: elapsed,
            };
        }

        if top.elapsed_proper_ms >= top.spec.header.watchdog_ms {
            let elapsed = top.elapsed_proper_ms;
            let popped = self.stack.pop();
            let card_id = popped.map(|e| e.spec.card_id).unwrap_or_default();
            self.bump_goal_replan();
            return StackStepOutcome::FizzledPostconditionTimeout {
                card_id,
                elapsed_proper_ms: elapsed,
            };
        }

        StackStepOutcome::WaitingPostcondition {
            card_id: top.spec.card_id.clone(),
            elapsed_proper_ms: top.elapsed_proper_ms,
            watchdog_ms: top.spec.header.watchdog_ms,
        }
    }

    fn bump_goal_replan(&mut self) {
        if let Some(goal) = &mut self.goal {
            goal.replan_count = goal.replan_count.saturating_add(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::format;

    fn sample_card(
        id: &str,
        speed: CardSpeed,
        ro_mask: u64,
        ro_exp: u64,
        post_mask: u64,
        anchor_hash: Option<u64>,
    ) -> ActionCardSpec {
        ActionCardSpec {
            card_id: String::from(id),
            intent: format!("intent.{id}"),
            header: ActionCardHeader {
                card_id_hash: 42,
                ro_precondition_mask: ro_mask,
                ro_precondition_expected: ro_exp,
                postcondition_patch_mask: post_mask,
                pip_cost_ms: 100,
                watchdog_ms: if speed == CardSpeed::StateBasedAction {
                    0
                } else {
                    400
                },
                speed: speed as u8,
                reversibility: CardReversibility::Reversible as u8,
                reserved: [0; 6],
            },
            anchor: anchor_hash.map(|h| PatchAnchor::centered(12, 20, h)),
        }
    }

    #[test]
    fn poka_yoke_rejects_missing_watchdog_or_postcondition() {
        let mut bad = sample_card("bad", CardSpeed::Sorcery, 1, 1, 0, None);
        assert_eq!(
            bad.validate(),
            Err(CardValidationError::MissingPostconditionMask)
        );
        bad.header.postcondition_patch_mask = 1;
        bad.header.watchdog_ms = 0;
        assert_eq!(
            bad.validate(),
            Err(CardValidationError::MissingWatchdogBudget)
        );
    }

    #[test]
    fn instant_preempts_sorcery_and_invalidated_sorcery_fizzles_cleanly() {
        let mut resolver = StackResolver::new(1_000);
        resolver.set_goal(GoalIntent {
            goal_id: String::from("goal.craft_wand"),
            target_ro_mask: 0b1000,
            target_ro_expected: 0b1000,
            replan_count: 0,
        });

        // Push Sorcery requiring RO bit 0b0001 (craft window open) and patch hash 0xAA55.
        let sorcery = sample_card(
            "click_craft",
            CardSpeed::Sorcery,
            0b0001,
            0b0001,
            0b0100,
            Some(0xAA55_AA55_AA55_AA55),
        );
        assert_eq!(resolver.push_card(sorcery, false), Ok(1));

        // Second Sorcery while stack non-empty is rejected.
        let sorcery2 = sample_card("second_sorcery", CardSpeed::Sorcery, 0, 0, 1, None);
        assert_eq!(
            resolver.push_card(sorcery2, false),
            Err(StackPushError::SorceryRequiresEmptyStack { current_depth: 1 })
        );

        // Modal popup arrives -> Instant pushed LIFO on top of un-dispatched Sorcery!
        let instant = sample_card(
            "dismiss_popup",
            CardSpeed::Instant,
            0b0010,
            0b0010,
            0b0010,
            None,
        );
        assert_eq!(resolver.push_card(instant, false), Ok(2));

        // Step 1: Instant dispatches first (LIFO).
        let s1 = resolver.step_top(StackObservation {
            ro_truth_bits: 0b0011,
            observed_anchor_hash: 0,
            postcondition_delta_mask: 0,
            delta_proper_ms: 16,
            human_confirmed: false,
        });
        assert!(matches!(
            s1,
            StackStepOutcome::ReadyToActuate { ref card_id, .. } if card_id == "dismiss_popup"
        ));

        // Step 2: Instant's postcondition flips within 80 ms -> ResolvedVerified.
        let s2 = resolver.step_top(StackObservation {
            ro_truth_bits: 0b0000, // Note: popup closed AND craft window also closed!
            observed_anchor_hash: 0,
            postcondition_delta_mask: 0b0010,
            delta_proper_ms: 80,
            human_confirmed: false,
        });
        assert_eq!(
            s2,
            StackStepOutcome::ResolvedVerified {
                card_id: String::from("dismiss_popup"),
                elapsed_proper_ms: 80,
            }
        );

        // Step 3: Control returns to underlying Sorcery, whose RO precondition (0b0001) is now false!
        // It MUST fizzle cleanly instead of clicking stale coordinates, while GoalIntent survives.
        let s3 = resolver.step_top(StackObservation {
            ro_truth_bits: 0b0000,
            observed_anchor_hash: 0x0000,
            postcondition_delta_mask: 0,
            delta_proper_ms: 16,
            human_confirmed: false,
        });
        assert_eq!(
            s3,
            StackStepOutcome::FizzledPreconditionInvalidated {
                card_id: String::from("click_craft"),
                reason: String::from("ro_precondition_mismatch"),
            }
        );
        assert_eq!(resolver.depth(), 0);
        assert_eq!(resolver.goal().map(|g| g.replan_count), Some(1));
    }

    #[test]
    fn state_based_action_flushes_stack_and_preserves_goal() {
        let mut resolver = StackResolver::new(1_000);
        resolver.set_goal(GoalIntent {
            goal_id: String::from("goal.farm_halfang"),
            target_ro_mask: 1,
            target_ro_expected: 1,
            replan_count: 0,
        });
        let sorcery = sample_card("enter_sigil", CardSpeed::Sorcery, 1, 1, 2, None);
        assert_eq!(resolver.push_card(sorcery, false), Ok(1));

        let sba = sample_card("f12_hard_stop", CardSpeed::StateBasedAction, 0, 0, 0, None);
        assert_eq!(resolver.push_card(sba, false), Ok(2));

        let out = resolver.step_top(StackObservation {
            ro_truth_bits: 0,
            observed_anchor_hash: 0,
            postcondition_delta_mask: 0,
            delta_proper_ms: 0,
            human_confirmed: false,
        });
        assert_eq!(
            out,
            StackStepOutcome::FlushedByStateBasedAction {
                trigger_card_id: String::from("f12_hard_stop"),
                flushed_count: 1,
                surviving_goal_id: Some(String::from("goal.farm_halfang")),
            }
        );
        assert_eq!(resolver.depth(), 0);
        assert_eq!(resolver.goal().map(|g| g.replan_count), Some(1));
    }
}
