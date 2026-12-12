//! `combat_queue_sequencer`: Tactical Combat Execution Queue & Round Sequencer for `maelstrom-ide`.
//!
//! Bridges interactive duel circle visual state with tactical turn commitment and execution rules:
//! 1. Pip Calculator:
//!    - Calculates effective pip capacity factoring school match power pips (worth 2) vs off-school (worth 1).
//!    - Verifies pip affordability before card commitment.
//!    - Accurate pip deduction across regular and power pip reserves.
//! 2. Damage & Lethal Estimator:
//!    - Computes expected spell damage factoring school affinity (Fire vs Ice boost, Fire vs Fire resist).
//!    - Evaluates lethal kill-shot threshold (`damage >= target.health_current`).
//! 3. Single-Use Action Commitment:
//!    - Enforces W101 single-use turn commitment: `PlayCard`, `Pass`, or `Flee`.
//!    - Drag-and-drop or click-to-target staging with immediate action preview.
//!    - Safe retraction: return queued cards to hand prior to round resolution.
//! 4. Round Resolution Engine:
//!    - Applies damage/healing, deducts pips, handles target defeat, logs receipts to `action_history`,
//!      increments round counter, and resets the 30-second countdown timer.
//! 5. Interactive Execution Queue Dock:
//!    - Visual execution queue ribbon displaying the committed spell banner, target badge, pip cost,
//!      and action history log.

use egui::{vec2, Align2, Color32, FontId, Rect, Rounding, Stroke, Ui};
use serde::{Deserialize, Serialize};

use crate::duel_circle_painter::{hex_to_color32, DuelCircleArenaState, DuelCircleCombatant};
use maelstrom_core::folio::{CardSchool, SpellbookCard};

/// School-to-school affinity multipliers for damage estimation.
pub struct SchoolAffinity;

impl SchoolAffinity {
    /// Multiplier applied to spell damage against a target of given school.
    pub fn multiplier(spell_school: CardSchool, target_school: CardSchool) -> f64 {
        match (spell_school, target_school) {
            // Opposing schools (Boost +25%)
            (CardSchool::Fire, CardSchool::Ice) => 1.25,
            (CardSchool::Ice, CardSchool::Fire) => 1.25,
            (CardSchool::Storm, CardSchool::Myth) => 1.30,
            (CardSchool::Myth, CardSchool::Storm) => 1.25,
            (CardSchool::Life, CardSchool::Death) => 1.25,
            (CardSchool::Death, CardSchool::Life) => 1.25,

            // Same school (Resist -35%)
            (CardSchool::Fire, CardSchool::Fire) => 0.65,
            (CardSchool::Ice, CardSchool::Ice) => 0.60,
            (CardSchool::Storm, CardSchool::Storm) => 0.65,
            (CardSchool::Myth, CardSchool::Myth) => 0.70,
            (CardSchool::Life, CardSchool::Life) => 0.65,
            (CardSchool::Death, CardSchool::Death) => 0.65,

            // Balance neutral
            (CardSchool::Balance, CardSchool::Balance) => 0.75,
            (CardSchool::Balance, _) => 1.05,

            // Default neutral match
            _ => 1.0,
        }
    }
}

/// Evaluates pip capacity and accurate pip deduction.
pub struct PipCalculator;

impl PipCalculator {
    /// Total effective pip count available to cast a spell of the specified school.
    pub fn effective_pips(combatant: &DuelCircleCombatant, spell_school: CardSchool) -> u32 {
        let is_school_match = combatant.school == spell_school;
        let power_pip_val = if is_school_match { 2 } else { 1 };
        combatant.regular_pips + (combatant.power_pips * power_pip_val)
    }

    /// Verifies if the combatant possesses sufficient pips to cast the card.
    pub fn can_afford(combatant: &DuelCircleCombatant, card: &SpellbookCard) -> bool {
        Self::effective_pips(combatant, card.school) >= card.pip_cost
    }

