//! `normalized_combat_layout`: Resolution-invariant combat UI layout,
//! normalized card fan geometry, and humanized card actuation planners.
//!
//! Replaces legacy 800x600 fixed pixel coordinates with canonical normalized unit
//! space (`[0.0, 1.0]`), enabling pixel-perfect combat interaction (card casting,
//! enchanting, target pedestal selection, pass/flee) across arbitrary resolutions
//! and aspect ratios (1080p, 1440p, 4K, 21:9 ultrawide) via `NormalizedInteractionScaler`
//! and `TrajectoryStreamer`.

use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "w101.combat.actuation-layout",
        inputs: &["slot", "hand-size", "viewport"],
        outputs: &["normalized-bounds", "trajectory-plan"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

use alloc::string::{String, ToString};
use serde::{Deserialize, Serialize};

use maelstrom_core::kinematics::{FastPrng, KinematicPlan, Point2D};
use maelstrom_core::normalized_interaction::{
    InteractionError, MotionProfile, NormalizedInteractionScaler,
};
use maelstrom_core::trajectory_streamer::{MotionIntent, TrajectoryStreamer};
use maelstrom_core::viewport_grid::{GridPane3x3, NormalizedPoint, NormalizedRect};

/// Canonical normalized geometry for Wizard101 combat screen elements.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct NormalizedCombatLayout;

impl NormalizedCombatLayout {
    // Reference base resolution: 800.0 x 600.0
    pub const BASE_WIDTH: f32 = 800.0;
    pub const BASE_HEIGHT: f32 = 600.0;

    /// Full spell hand deck area bounding box.
    pub const SPELL_AREA: NormalizedRect = NormalizedRect::new(
        245.0 / Self::BASE_WIDTH,
        290.0 / Self::BASE_HEIGHT,
        (245.0 + 370.0) / Self::BASE_WIDTH,
        (290.0 + 70.0) / Self::BASE_HEIGHT,
    );

    /// Pass turn button click coordinate.
    pub const PASS_BUTTON: NormalizedPoint =
        NormalizedPoint::new_clamped(254.0 / Self::BASE_WIDTH, 398.0 / Self::BASE_HEIGHT);

    /// Draw Treasure Card button click coordinate (centered below spell cards).
    pub const DRAW_BUTTON: NormalizedPoint =
        NormalizedPoint::new_clamped(400.0 / Self::BASE_WIDTH, 398.0 / Self::BASE_HEIGHT);

    /// Pet Will-Cast ability button click coordinate (to the left of hand cards).
    pub const PET_WILL_CAST_BUTTON: NormalizedPoint =
        NormalizedPoint::new_clamped(195.0 / Self::BASE_WIDTH, 325.0 / Self::BASE_HEIGHT);

    /// Flee combat button click coordinate.
    pub const FLEE_BUTTON: NormalizedPoint =
        NormalizedPoint::new_clamped(546.0 / Self::BASE_WIDTH, 398.0 / Self::BASE_HEIGHT);

    /// Player health globe center.
    pub const HEALTH_GLOBE: NormalizedPoint =
        NormalizedPoint::new_clamped(23.0 / Self::BASE_WIDTH, 563.0 / Self::BASE_HEIGHT);

    /// Player mana globe center.
    pub const MANA_GLOBE: NormalizedPoint =
        NormalizedPoint::new_clamped(79.0 / Self::BASE_WIDTH, 591.0 / Self::BASE_HEIGHT);

    /// Normalized width of a single combat card in hand.
    pub const CARD_WIDTH_NORM: f32 = 52.0 / Self::BASE_WIDTH;
    /// Normalized height of a single combat card in hand.
    pub const CARD_HEIGHT_NORM: f32 = 70.0 / Self::BASE_HEIGHT;
    /// Normalized vertical center of cards in hand.
    pub const CARD_Y_CENTER_NORM: f32 = 325.0 / Self::BASE_HEIGHT;

    /// Calculates the normalized center point for card `hand_index` out of `total_cards`.
    pub fn card_center(hand_index: usize, total_cards: usize) -> Result<NormalizedPoint, String> {
        if !(1..=7).contains(&total_cards) {
            return Err("Total cards in hand must be between 1 and 7".to_string());
        }
        if hand_index >= total_cards {
            return Err("Hand index must be less than total cards in hand".to_string());
        }

        let fan_width = (total_cards as f32) * Self::CARD_WIDTH_NORM;
        let area_w = Self::SPELL_AREA.width();
        let left_margin = Self::SPELL_AREA.u_min + (area_w - fan_width) * 0.5;
        let u = left_margin + ((hand_index as f32) + 0.5) * Self::CARD_WIDTH_NORM;
        let v = Self::CARD_Y_CENTER_NORM;

        Ok(NormalizedPoint::new_clamped(u, v))
    }

    /// Calculates the normalized bounding box for card `hand_index` out of `total_cards`.
    pub fn card_bounds(hand_index: usize, total_cards: usize) -> Result<NormalizedRect, String> {
        let center = Self::card_center(hand_index, total_cards)?;
        let half_w = Self::CARD_WIDTH_NORM * 0.5;
        let half_h = Self::CARD_HEIGHT_NORM * 0.5;

        Ok(NormalizedRect::new(
            center.u - half_w,
            center.v - half_h,
            center.u + half_w,
            center.v + half_h,
        ))
    }

    /// Calculates the normalized target pedestal coordinate for spell casting.
    /// - Targets 0..3: Enemy pedestals (top row of duel circle).
    /// - Targets 4..7: Ally pedestals (bottom row of duel circle; 7 is player).
    pub fn target_pedestal(target_index: usize) -> Result<NormalizedPoint, String> {
        if target_index > 7 {
            return Err("Target index must be between 0 and 7".to_string());
        }

        if target_index < 4 {
            let px = (174.0 * target_index as f32) + 130.0;
            let py = 50.0;
            Ok(NormalizedPoint::new_clamped(
                px / Self::BASE_WIDTH,
                py / Self::BASE_HEIGHT,
            ))
        } else {
            let px = (174.0 * (7 - target_index as i32) as f32) + 160.0;
            let py = 590.0;
            Ok(NormalizedPoint::new_clamped(
                px / Self::BASE_WIDTH,
                py / Self::BASE_HEIGHT,
            ))
        }
    }

    /// Calculates the normalized enemy pedestal observation check point (0..3).
    pub fn enemy_pedestal_check(enemy_index: usize) -> Result<NormalizedPoint, String> {
        if enemy_index > 3 {
            return Err("Enemy index must be between 0 and 3".to_string());
        }
        let px = (174.0 * enemy_index as f32) + 203.0;
        let py = 75.0;
        Ok(NormalizedPoint::new_clamped(
            px / Self::BASE_WIDTH,
            py / Self::BASE_HEIGHT,
        ))
    }

    /// Returns the canonical `GridPane3x3` pane holding combat hand cards and buttons.
    pub const fn hand_pane() -> GridPane3x3 {
        GridPane3x3::BottomCenter
    }

    /// Returns the canonical `GridPane3x3` pane holding player health and mana globes.
    pub const fn globes_pane() -> GridPane3x3 {
        GridPane3x3::BottomLeft
    }
}

/// Combat interaction planner for generating kinematic trajectories and execution streams.
pub struct CombatActuator;

impl CombatActuator {
    /// Plans a humanized drag trajectory from a card in hand to an enemy or ally pedestal.
    pub fn plan_card_cast(
        scaler: &NormalizedInteractionScaler,
        hand_index: usize,
        total_cards: usize,
        target_index: usize,
        rng: &mut FastPrng,
    ) -> Result<KinematicPlan, InteractionError> {
        let start_norm = NormalizedCombatLayout::card_center(hand_index, total_cards)
            .map_err(InteractionError::KinematicsFailure)?;
        let end_norm = NormalizedCombatLayout::target_pedestal(target_index)
            .map_err(InteractionError::KinematicsFailure)?;

        scaler.plan_drag(start_norm, end_norm, rng)
    }

    /// Plans a card enchantment drag trajectory (e.g. Tough/Gargantuan onto Firecat).
    pub fn plan_card_enchant(
        scaler: &NormalizedInteractionScaler,
        enchant_index: usize,
        spell_index: usize,
        total_cards: usize,
        rng: &mut FastPrng,
    ) -> Result<KinematicPlan, InteractionError> {
        let start_norm = NormalizedCombatLayout::card_center(enchant_index, total_cards)
            .map_err(InteractionError::KinematicsFailure)?;
        let end_norm = NormalizedCombatLayout::card_center(spell_index, total_cards)
            .map_err(InteractionError::KinematicsFailure)?;

        scaler.plan_drag(start_norm, end_norm, rng)
    }

    /// Plans a humanized cursor movement from current position to the Pass Turn button.
    pub fn plan_pass(
        scaler: &NormalizedInteractionScaler,
        current_pos: Point2D,
        rng: &mut FastPrng,
    ) -> Result<KinematicPlan, InteractionError> {
        scaler.plan_motion(
            current_pos,
            NormalizedCombatLayout::PASS_BUTTON,
            MotionProfile::Bezier,
            rng,
        )
    }

    /// Plans a humanized cursor movement from current position to the Flee Combat button.
    pub fn plan_flee(
        scaler: &NormalizedInteractionScaler,
        current_pos: Point2D,
        rng: &mut FastPrng,
    ) -> Result<KinematicPlan, InteractionError> {
        scaler.plan_motion(
            current_pos,
            NormalizedCombatLayout::FLEE_BUTTON,
            MotionProfile::Bezier,
            rng,
        )
    }

    /// Creates a real-time `TrajectoryStreamer` ready to execute a card cast drag in the game loop.
    pub fn create_cast_streamer(
        scaler: &NormalizedInteractionScaler,
        hand_index: usize,
        total_cards: usize,
        target_index: usize,
        rng: &mut FastPrng,
    ) -> Result<TrajectoryStreamer, InteractionError> {
        let plan = Self::plan_card_cast(scaler, hand_index, total_cards, target_index, rng)?;
        Ok(TrajectoryStreamer::new(
            plan,
            MotionIntent::Drag { button: 1 },
        ))
    }

    /// Creates a real-time `TrajectoryStreamer` ready to execute a pass turn click.
    pub fn create_pass_streamer(
        scaler: &NormalizedInteractionScaler,
        current_pos: Point2D,
        rng: &mut FastPrng,
    ) -> Result<TrajectoryStreamer, InteractionError> {
        let plan = Self::plan_pass(scaler, current_pos, rng)?;
        Ok(TrajectoryStreamer::new(
            plan,
            MotionIntent::Click { button: 1 },
        ))
    }

    /// Plans a humanized cursor movement from current position to discard a card in hand (Right Click).
    pub fn plan_discard(
        scaler: &NormalizedInteractionScaler,
        current_pos: Point2D,
        hand_index: usize,
        total_cards: usize,
        rng: &mut FastPrng,
    ) -> Result<KinematicPlan, InteractionError> {
        let card_center = NormalizedCombatLayout::card_center(hand_index, total_cards)
            .map_err(InteractionError::KinematicsFailure)?;
        scaler.plan_motion(current_pos, card_center, MotionProfile::Bezier, rng)
    }

    /// Plans a humanized cursor movement from current position to the Draw Treasure Card button (Left Click).
    pub fn plan_draw_tc(
        scaler: &NormalizedInteractionScaler,
        current_pos: Point2D,
        rng: &mut FastPrng,
    ) -> Result<KinematicPlan, InteractionError> {
        scaler.plan_motion(
            current_pos,
            NormalizedCombatLayout::DRAW_BUTTON,
            MotionProfile::Bezier,
            rng,
        )
    }

    /// Creates a real-time `TrajectoryStreamer` ready to execute a card discard (Right Click).
    pub fn create_discard_streamer(
        scaler: &NormalizedInteractionScaler,
        current_pos: Point2D,
        hand_index: usize,
        total_cards: usize,
        rng: &mut FastPrng,
    ) -> Result<TrajectoryStreamer, InteractionError> {
        let plan = Self::plan_discard(scaler, current_pos, hand_index, total_cards, rng)?;
        Ok(TrajectoryStreamer::new(
            plan,
            MotionIntent::Click { button: 2 },
        ))
    }

    /// Creates a real-time `TrajectoryStreamer` ready to execute a Draw TC button click (Left Click).
    pub fn create_draw_streamer(
        scaler: &NormalizedInteractionScaler,
        current_pos: Point2D,
        rng: &mut FastPrng,
    ) -> Result<TrajectoryStreamer, InteractionError> {
        let plan = Self::plan_draw_tc(scaler, current_pos, rng)?;
        Ok(TrajectoryStreamer::new(
            plan,
            MotionIntent::Click { button: 1 },
        ))
    }

    /// Plans a humanized cursor movement from current position to the Pet Will-Cast button.
    pub fn plan_pet_will_cast(
        scaler: &NormalizedInteractionScaler,
        current_pos: Point2D,
        rng: &mut FastPrng,
    ) -> Result<KinematicPlan, InteractionError> {
        scaler.plan_motion(
            current_pos,
            NormalizedCombatLayout::PET_WILL_CAST_BUTTON,
            MotionProfile::Bezier,
            rng,
        )
    }

    /// Creates a real-time `TrajectoryStreamer` ready to execute a Pet Will-Cast button click (Left Click).
    pub fn create_pet_will_cast_streamer(
        scaler: &NormalizedInteractionScaler,
        current_pos: Point2D,
        rng: &mut FastPrng,
    ) -> Result<TrajectoryStreamer, InteractionError> {
        let plan = Self::plan_pet_will_cast(scaler, current_pos, rng)?;
        Ok(TrajectoryStreamer::new(
            plan,
            MotionIntent::Click { button: 1 },
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use maelstrom_core::dispatch_supervisor::{DispatchSupervisor, OperatingMode};
    use maelstrom_core::normalized_interaction::InteractionViewport;
    use maelstrom_core::trajectory_streamer::StreamStep;

    #[test]
    fn test_canonical_ui_elements_normalized_bounds() {
        assert!(
            NormalizedCombatLayout::PASS_BUTTON.u > 0.3
                && NormalizedCombatLayout::PASS_BUTTON.u < 0.4
        );
        assert!(
            NormalizedCombatLayout::PASS_BUTTON.v > 0.6
                && NormalizedCombatLayout::PASS_BUTTON.v < 0.7
        );

        assert!(
            NormalizedCombatLayout::FLEE_BUTTON.u > 0.65
                && NormalizedCombatLayout::FLEE_BUTTON.u < 0.75
        );
        assert!(
            NormalizedCombatLayout::FLEE_BUTTON.v > 0.6
                && NormalizedCombatLayout::FLEE_BUTTON.v < 0.7
        );

        assert!(
            NormalizedCombatLayout::SPELL_AREA.u_min >= 0.0
                && NormalizedCombatLayout::SPELL_AREA.u_max <= 1.0
        );
        assert!(
            NormalizedCombatLayout::SPELL_AREA.v_min >= 0.0
                && NormalizedCombatLayout::SPELL_AREA.v_max <= 1.0
        );
    }

    #[test]
    fn test_hand_card_fan_centering_and_spacing() {
        // Test with 1, 3, 5, 7 cards in hand
        for count in [1, 3, 5, 7] {
            let mut last_u = 0.0;
            for i in 0..count {
                let center = NormalizedCombatLayout::card_center(i, count).unwrap();
                let bounds = NormalizedCombatLayout::card_bounds(i, count).unwrap();

                assert!(center.u >= NormalizedCombatLayout::SPELL_AREA.u_min);
                assert!(center.u <= NormalizedCombatLayout::SPELL_AREA.u_max);
                assert_eq!(center.v, NormalizedCombatLayout::CARD_Y_CENTER_NORM);

                assert!(bounds.u_min < bounds.u_max);
                assert!(bounds.v_min < bounds.v_max);

                if i > 0 {
                    assert!(
                        center.u > last_u,
                        "Card coordinates must increase monotonically"
                    );
                }
                last_u = center.u;
            }
        }
    }

    #[test]
    fn test_target_pedestal_coordinates() {
        // Enemy pedestal 0 (top row, leftmost enemy)
        let enemy0 = NormalizedCombatLayout::target_pedestal(0).unwrap();
        assert!(enemy0.u > 0.15 && enemy0.u < 0.20);
        assert!((enemy0.v - 50.0 / 600.0).abs() < 1e-4);

        // Enemy pedestal 3 (top row, rightmost enemy)
        let enemy3 = NormalizedCombatLayout::target_pedestal(3).unwrap();
        assert!(enemy3.u > enemy0.u);
        assert!((enemy3.v - 50.0 / 600.0).abs() < 1e-4);

        // Player / ally pedestal 7 (bottom row)
        let ally7 = NormalizedCombatLayout::target_pedestal(7).unwrap();
        assert!((ally7.v - 590.0 / 600.0).abs() < 1e-4);

        // Out of range index fails
        assert!(NormalizedCombatLayout::target_pedestal(8).is_err());
    }

    #[test]
    fn test_plan_card_cast_drag_trajectory() {
        let mut rng = FastPrng::new(12345);
        let vp = InteractionViewport::new(1920, 1080);
        let scaler = NormalizedInteractionScaler::new(vp);

        // Cast card 2 out of 5 onto enemy 1
        let plan = CombatActuator::plan_card_cast(&scaler, 2, 5, 1, &mut rng).unwrap();
        assert!(!plan.is_empty());

        let start = plan.start_point().unwrap();
        let end = plan.end_point().unwrap();

        // Start should be in lower half of screen (card hand)
        assert!(start.y > 500.0 && start.y < 650.0);
        // End should be near top of screen (enemy pedestal 1)
        assert!(end.y > 50.0 && end.y < 150.0);
        assert!(plan.dwell_ms >= 70.0);
    }

    #[test]
    fn test_create_cast_streamer_execution() {
        let mut rng = FastPrng::new(999);
        let vp = InteractionViewport::new(1920, 1080);
        let scaler = NormalizedInteractionScaler::new(vp);

        let mut streamer =
            CombatActuator::create_cast_streamer(&scaler, 0, 3, 0, &mut rng).unwrap();

        let mut supervisor = DispatchSupervisor::new(OperatingMode::Normal);
        supervisor.start(0.0);

        // Step 0 must initiate drag by pressing mouse button down
        let step0 = streamer.step(0.0, &supervisor, true, false);
        if let StreamStep::Events(events) = step0 {
            assert!(events.contains(&maelstrom_core::InputEvent::MouseDown { button: 1 }));
            assert!(streamer.is_button_down());
        } else {
            panic!("Expected MouseDown event on drag initiation");
        }
    }

    #[test]
    fn test_aspect_ratio_preservation_ultrawide_pillarbox() {
        // 2560x1080 ultrawide with 16:9 fixed virtual UI canvas
        let vp = InteractionViewport::new(2560, 1080).with_aspect_ratio(16, 9);
        let scaler = NormalizedInteractionScaler::new(vp);

        // Pass button at 16:9 pillarbox: active canvas starts at 320px
        let pass_pt = scaler.normalized_to_physical(NormalizedCombatLayout::PASS_BUTTON);
        assert!(pass_pt.x >= 320.0 && pass_pt.x <= 2560.0 - 320.0);
    }

    #[test]
    fn test_tc_discard_and_draw_actuation() {
        let mut rng = FastPrng::new(54321);
        let vp = InteractionViewport::new(1920, 1080);
        let scaler = NormalizedInteractionScaler::new(vp);

        // Draw button is centered horizontally between Pass and Flee
        assert!((NormalizedCombatLayout::DRAW_BUTTON.u - 0.50).abs() < 1e-4);
        assert!((NormalizedCombatLayout::DRAW_BUTTON.v - 398.0 / 600.0).abs() < 1e-4);

        // Discard streamer on card 2 of 5 creates right-click intent
        let discard_streamer = CombatActuator::create_discard_streamer(
            &scaler,
            Point2D::new(500.0, 500.0),
            2,
            5,
            &mut rng,
        )
        .expect("Valid discard streamer");
        assert_eq!(discard_streamer.intent(), MotionIntent::Click { button: 2 });

        // Draw streamer creates left-click intent at DRAW_BUTTON
        let draw_streamer =
            CombatActuator::create_draw_streamer(&scaler, Point2D::new(500.0, 500.0), &mut rng)
                .expect("Valid draw streamer");
        assert_eq!(draw_streamer.intent(), MotionIntent::Click { button: 1 });

        // Pet will-cast streamer creates left-click intent at PET_WILL_CAST_BUTTON
        assert!((NormalizedCombatLayout::PET_WILL_CAST_BUTTON.u - 195.0 / 800.0).abs() < 1e-4);
        assert!((NormalizedCombatLayout::PET_WILL_CAST_BUTTON.v - 325.0 / 600.0).abs() < 1e-4);
        let pet_streamer = CombatActuator::create_pet_will_cast_streamer(
            &scaler,
            Point2D::new(500.0, 500.0),
            &mut rng,
        )
        .expect("Valid pet will-cast streamer");
        assert_eq!(pet_streamer.intent(), MotionIntent::Click { button: 1 });
    }
}
