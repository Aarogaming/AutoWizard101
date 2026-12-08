//! Navigation controller: a game-neutral "look, step, watch, assess" loop that decides the
//! next movement from observations. The game pack supplies the function names; the observer
//! supplies the facts.
//!
//! Why: the first Minecraft walk (2026-12-08) held `W` blind and graded it from two frames; the
//! player walked off a ledge and the grader called it "no motion". The owner's direction is that
//! Maelstrom plays like a person:
//! - look where you are going;
//! - act at human pace;
//! - watch while moving, not only before and after.
//!
//! This module owns that decision logic, so every game reuses it instead of a per-game script.
//!
//! Loop (one call to [`NavController::next`] per decision):
//! 1. Not in gameplay -> `Stop` (screen recovery belongs to the caller).
//! 2. Look: a small yaw toward the walking direction; a quarter turn after being stuck.
//! 3. Pause at human pace.
//! 4. Step: hold the forward function with the guard functions held too. Minecraft guards with
//!    Sneak, which stops the player at block edges, so a missed cliff costs a stop, not a fall.
//!    While the step is held, the caller feeds every fresh observation to
//!    [`NavController::abort_hold`], which ends the hold on a height drop, a health drop or a
//!    phase change.
//! 5. Assess against the pre-step observation: a fall (more than [`STEP_DOWN_BLOCKS`]) or damage
//!    stops navigation (fail closed;
//!    a person would stop and look too). No horizontal change counts as stuck, and repeated
//!    stuck steps turn.
//!
//! Position comes from the game's own HUD (`position_hud`). Without a readable position for
//! [`MAX_UNKNOWN_POSITION`] assessments in a row, navigation stops rather than walking blind.
//! An enderman-aware gaze (look at the path, never at the enderman) needs an entity detector and
//! is not built yet.

use maelstrom_core::data_service::{CallSpec, ModuleRegistry};
use serde::{Deserialize, Serialize};

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[CallSpec {
        capability: "platform.control.nav-controller",
        inputs: &["nav-observation"],
        outputs: &["nav-command"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &["platform.vision.position-hud", "platform.learn.human-pace"],
};

/// Assessments without a readable position before navigation stops instead of walking blind.
pub const MAX_UNKNOWN_POSITION: u32 = 3;

/// What the caller observed at one moment.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct NavObs {
    pub t_ms: u64,
    /// The game is in its play phase (HUD gate), not a menu or loading screen.
    pub gameplay: bool,
    /// The game's own coordinates, when readable.
    pub xyz: Option<[i32; 3]>,
    /// Health ratio, when readable.
    pub health: Option<f64>,
}

/// The next thing to do.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum NavCommand {
    /// Relative mouse look in device counts.
    Look { dx: i32, dy: i32 },
    /// Hold `action` for `hold_ms` with every `guards` function held for the whole time.
    Step {
        action: String,
        guards: Vec<String>,
        hold_ms: u64,
    },
    /// Do nothing for `ms` (human pause, settle).
    Wait { ms: u64 },
    /// Navigation ends; the reason is a receipt.
    Stop { reason: String },
}

/// Tunables. `step_hold_ms` and `pause_ms` should come from the owner's demonstration
/// (`human_pace`); the look sizes from the look-calibration stage.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NavConfig {
    pub forward_action: String,
    pub guard_actions: Vec<String>,
    pub step_hold_ms: u64,
    pub pause_ms: u64,
    /// Small yaw between steps (device counts), alternating sign: scanning the path ahead.
    pub scan_yaw: i32,
    /// Turn after being stuck (device counts).
    pub turn_yaw: i32,
    /// Stuck steps in a row before turning.
    pub stuck_before_turn: u32,
    /// Steps in total before navigation ends on its own (a bounded run).
    pub max_steps: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Look,
    Pause,
    Step,
    Assess,
}

/// The controller's state between decisions.
#[derive(Debug, Clone)]
pub struct NavController {
    cfg: NavConfig,
    phase: Phase,
    before_step: Option<NavObs>,
    stuck: u32,
    unknown_position: u32,
    steps: u32,
    scan_sign: i32,
    turn_next: bool,
    /// Horizontal blocks moved, summed over steps (for receipts).
    pub travelled: f64,
}

