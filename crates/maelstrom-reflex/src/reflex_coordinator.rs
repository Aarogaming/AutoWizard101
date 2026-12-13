//! `reflex_coordinator`: Unified autonomous reflex pipeline and actuation coordinator.
//!
//! Orchestrates the end-to-end reflex loop across Maelstrom subsystems:
//! 1. Ingests raw video frames into `SpatialFrameRing`.
//! 2. Zero-copy slices 3x3 panes and evaluates visual quiet, loading fades, vitals,
//!    and combat deck presence via `VisualReflexEngine`.
//! 3. Evaluates runtime dispatch permissions via `DispatchSupervisor` (adhering to the
//!    3000 ms sustained quiet requirement and loading pause latches).
//! 4. Humanely streams piecewise trajectories via `TrajectoryStreamer` while gating
//!    against human takeover and logging interventions into `TakeoverReplayRing`.

use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "reflex.pipeline.coordinate",
        inputs: &["raw-frame", "motion-intent", "supervisor"],
        outputs: &["input-events", "cycle-output"],
        subscribes: &[maelstrom_core::data_service::DataTopic::Governance],
        publishes: &[],
    }],
    calls: &[],
};

use uuid::Uuid;

use maelstrom_core::dispatch_supervisor::{
    DispatchState, DispatchSupervisor, OperatingMode, PauseTrigger,
};
use maelstrom_core::kinematics::{FastPrng, KinematicPlan, Point2D};
use maelstrom_core::normalized_interaction::{
    InteractionViewport, MotionProfile, NormalizedInteractionScaler,
};
use maelstrom_core::trajectory_streamer::{MotionIntent, StreamStep, TrajectoryStreamer};
use maelstrom_core::viewport_grid::{GridPane3x3, NormalizedPoint};
use maelstrom_core::{ControlAction, InputEvent, Intent, ObservationFrame};

use crate::frame_ring::{FrameRingConfig, FrameRingError, SpatialFrameRing};
use crate::pane_subscription::{PaneSlice, PixelFormat};
use crate::replay_ring::{InterventionReason, TakeoverReplayRing};
use crate::visual_reflex::{CombatVisualState, VisualReflexEngine};

/// Configuration for the reflex coordinator pipeline.
#[derive(Debug, Clone)]
pub struct ReflexCoordinatorConfig {
    pub ring_capacity: usize,
    pub replay_capacity: usize,
    pub viewport_width: u32,
    pub viewport_height: u32,
    pub format: PixelFormat,
    pub quiet_threshold: f32,
    pub operating_mode: OperatingMode,
}

impl Default for ReflexCoordinatorConfig {
    fn default() -> Self {
        Self {
            ring_capacity: 4,
            replay_capacity: 1024,
            viewport_width: 1920,
            viewport_height: 1080,
            format: PixelFormat::Bgra8,
            quiet_threshold: 3.0,
            operating_mode: OperatingMode::Normal,
        }
    }
}

/// Output product of a single reflex coordination tick cycle.
#[derive(Debug, Clone, PartialEq)]
pub struct ReflexCycleOutput {
    /// Physical input events to dispatch to the platform / OS layer.
    pub events: Vec<InputEvent>,
    /// Current operational state of the dispatch supervisor.
    pub supervisor_state: DispatchState,
    /// Whether the current scene was classified as an active loading screen.
    pub is_loading: bool,
    /// Whether visual stillness meets the sustained quiet threshold.
    pub is_quiet: bool,
    /// Whether combat UI (spell hand or pass button) is visually detected.
    pub in_combat: bool,
    /// Vitals readings: `(health_fill_ratio, mana_fill_ratio)`.
    pub vitals: (Option<f32>, Option<f32>),
    /// True if human takeover was detected and preempted active automation.
    pub human_takeover: bool,
    /// Whether an actuation trajectory streamer is currently actively in flight.
    pub streamer_active: bool,
}