    /// Deducts pips for casting a card of given cost and school.
    ///
    /// Returns `true` if pips were successfully deducted.
    pub fn deduct_pips(regular: &mut u32, power: &mut u32, cost: u32, school_match: bool) -> bool {
        let total_available = *regular + (*power * (if school_match { 2 } else { 1 }));
        if total_available < cost {
            return false;
        }

        let mut remaining_cost = cost;

        if school_match {
            // Use power pips first (each absorbs 2 cost)
            while remaining_cost >= 2 && *power > 0 {
                *power -= 1;
                remaining_cost -= 2;
            }

            // If 1 pip cost remains, try regular first, else spend 1 power pip
            if remaining_cost == 1 {
                if *regular > 0 {
                    *regular -= 1;
                    remaining_cost = 0;
                } else if *power > 0 {
                    *power -= 1;
                    remaining_cost = 0;
                }
            }
        }

        // Spend remaining regular pips
        if remaining_cost > 0 {
            let from_reg = (*regular).min(remaining_cost);
            *regular -= from_reg;
            remaining_cost -= from_reg;
        }

        // Spend remaining power pips (1-to-1 if off school)
        if remaining_cost > 0 {
            let from_pow = (*power).min(remaining_cost);
            *power -= from_pow;
            remaining_cost -= from_pow;
        }

        remaining_cost == 0
    }
}

/// Evaluates spell damage and lethal kill-shot thresholds.
pub struct DamageEstimator;

impl DamageEstimator {
    /// Computes estimated damage and whether the hit is lethal against the target.
    pub fn estimate(
        card: &SpellbookCard,
        target: &DuelCircleCombatant,
        caster: &DuelCircleCombatant,
    ) -> (f64, bool) {
        let is_heal = card.school == CardSchool::Life && card.title.to_lowercase().contains("heal");
        if is_heal {
            let heal_amt = (card.pip_cost.max(1) as f64) * 175.0;
            return (-heal_amt, false);
        }

        let base_damage = if card.pip_cost == 0 {
            75.0
        } else {
            (card.pip_cost as f64) * 90.0 + 15.0
        };

        let affinity = SchoolAffinity::multiplier(card.school, target.school);
        let caster_boost = if caster.school == card.school {
            1.15
        } else {
            1.0
        };
        let final_damage = base_damage * affinity * caster_boost;

        let is_lethal = final_damage >= (target.health_current as f64);
        (final_damage, is_lethal)
    }
}

/// Tactical action committed to the round execution queue.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum CombatExecutionAction {
    PlayCard {
        slot_index: usize,
        card_id: String,
        spell_name: String,
        school: CardSchool,
        pip_cost: u32,
        target_pedestal: usize,
        target_name: String,
        estimated_damage: f64,
        is_lethal: bool,
    },
    Pass {
        reason: String,
    },
    Flee,
}

impl CombatExecutionAction {
    pub fn title(&self) -> String {
        match self {
            Self::PlayCard {
                spell_name,
                target_name,
                pip_cost,
                ..
            } => {
                format!("{spell_name} -> {target_name} ({pip_cost}p)")
            }
            Self::Pass { reason } => format!("PASS: {reason}"),
            Self::Flee => "FLEE COMBAT".into(),
        }
    }
}

/// Historical record of an executed combat round action.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CombatActionReceipt {
    pub round: u32,
    pub action: CombatExecutionAction,
    pub damage_dealt: Option<i32>,
    pub target_defeated: bool,
}

/// Top-level coordinator managing queue commitment, drag-and-drop targeting, and round resolution.
#[derive(Debug, Clone, Default)]
pub struct CombatQueueSequencer {
    pub active_drag_slot: Option<usize>,
    pub status_message: Option<(String, bool)>,
}

impl CombatQueueSequencer {
    /// Stages and commits a card cast onto a target pedestal.
    pub fn queue_card_cast(
        arena: &mut DuelCircleArenaState,
        slot_index: usize,
        target_pedestal: usize,
    ) -> Result<CombatExecutionAction, &'static str> {
        if slot_index >= arena.hand_cards.len() {
            return Err("Invalid hand card slot index");
        }

        let player = match arena.allies.iter().find(|a| a.is_player) {
            Some(p) => p.clone(),
            None => return Err("No active player combatant found on ally pedestals"),
        };

        let card = arena.hand_cards[slot_index].clone();

        if !PipCalculator::can_afford(&player, &card) {
            return Err("Insufficient pips to cast selected spell");
        }

        // Resolve target combatant
        let (target_name, target_combatant) = if target_pedestal < 4 {
            // Enemy pedestal
            match arena.enemies.get(target_pedestal) {
                Some(e) => (e.name.clone(), e.clone()),
                None => return Err("Target enemy pedestal is unoccupied"),
            }
        } else if target_pedestal < 8 {
            // Ally pedestal
            let ally_idx = target_pedestal - 4;
            match arena.allies.get(ally_idx) {
                Some(a) => (a.name.clone(), a.clone()),
                None => return Err("Target ally pedestal is unoccupied"),
            }
        } else {
            return Err("Target pedestal index out of bounds (0..7)");
        };