impl NavController {
    pub fn new(cfg: NavConfig) -> Self {
        Self {
            cfg,
            phase: Phase::Look,
            before_step: None,
            stuck: 0,
            unknown_position: 0,
            steps: 0,
            scan_sign: 1,
            turn_next: false,
            travelled: 0.0,
        }
    }

    /// Steps taken so far.
    pub fn steps(&self) -> u32 {
        self.steps
    }

    /// The next command given the latest fresh observation.
    pub fn next(&mut self, obs: &NavObs) -> NavCommand {
        if !obs.gameplay {
            return stop("not-gameplay");
        }
        match self.phase {
            Phase::Look => {
                self.phase = Phase::Pause;
                let dx = if self.turn_next {
                    self.turn_next = false;
                    self.cfg.turn_yaw
                } else {
                    self.scan_sign = -self.scan_sign;
                    self.scan_sign * self.cfg.scan_yaw
                };
                NavCommand::Look { dx, dy: 0 }
            }
            Phase::Pause => {
                self.phase = Phase::Step;
                NavCommand::Wait {
                    ms: self.cfg.pause_ms,
                }
            }
            Phase::Step => {
                if self.steps >= self.cfg.max_steps {
                    return stop("step-budget");
                }
                self.before_step = Some(*obs);
                self.steps += 1;
                self.phase = Phase::Assess;
                NavCommand::Step {
                    action: self.cfg.forward_action.clone(),
                    guards: self.cfg.guard_actions.clone(),
                    hold_ms: self.cfg.step_hold_ms,
                }
            }
            Phase::Assess => {
                self.phase = Phase::Look;
                let before = self.before_step.take();
                if let Some(reason) = before.and_then(|b| hazard(&b, obs)) {
                    return stop(reason);
                }
                let (Some(b), Some(a)) = (before.and_then(|b| b.xyz), obs.xyz) else {
                    self.unknown_position += 1;
                    if self.unknown_position >= MAX_UNKNOWN_POSITION {
                        return stop("position-unreadable");
                    }
                    return NavCommand::Wait {
                        ms: self.cfg.pause_ms,
                    };
                };
                self.unknown_position = 0;
                let moved = f64::from(a[0] - b[0]).hypot(f64::from(a[2] - b[2]));
                self.travelled += moved;
                if moved < 0.5 {
                    self.stuck += 1;
                    if self.stuck >= self.cfg.stuck_before_turn {
                        self.stuck = 0;
                        self.turn_next = true;
                    }
                } else {
                    self.stuck = 0;
                }
                NavCommand::Wait {
                    ms: self.cfg.pause_ms,
                }
            }
        }
    }

    /// During a held step: should the hold end now? Compares a fresh observation with the one
    /// taken just before the step started.
    pub fn abort_hold(&self, during: &NavObs) -> Option<&'static str> {
        if !during.gameplay {
            return Some("not-gameplay");
        }
        self.before_step.as_ref().and_then(|b| hazard(b, during))
    }
}

/// Height drop (blocks) that is a step, not a fall. Walking down a hill drops one block at a
/// time; stopping on each made navigation stall on ordinary slopes (50 "falls" on the owner's
/// recording, nearly all one-block steps). Minecraft fall damage starts above 3 blocks, and any
/// damage is caught by the health check regardless.
pub const STEP_DOWN_BLOCKS: i32 = 1;

/// A fall (height dropped by more than a step) or damage (health dropped) between two
/// observations.
pub fn hazard(before: &NavObs, now: &NavObs) -> Option<&'static str> {
    if let (Some(b), Some(a)) = (before.xyz, now.xyz) {
        if b[1] - a[1] > STEP_DOWN_BLOCKS {
            return Some("fell");
        }
    }
    if let (Some(b), Some(a)) = (before.health, now.health) {
        if a < b {
            return Some("damaged");
        }
    }
    None
}