/// Unified autonomous reflex coordinator.
pub struct ReflexCoordinator {
    config: ReflexCoordinatorConfig,
    frame_ring: SpatialFrameRing,
    visual_engine: VisualReflexEngine,
    supervisor: DispatchSupervisor,
    replay_ring: TakeoverReplayRing,
    scaler: NormalizedInteractionScaler,
    active_streamer: Option<TrajectoryStreamer>,
    rng: FastPrng,
    last_vitals: (Option<f32>, Option<f32>),
    last_combat_state: Option<CombatVisualState>,
    last_loading: bool,
    last_quiet: bool,
    cycle_counter: u64,
}

impl ReflexCoordinator {
    /// Creates a new `ReflexCoordinator` initialized with the given configuration.
    pub fn new(config: ReflexCoordinatorConfig) -> Self {
        let frame_cfg = FrameRingConfig::new(
            config.ring_capacity,
            config.viewport_width,
            config.viewport_height,
            config.format,
        );
        let frame_ring = SpatialFrameRing::new(frame_cfg);
        let visual_engine = VisualReflexEngine::new();
        let supervisor = DispatchSupervisor::new(config.operating_mode);
        let replay_ring = TakeoverReplayRing::new(config.replay_capacity);

        let viewport = InteractionViewport::new(config.viewport_width, config.viewport_height);
        let scaler = NormalizedInteractionScaler::new(viewport);
        let rng = FastPrng::new(54321);

        Self {
            config,
            frame_ring,
            visual_engine,
            supervisor,
            replay_ring,
            scaler,
            active_streamer: None,
            rng,
            last_vitals: (None, None),
            last_combat_state: None,
            last_loading: false,
            last_quiet: true,
            cycle_counter: 0,
        }
    }

    /// Pushes a freshly captured raw frame into the underlying circular spatial ring buffer.
    pub fn push_raw_frame(
        &mut self,
        timestamp_us: u64,
        width: u32,
        height: u32,
        format: PixelFormat,
        buffer: &[u8],
    ) -> Result<u64, FrameRingError> {
        self.frame_ring
            .push_frame(timestamp_us, width, height, format, buffer)
    }