        let (dmg, is_lethal) = DamageEstimator::estimate(&card, &target_combatant, &player);

        let action = CombatExecutionAction::PlayCard {
            slot_index,
            card_id: card.id.clone(),
            spell_name: card.title.clone(),
            school: card.school,
            pip_cost: card.pip_cost,
            target_pedestal,
            target_name,
            estimated_damage: dmg,
            is_lethal,
        };

        arena.committed_action = Some(action.clone());
        arena.selected_card_slot = Some(slot_index);
        arena.targeted_pedestal = Some(target_pedestal);

        Ok(action)
    }

    /// Commits a Pass action for the current round.
    pub fn queue_pass(arena: &mut DuelCircleArenaState, reason: impl Into<String>) {
        arena.committed_action = Some(CombatExecutionAction::Pass {
            reason: reason.into(),
        });
        arena.selected_card_slot = None;
        arena.targeted_pedestal = None;
    }

    /// Commits an emergency Flee action.
    pub fn queue_flee(arena: &mut DuelCircleArenaState) {
        arena.committed_action = Some(CombatExecutionAction::Flee);
        arena.selected_card_slot = None;
        arena.targeted_pedestal = None;
    }

    /// Retracts the committed action, clearing the execution queue.
    pub fn retract_action(arena: &mut DuelCircleArenaState) -> Option<CombatExecutionAction> {
        arena.selected_card_slot = None;
        arena.targeted_pedestal = None;
        arena.committed_action.take()
    }

    /// Discards a card from hand (e.g. to cycle or prepare a treasure card).
    pub fn discard_card(
        arena: &mut DuelCircleArenaState,
        slot_index: usize,
    ) -> Option<SpellbookCard> {
        if slot_index < arena.hand_cards.len() {
            if arena.selected_card_slot == Some(slot_index) {
                arena.selected_card_slot = None;
                arena.targeted_pedestal = None;
                arena.committed_action = None;
            }
            Some(arena.hand_cards.remove(slot_index))
        } else {
            None
        }
    }

    /// Resolves the round action, updating combatant state, advancing the round, and logging the receipt.
    pub fn resolve_round(arena: &mut DuelCircleArenaState) -> Option<CombatActionReceipt> {
        let action = match arena.committed_action.take() {
            Some(a) => a,
            None => return None,
        };

        let current_round = arena.round;
        let mut damage_dealt = None;
        let mut target_defeated = false;

        match &action {
            CombatExecutionAction::PlayCard {
                slot_index,
                school,
                pip_cost,
                target_pedestal,
                estimated_damage,
                ..
            } => {
                // 1. Deduct pips from player
                if let Some(player) = arena.allies.iter_mut().find(|a| a.is_player) {
                    let is_match = player.school == *school;
                    let _ = PipCalculator::deduct_pips(
                        &mut player.regular_pips,
                        &mut player.power_pips,
                        *pip_cost,
                        is_match,
                    );
                }

                // 2. Apply damage/healing to target
                let dmg_int = estimated_damage.round() as i32;
                damage_dealt = Some(dmg_int);

                if *target_pedestal < 4 {
                    if let Some(target) = arena.enemies.get_mut(*target_pedestal) {
                        if dmg_int > 0 {
                            target.health_current =
                                target.health_current.saturating_sub(dmg_int as u32);
                            if target.health_current == 0 {
                                target_defeated = true;
                            }
                        }
                    }
                } else {
                    let ally_idx = *target_pedestal - 4;
                    if let Some(target) = arena.allies.get_mut(ally_idx) {
                        if dmg_int < 0 {
                            // Healing
                            let heal_amt = (-dmg_int) as u32;
                            target.health_current =
                                (target.health_current + heal_amt).min(target.health_max);
                        } else {
                            target.health_current =
                                target.health_current.saturating_sub(dmg_int as u32);
                        }
                    }
                }

                // 3. Remove played card from hand
                if *slot_index < arena.hand_cards.len() {
                    arena.hand_cards.remove(*slot_index);
                }
            }
            CombatExecutionAction::Pass { .. } => {
                // Award 1 regular pip to player on pass
                if let Some(player) = arena.allies.iter_mut().find(|a| a.is_player) {
                    if player.regular_pips + player.power_pips < 7 {
                        player.regular_pips += 1;
                    }
                }
            }
            CombatExecutionAction::Flee => {
                // Defeat player
                if let Some(player) = arena.allies.iter_mut().find(|a| a.is_player) {
                    player.health_current = 0;
                }
            }
        }

        // Advance round and reset timer
        arena.round += 1;
        arena.timer_remaining_sec = arena.timer_max_sec;
        arena.selected_card_slot = None;
        arena.targeted_pedestal = None;

        let receipt = CombatActionReceipt {
            round: current_round,
            action,
            damage_dealt,
            target_defeated,
        };

        arena.action_history.push(receipt.clone());
        Some(receipt)
    }

    /// Renders the Execution Queue control dock below the arena.
    pub fn render_queue_controls(ui: &mut Ui, arena: &mut DuelCircleArenaState) {
        ui.group(|ui| {
            ui.horizontal(|ui| {
                ui.strong(format!("Round {}:", arena.round));

                if let Some(action) = &arena.committed_action {
                    let banner_color = match action {
                        CombatExecutionAction::PlayCard { is_lethal, .. } => {
                            if *is_lethal {
                                Color32::from_rgb(0xF1, 0xC4, 0x0F) // Gold lethal
                            } else {
                                Color32::from_rgb(0x2E, 0xCC, 0x71) // Green play
                            }
                        }
                        CombatExecutionAction::Pass { .. } => Color32::from_rgb(0xE6, 0x7E, 0x22),
                        CombatExecutionAction::Flee => Color32::from_rgb(0xE7, 0x4C, 0x3C),
                    };

                    ui.colored_label(banner_color, format!("▶ QUEUED: {}", action.title()));

                    if ui.button("✔ Resolve Turn (Execute)").clicked() {
                        Self::resolve_round(arena);
                    }

                    if ui.button("✖ Retract / Cancel").clicked() {
                        Self::retract_action(arena);
                    }
                } else {
                    ui.label("Awaiting Tactical Decision (Click/Drag card to target, or Pass)");
                    if ui.button("PASS TURN").clicked() {
                        Self::queue_pass(arena, "Manual Tactical Pass");
                    }
                }
            });

            // Action History Collapse
            if !arena.action_history.is_empty() {
                ui.add_space(2.0);
                egui::CollapsingHeader::new(format!(
                    "Action History ({} Rounds)",
                    arena.action_history.len()
                ))
                .default_open(false)
                .show(ui, |ui| {
                    for receipt in arena.action_history.iter().rev() {
                        let defeated_tag = if receipt.target_defeated {
                            " [DEFEATED]"
                        } else {
                            ""
                        };
                        let dmg_tag = receipt
                            .damage_dealt
                            .map_or("".into(), |d| format!(" (Dmg: {d})"));
                        ui.label(format!(
                            "R{}: {}{}{}",
                            receipt.round,
                            receipt.action.title(),
                            dmg_tag,
                            defeated_tag
                        ));
                    }
                });
            }
        });
    }

    /// Renders a drag-and-drop floating card ghost tethered to the original slot.
    pub fn paint_drag_ghost(
        ui: &mut Ui,
        card: &SpellbookCard,
        origin: egui::Pos2,
        cursor: egui::Pos2,
    ) {
        let painter = ui.painter();
        let school_color = hex_to_color32(card.school.color_hex());

        // Tether line from origin to cursor
        painter.line_segment(
            [origin, cursor],
            Stroke::new(2.0_f32, Color32::from_rgba_unmultiplied(241, 196, 15, 140)),
        );

        let ghost_rect = Rect::from_center_size(cursor, vec2(60.0, 80.0));
        painter.rect_filled(
            ghost_rect,
            Rounding::same(4.0),
            Color32::from_rgba_unmultiplied(246, 238, 216, 200),
        );
        painter.rect_stroke(
            ghost_rect,
            Rounding::same(4.0),
            Stroke::new(2.0_f32, school_color),
        );

        painter.text(
            ghost_rect.center(),
            Align2::CENTER_CENTER,
            &card.title,
            FontId::proportional(8.5),
            Color32::BLACK,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_pip_calculator_effective_and_affordability() {
        let player = DuelCircleCombatant::new("Aaroneous", CardSchool::Fire, 500, 500, 2, 2, true);
        // Fire card: power pips count for 2. 2 + (2 * 2) = 6 pips
        assert_eq!(PipCalculator::effective_pips(&player, CardSchool::Fire), 6);

        // Ice card: off-school power pips count for 1. 2 + 2 = 4 pips
        assert_eq!(PipCalculator::effective_pips(&player, CardSchool::Ice), 4);

        let meteor = SpellbookCard::new("c1", "Meteor Strike", 4, 85, CardSchool::Fire);
        assert!(PipCalculator::can_afford(&player, &meteor));

        let efreet = SpellbookCard::new("c2", "Efreet", 8, 75, CardSchool::Fire);
        assert!(!PipCalculator::can_afford(&player, &efreet));
    }

    #[test]
    fn test_pip_calculator_deduction() {
        let mut reg = 2;
        let mut pow = 2;
        // Cost 4 Fire (school match): uses 2 power pips
        let success = PipCalculator::deduct_pips(&mut reg, &mut pow, 4, true);
        assert!(success);
        assert_eq!(reg, 2);
        assert_eq!(pow, 0);

        // Cost 2 off-school: uses 2 regular pips
        let success2 = PipCalculator::deduct_pips(&mut reg, &mut pow, 2, false);
        assert!(success2);
        assert_eq!(reg, 0);
        assert_eq!(pow, 0);
    }

    #[test]
    fn test_school_affinity_multipliers() {
        assert_eq!(
            SchoolAffinity::multiplier(CardSchool::Fire, CardSchool::Ice),
            1.25
        );
        assert_eq!(
            SchoolAffinity::multiplier(CardSchool::Fire, CardSchool::Fire),
            0.65
        );
        assert_eq!(
            SchoolAffinity::multiplier(CardSchool::Storm, CardSchool::Life),
            1.0
        );
    }

    #[test]
    fn test_damage_estimator_and_lethal_check() {
        let player = DuelCircleCombatant::new("Aaroneous", CardSchool::Fire, 500, 500, 2, 2, true);
        let lost_soul =
            DuelCircleCombatant::new("Lost Soul", CardSchool::Death, 65, 65, 0, 0, false);
        let meteor = SpellbookCard::new("c1", "Meteor Strike", 4, 85, CardSchool::Fire);

        let (dmg, is_lethal) = DamageEstimator::estimate(&meteor, &lost_soul, &player);
        assert!(dmg > 300.0);
        assert!(is_lethal); // 300+ dmg kills 65 HP enemy
    }

    #[test]
    fn test_combat_queue_sequencer_lifecycle() {
        let mut arena = DuelCircleArenaState::default();
        assert_eq!(arena.round, 1);
        assert!(arena.committed_action.is_none());

        // Queue card cast from slot 0 (Meteor Strike) onto enemy 1 (Lost Soul, 65 HP)
        let action = CombatQueueSequencer::queue_card_cast(&mut arena, 0, 1)
            .expect("should queue successfully");

        if let CombatExecutionAction::PlayCard {
            is_lethal,
            spell_name,
            ..
        } = action
        {
            assert_eq!(spell_name, "Meteor Strike");
            assert!(is_lethal);
        } else {
            panic!("expected PlayCard action");
        }

        assert!(arena.committed_action.is_some());
        assert_eq!(arena.targeted_pedestal, Some(1));

        // Resolve round
        let receipt =
            CombatQueueSequencer::resolve_round(&mut arena).expect("should produce receipt");

        assert_eq!(receipt.round, 1);
        assert!(receipt.target_defeated);
        assert_eq!(arena.round, 2);
        assert_eq!(arena.enemies[1].health_current, 0); // Lost Soul defeated
        assert_eq!(arena.action_history.len(), 1);
        assert!(arena.committed_action.is_none());
    }

    #[test]
    fn test_pass_and_retract_lifecycle() {
        let mut arena = DuelCircleArenaState::default();
        CombatQueueSequencer::queue_pass(&mut arena, "Saving Pips");
        assert!(arena.committed_action.is_some());

        // Retract
        let retracted = CombatQueueSequencer::retract_action(&mut arena);
        assert!(retracted.is_some());
        assert!(arena.committed_action.is_none());

        // Re-queue and resolve pass
        CombatQueueSequencer::queue_pass(&mut arena, "Saving Pips");
        let initial_pips = arena.allies[0].regular_pips;
        let receipt = CombatQueueSequencer::resolve_round(&mut arena).unwrap();
        assert_eq!(receipt.round, 1);
        assert_eq!(arena.round, 2);
        assert_eq!(arena.allies[0].regular_pips, initial_pips + 1);
    }
}