fn stop(reason: &str) -> NavCommand {
    NavCommand::Stop {
        reason: reason.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> NavConfig {
        NavConfig {
            forward_action: "MoveForward".into(),
            guard_actions: vec!["Sneak".into()],
            step_hold_ms: 600,
            pause_ms: 1000,
            scan_yaw: 40,
            turn_yaw: 400,
            stuck_before_turn: 2,
            max_steps: 10,
        }
    }

    fn obs(xyz: Option<[i32; 3]>, health: f64) -> NavObs {
        NavObs {
            t_ms: 0,
            gameplay: true,
            xyz,
            health: Some(health),
        }
    }

    /// Runs one look-pause-step-assess cycle; `after` is the post-step observation.
    fn cycle(c: &mut NavController, before: NavObs, after: NavObs) -> Vec<NavCommand> {
        vec![
            c.next(&before),
            c.next(&before),
            c.next(&before),
            c.next(&after),
        ]
    }

    #[test]
    fn a_cycle_looks_pauses_steps_with_guards_and_assesses() {
        let mut c = NavController::new(cfg());
        let here = obs(Some([0, 64, 0]), 1.0);
        let there = obs(Some([1, 64, 1]), 1.0);
        let cmds = cycle(&mut c, here, there);
        assert!(matches!(cmds[0], NavCommand::Look { dx: -40, dy: 0 }));
        assert_eq!(cmds[1], NavCommand::Wait { ms: 1000 });
        assert_eq!(
            cmds[2],
            NavCommand::Step {
                action: "MoveForward".into(),
                guards: vec!["Sneak".into()],
                hold_ms: 600
            }
        );
        assert_eq!(cmds[3], NavCommand::Wait { ms: 1000 });
        assert!((c.travelled - 2f64.sqrt()).abs() < 1e-9);
    }

    #[test]
    fn a_fall_or_damage_stops_and_aborts_the_hold() {
        let mut c = NavController::new(cfg());
        let here = obs(Some([0, 64, 0]), 1.0);
        c.next(&here);
        c.next(&here);
        c.next(&here);
        // During the hold: a one-block step down is walking; two blocks is a fall.
        assert_eq!(c.abort_hold(&obs(Some([1, 63, 0]), 1.0)), None);
        assert_eq!(c.abort_hold(&obs(Some([1, 62, 0]), 1.0)), Some("fell"));
        assert_eq!(c.abort_hold(&obs(Some([1, 64, 0]), 0.9)), Some("damaged"));
        assert_eq!(c.abort_hold(&obs(Some([1, 64, 0]), 1.0)), None);
        assert_eq!(
            c.next(&obs(Some([1, 61, 0]), 0.6)),
            NavCommand::Stop {
                reason: "fell".into()
            }
        );
    }

    #[test]
    fn stuck_steps_turn_and_unknown_position_stops() {
        let mut c = NavController::new(cfg());
        let here = obs(Some([0, 64, 0]), 1.0);
        cycle(&mut c, here, here);
        cycle(&mut c, here, here);
        // Two stuck steps: the next look is the quarter turn.
        assert_eq!(c.next(&here), NavCommand::Look { dx: 400, dy: 0 });
        let mut c = NavController::new(cfg());
        let blind = obs(None, 1.0);
        for _ in 0..MAX_UNKNOWN_POSITION - 1 {
            assert!(matches!(
                cycle(&mut c, blind, blind)[3],
                NavCommand::Wait { .. }
            ));
        }
        assert_eq!(
            cycle(&mut c, blind, blind)[3],
            NavCommand::Stop {
                reason: "position-unreadable".into()
            }
        );
    }

    #[test]
    fn menus_and_budget_stop() {
        let mut c = NavController::new(NavConfig {
            max_steps: 1,
            ..cfg()
        });
        let mut menu = obs(None, 1.0);
        menu.gameplay = false;
        assert_eq!(
            c.next(&menu),
            NavCommand::Stop {
                reason: "not-gameplay".into()
            }
        );
        let here = obs(Some([0, 64, 0]), 1.0);
        cycle(&mut c, here, obs(Some([2, 64, 0]), 1.0));
        c.next(&here);
        c.next(&here);
        assert_eq!(
            c.next(&here),
            NavCommand::Stop {
                reason: "step-budget".into()
            }
        );
    }
}