    /// Queues an arbitrary kinematic motion plan into the active trajectory streamer.
    pub fn queue_motion_intent(
        &mut self,
        plan: KinematicPlan,
        intent: MotionIntent,
    ) -> Result<(), &'static str> {
        if !self.supervisor.may_dispatch(true, false) {
            return Err("Dispatch is currently paused or recovering");
        }
        self.active_streamer = Some(TrajectoryStreamer::new(plan, intent));
        Ok(())
    }

    /// Plans and queues a humanized cursor motion and click onto a normalized screen point.
    pub fn queue_normalized_click(
        &mut self,
        target_norm: NormalizedPoint,
        button: u8,
        current_pos: Option<Point2D>,
    ) -> Result<(), &'static str> {
        if !self.supervisor.may_dispatch(true, false) {
            return Err("Dispatch is currently paused or recovering");
        }

        let start_pt = current_pos.unwrap_or_else(|| {
            self.scaler
                .normalized_to_physical(NormalizedPoint::new_clamped(0.5, 0.5))
        });

        let plan = self
            .scaler
            .plan_motion(
                start_pt,
                target_norm,
                MotionProfile::WindMouse,
                &mut self.rng,
            )
            .map_err(|_| "Kinematic motion planning failed")?;

        self.active_streamer = Some(TrajectoryStreamer::new(
            plan,
            MotionIntent::Click { button },
        ));
        Ok(())
    }

    /// Plans and queues a humanized cursor drag between two normalized screen points.
    pub fn queue_normalized_drag(
        &mut self,
        start_norm: NormalizedPoint,
        end_norm: NormalizedPoint,
        button: u8,
    ) -> Result<(), &'static str> {
        if !self.supervisor.may_dispatch(true, false) {
            return Err("Dispatch is currently paused or recovering");
        }

        let plan = self
            .scaler
            .plan_drag(start_norm, end_norm, &mut self.rng)
            .map_err(|_| "Kinematic drag planning failed")?;

        self.active_streamer = Some(TrajectoryStreamer::new(plan, MotionIntent::Drag { button }));
        Ok(())
    }

    /// Advances the reflex coordination cycle by one time step `now_ms` (in milliseconds).
    ///
    /// Evaluates visual cues from the latest spatial frame, updates the dispatch supervisor,
    /// manages human takeover preemption, and steps active actuation trajectories.
    pub fn step_cycle(
        &mut self,
        now_ms: f64,
        is_focused: bool,
        human_mouse_moved: bool,
        verified: bool,
    ) -> ReflexCycleOutput {
        self.cycle_counter += 1;
        let mut events = Vec::new();
        let mut human_takeover = false;

        // 1. Extract visual facts from the latest spatial frame in the ring buffer (zero-copy)
        let _ = self.frame_ring.read_latest(|frame| {
            let width = frame.width();
            let height = frame.height();
            let format = frame.format();
            let buffer = frame.pixel_data();

            // Probe Center pane for visual quiet and loading fades
            let center_bounds = GridPane3x3::Center.normalized_bounds();
            let (cx, cy, cw, ch) = center_bounds.to_pixel_rect(width, height);
            let center_slice = PaneSlice {
                pane: GridPane3x3::Center,
                x: cx,
                y: cy,
                width: cw,
                height: ch,
                parent_width: width,
                format,
                parent_buffer: buffer,
            };
            let center_obs = self.visual_engine.process_pane(&center_slice);
            self.last_quiet = center_obs.motion.is_quiet;
            self.last_loading = center_obs.is_loading;

            // Probe BottomCenter pane for combat deck UI
            let bc_bounds = GridPane3x3::BottomCenter.normalized_bounds();
            let (bcx, bcy, bcw, bch) = bc_bounds.to_pixel_rect(width, height);
            let bc_slice = PaneSlice {
                pane: GridPane3x3::BottomCenter,
                x: bcx,
                y: bcy,
                width: bcw,
                height: bch,
                parent_width: width,
                format,
                parent_buffer: buffer,
            };
            let bc_obs = self.visual_engine.process_pane(&bc_slice);
            self.last_combat_state = bc_obs.combat_state;

            // Probe BottomLeft pane for Health Globe
            let bl_bounds = GridPane3x3::BottomLeft.normalized_bounds();
            let (blx, bly, blw, blh) = bl_bounds.to_pixel_rect(width, height);
            let bl_slice = PaneSlice {
                pane: GridPane3x3::BottomLeft,
                x: blx,
                y: bly,
                width: blw,
                height: blh,
                parent_width: width,
                format,
                parent_buffer: buffer,
            };
            let bl_obs = self.visual_engine.process_pane(&bl_slice);
            let health_fill = bl_obs.vitals_reading.map(|r| r.fill_ratio);

            // Probe BottomRight pane for Mana Globe
            let br_bounds = GridPane3x3::BottomRight.normalized_bounds();
            let (brx, bry, brw, brh) = br_bounds.to_pixel_rect(width, height);
            let br_slice = PaneSlice {
                pane: GridPane3x3::BottomRight,
                x: brx,
                y: bry,
                width: brw,
                height: brh,
                parent_width: width,
                format,
                parent_buffer: buffer,
            };
            let br_obs = self.visual_engine.process_pane(&br_slice);
            let mana_fill = br_obs.vitals_reading.map(|r| r.fill_ratio);

            self.last_vitals = (health_fill, mana_fill);
        });

        // 2. Feed visual and environmental observations into the DispatchSupervisor
        if !is_focused {
            self.supervisor
                .implicit_pause(PauseTrigger::FocusLost, now_ms);
        } else if self.last_loading {
            self.supervisor
                .implicit_pause(PauseTrigger::Loading, now_ms);
        } else if human_mouse_moved {
            self.supervisor
                .implicit_pause(PauseTrigger::MouseActivity, now_ms);
        } else if !verified {
            self.supervisor
                .implicit_pause(PauseTrigger::VerificationLost, now_ms);
        }

        self.supervisor.observe(now_ms, verified, false);
        let may_dispatch = self.supervisor.may_dispatch(verified, false);

        // 3. Handle human takeover during an active trajectory stream
        if human_mouse_moved && self.active_streamer.is_some() {
            human_takeover = true;
            if let Some(mut streamer) = self.active_streamer.take() {
                // Fail-safe cleanup: cancel streamer and emit emergency button release
                events.extend(streamer.cancel());

                // Log human intervention telemetry into the DAgger replay ring
                let intent = Intent {
                    id: Uuid::new_v4(),
                    card_id: Uuid::new_v4(),
                    name: String::from("TrajectoryStreaming"),
                    target_description: String::from("Mouse actuation in progress"),
                    required_confidence: 0.8,
                };
                let obs = ObservationFrame {
                    timestamp_ms: now_ms as u64,
                    ..Default::default()
                };
                let _ = self.replay_ring.record(
                    (now_ms * 1000.0) as u64,
                    intent,
                    obs,
                    Some(ControlAction::NoOp),
                    ControlAction::NoOp,
                    1.0,
                    InterventionReason::HumanTakeover,
                );
            }
        }

        // 4. Actuation stepping (only permitted when supervisor allows dispatch)
        if may_dispatch {
            if let Some(mut streamer) = self.active_streamer.take() {
                let step = streamer.step(now_ms, &self.supervisor, verified, false);
                match step {
                    StreamStep::Events(stream_events) => {
                        events.extend(stream_events);
                        self.active_streamer = Some(streamer);
                    }
                    StreamStep::Completed { .. } => {
                        // Stream finished cleanly
                    }
                    StreamStep::Paused { .. } => {
                        self.active_streamer = Some(streamer);
                    }
                    StreamStep::Cancelled => {
                        // Stream cancelled
                    }
                }
            }
        } else {
            // Dispatch is paused or recovering: ensure fail-safe release if streamer is holding down
            if let Some(ref mut streamer) = self.active_streamer {
                if streamer.is_button_down() {
                    events.extend(streamer.cancel());
                }
            }
        }

        let in_combat = self
            .last_combat_state
            .as_ref()
            .map(|c| c.deck_visible)
            .unwrap_or(false);

        ReflexCycleOutput {
            events,
            supervisor_state: self.supervisor.state(),
            is_loading: self.last_loading,
            is_quiet: self.last_quiet,
            in_combat,
            vitals: self.last_vitals,
            human_takeover,
            streamer_active: self.active_streamer.is_some(),
        }
    }

    #[inline]
    pub fn config(&self) -> &ReflexCoordinatorConfig {
        &self.config
    }

    #[inline]
    pub fn supervisor(&self) -> &DispatchSupervisor {
        &self.supervisor
    }

    #[inline]
    pub fn supervisor_mut(&mut self) -> &mut DispatchSupervisor {
        &mut self.supervisor
    }

    #[inline]
    pub fn replay_ring(&self) -> &TakeoverReplayRing {
        &self.replay_ring
    }

    #[inline]
    pub fn scaler(&self) -> &NormalizedInteractionScaler {
        &self.scaler
    }

    #[inline]
    pub fn latest_vitals(&self) -> (Option<f32>, Option<f32>) {
        self.last_vitals
    }

    #[inline]
    pub fn is_in_combat(&self) -> bool {
        self.last_combat_state
            .as_ref()
            .map(|c| c.deck_visible)
            .unwrap_or(false)
    }

    #[inline]
    pub fn cycle_counter(&self) -> u64 {
        self.cycle_counter
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn create_test_frame(
        width: u32,
        height: u32,
        format: PixelFormat,
        fill_color: (u8, u8, u8),
    ) -> Vec<u8> {
        let bpp = format.bytes_per_pixel();
        let mut buf = vec![0u8; width as usize * height as usize * bpp];
        for y in 0..height as usize {
            for x in 0..width as usize {
                let offset = (y * width as usize + x) * bpp;
                match format {
                    PixelFormat::Bgra8 => {
                        buf[offset] = fill_color.2;
                        buf[offset + 1] = fill_color.1;
                        buf[offset + 2] = fill_color.0;
                        buf[offset + 3] = 255;
                    }
                    PixelFormat::Rgba8 => {
                        buf[offset] = fill_color.0;
                        buf[offset + 1] = fill_color.1;
                        buf[offset + 2] = fill_color.2;
                        buf[offset + 3] = 255;
                    }
                    PixelFormat::Rgb8 => {
                        buf[offset] = fill_color.0;
                        buf[offset + 1] = fill_color.1;
                        buf[offset + 2] = fill_color.2;
                    }
                }
            }
        }
        buf
    }

    #[test]
    fn test_coordinator_initialization_and_defaults() {
        let config = ReflexCoordinatorConfig::default();
        let coordinator = ReflexCoordinator::new(config);

        assert_eq!(coordinator.supervisor().state(), DispatchState::Idle);
        assert_eq!(coordinator.cycle_counter(), 0);
        assert!(!coordinator.is_in_combat());
        assert_eq!(coordinator.latest_vitals(), (None, None));
    }

    #[test]
    fn test_coordinator_cycle_with_static_frame() {
        let mut coordinator = ReflexCoordinator::new(ReflexCoordinatorConfig::default());
        coordinator.supervisor_mut().start(0.0);

        let frame_buf = create_test_frame(300, 300, PixelFormat::Bgra8, (120, 120, 120));
        coordinator
            .push_raw_frame(0, 300, 300, PixelFormat::Bgra8, &frame_buf)
            .unwrap();

        // Step 1: registers baseline
        let out1 = coordinator.step_cycle(0.0, true, false, true);
        assert!(out1.is_quiet);
        assert!(!out1.is_loading);
        assert_eq!(out1.supervisor_state, DispatchState::Running);

        // Step 2: static frame remains quiet and running
        let out2 = coordinator.step_cycle(100.0, true, false, true);
        assert!(out2.is_quiet);
        assert_eq!(out2.supervisor_state, DispatchState::Running);
    }

    #[test]
    fn test_coordinator_loading_screen_pauses_dispatch() {
        let mut coordinator = ReflexCoordinator::new(ReflexCoordinatorConfig::default());
        coordinator.supervisor_mut().start(0.0);

        // Dark black frame simulates loading screen
        let black_buf = create_test_frame(300, 300, PixelFormat::Bgra8, (5, 5, 5));
        coordinator
            .push_raw_frame(0, 300, 300, PixelFormat::Bgra8, &black_buf)
            .unwrap();

        let out = coordinator.step_cycle(0.0, true, false, true);
        assert!(out.is_loading);
        assert_eq!(out.supervisor_state, DispatchState::ImplicitlyPaused);
    }

    #[test]
    fn test_coordinator_motion_queue_and_streaming() {
        let mut coordinator = ReflexCoordinator::new(ReflexCoordinatorConfig::default());
        coordinator.supervisor_mut().start(0.0);

        // Normal scene
        let frame_buf = create_test_frame(300, 300, PixelFormat::Bgra8, (150, 150, 150));
        coordinator
            .push_raw_frame(0, 300, 300, PixelFormat::Bgra8, &frame_buf)
            .unwrap();

        // Establish quiet and running
        let _ = coordinator.step_cycle(0.0, true, false, true);

        // Queue click on center of screen
        coordinator
            .queue_normalized_click(NormalizedPoint::new_clamped(0.5, 0.5), 1, None)
            .unwrap();

        // Step cycle should stream events
        let out = coordinator.step_cycle(10.0, true, false, true);
        assert!(out.streamer_active);
        assert!(!out.events.is_empty());
        assert!(matches!(out.events[0], InputEvent::MouseMove { .. }));
    }

    #[test]
    fn test_coordinator_human_takeover_preempts_streamer_and_records_replay() {
        let mut coordinator = ReflexCoordinator::new(ReflexCoordinatorConfig::default());
        coordinator.supervisor_mut().start(0.0);

        let frame_buf = create_test_frame(300, 300, PixelFormat::Bgra8, (150, 150, 150));
        coordinator
            .push_raw_frame(0, 300, 300, PixelFormat::Bgra8, &frame_buf)
            .unwrap();

        let _ = coordinator.step_cycle(0.0, true, false, true);

        // Queue click
        coordinator
            .queue_normalized_click(NormalizedPoint::new_clamped(0.5, 0.5), 1, None)
            .unwrap();

        // Human moves mouse! Takeover triggered
        let out = coordinator.step_cycle(50.0, true, true, true);
        assert!(out.human_takeover);
        assert!(!out.streamer_active);
        assert_eq!(coordinator.replay_ring().len(), 1);
        assert_eq!(
            coordinator.replay_ring().metrics().interventions_recorded,
            1
        );
    }
}
