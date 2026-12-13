//! `dodge_world`: deterministic model of the private Dodge test game, for the multi-game DST.
//!
//! # What it owns
//! A seeded, tick-stepped copy of the game rules of the private Dodge test copy (Godot's MIT
//! "Dodge the Creeps" demo, 480x720), so the soak harness can feed a policy's key choice back
//! into a world that responds to it (roadmap O2.1). It holds no game assets and reads nothing
//! from a live game.
//!
//! # Where the numbers come from
//! Rules were read from the test copy's scenes (`player.tscn`, `mob.tscn`, `main.tscn`,
//! `main.gd`) and then checked against 200 recorded runs' `evaluation-audit.jsonl` (2026-12-02):
//! - one tick = 1/120 s; player moves exactly 400/120 px per tick, normalized 8-way, clamped
//!   to the window (measured median 3.3333 px/tick, p05 = p95);
//! - mobs keep their velocity apart from linear damping of 0.1/s (Godot's default; measured
//!   speed log-decay -0.1000/s, constant-velocity residual 0.035 px median over a row);
//! - first mob at tick 300 (2 s start timer + 0.5 s mob timer; measured 302), then one every
//!   0.5 s from a uniform point on the window border, heading inward +-45 deg at 150-250 px/s;
//! - collision shapes: player capsule r 27, total height 68, vertical; mob capsule r 37, total
//!   height 100, along its heading. Contact when the capsules touch.
//! - score: +1 per second after the 2 s start.
//!
//! # Known limits (measured by `tests/dodge_world_calibration.rs`, 200 recorded deaths)
//! Mob motion with damping reproduces the recorded positions (median 0.002 px). The capsule
//! contact rule puts the hit in the recorded audit row in 140 of 200 runs; 18 are early (a near
//! miss counted as a hit) and 42 are missed (for example a mob spawned onto the player between
//! rows, or a ~2 px shape difference). Treat survival numbers from this model as approximate,
//! not as game scores. Mob spawn positions and speeds follow the scene rules but were not
//! checked against recordings.
//!
//! # Failure behavior
//! Pure computation with no I/O. Non-finite inputs cannot arise: all state is produced here
//! from the seed and the bounded move direction.

use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "platform.test.dodge-model",
        inputs: &["rules", "actions"],
        outputs: &["world-state"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

/// Window and rule constants of the private Dodge test copy (see the module header).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DodgeRules {
    pub width: f64,
    pub height: f64,
    pub tick_hz: f64,
    pub player_speed: f64,
    pub player_start: (f64, f64),
    /// Ticks before the first mob timer starts (2 s start timer).
    pub start_delay_ticks: u32,
    /// Ticks between mobs (0.5 s mob timer).
    pub spawn_interval_ticks: u32,
    pub mob_speed_min: f64,
    pub mob_speed_max: f64,
    /// Godot default linear damping, per second.
    pub linear_damp: f64,
    pub player_radius: f64,
    /// Half of the capsule's straight segment: total height / 2 - radius.
    pub player_half_segment: f64,
    pub mob_radius: f64,
    pub mob_half_segment: f64,
    /// A mob is removed once its centre is this far outside the window (Godot's default
    /// `VisibleOnScreenNotifier2D` rect is 20x20 around the centre).
    pub offscreen_margin: f64,
}

impl Default for DodgeRules {
    fn default() -> Self {
        Self {
            width: 480.0,
            height: 720.0,
            tick_hz: 120.0,
            player_speed: 400.0,
            player_start: (240.0, 450.0),
            start_delay_ticks: 240,
            spawn_interval_ticks: 60,
            mob_speed_min: 150.0,
            mob_speed_max: 250.0,
            linear_damp: 0.1,
            player_radius: 27.0,
            player_half_segment: 7.0,
            mob_radius: 37.0,
            mob_half_segment: 13.0,
            offscreen_margin: 10.0,
        }
    }
}

/// One mob: centre position and velocity in pixels and pixels per second.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DodgeMob {
    pub x: f64,
    pub y: f64,
    pub vx: f64,
    pub vy: f64,
}

/// Seeded, tick-stepped Dodge world.
#[derive(Debug, Clone)]
pub struct DodgeWorld {
    rules: DodgeRules,
    rng: u64,
    tick: u32,
    player: (f64, f64),
    mobs: Vec<DodgeMob>,
    alive: bool,
}

impl DodgeWorld {
    /// New game at tick 0 with the player at the start position.
    pub fn new(rules: DodgeRules, seed: u64) -> Self {
        Self {
            rules,
            rng: if seed == 0 {
                0x9E37_79B9_7F4A_7C15
            } else {
                seed
            },
            tick: 0,
            player: rules.player_start,
            mobs: Vec::new(),
            alive: true,
        }
    }

    pub fn tick(&self) -> u32 {
        self.tick
    }
    pub fn alive(&self) -> bool {
        self.alive
    }
    pub fn player(&self) -> (f64, f64) {
        self.player
    }
    pub fn mobs(&self) -> &[DodgeMob] {
        &self.mobs
    }

    /// Score shown by the game: whole seconds since the start timer ended.
    pub fn score(&self) -> u32 {
        self.tick.saturating_sub(self.rules.start_delay_ticks) / self.rules.tick_hz as u32
    }

    fn next_unit(&mut self) -> f64 {
        // xorshift64; top 53 bits as a uniform value in [0, 1).
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 7;
        self.rng ^= self.rng << 17;
        (self.rng >> 11) as f64 / (1u64 << 53) as f64
    }

    fn spawn_mob(&mut self) {
        let (w, h) = (self.rules.width, self.rules.height);
        // Border path clockwise from the top-left corner; heading is the path direction + 90 deg.
        use core::f64::consts::{FRAC_PI_2, PI};
        let d = self.next_unit() * 2.0 * (w + h);
        let (x, y, base) = if d < w {
            (d, 0.0, FRAC_PI_2)
        } else if d < w + h {
            (w, d - w, PI)
        } else if d < 2.0 * w + h {
            (w - (d - w - h), h, 1.5 * PI)
        } else {
            (0.0, h - (d - 2.0 * w - h), 0.0)
        };
        let heading = base + (self.next_unit() - 0.5) * core::f64::consts::FRAC_PI_2;
        let speed = self.rules.mob_speed_min
            + self.next_unit() * (self.rules.mob_speed_max - self.rules.mob_speed_min);
        self.mobs.push(DodgeMob {
            x,
            y,
            vx: speed * heading.cos(),
            vy: speed * heading.sin(),
        });
    }

    /// Advances one tick with the held direction (`dx`, `dy` in -1..=1 each; 0,0 = no key).
    /// Does nothing after the player has been hit.
    pub fn step(&mut self, dx: i8, dy: i8) {
        if !self.alive {
            return;
        }
        let r = self.rules;
        let dt = 1.0 / r.tick_hz;
        self.tick += 1;
        let (fx, fy) = (f64::from(dx.signum()), f64::from(dy.signum()));
        let len = fx.hypot(fy);
        if len > 0.0 {
            self.player.0 = (self.player.0 + fx / len * r.player_speed * dt).clamp(0.0, r.width);
            self.player.1 = (self.player.1 + fy / len * r.player_speed * dt).clamp(0.0, r.height);
        }
        for m in &mut self.mobs {
            advance_mob(&r, m);
        }
        let margin = r.offscreen_margin;
        self.mobs.retain(|m| {
            m.x >= -margin && m.x <= r.width + margin && m.y >= -margin && m.y <= r.height + margin
        });
        let first_spawn = r.start_delay_ticks + r.spawn_interval_ticks;
        if self.tick >= first_spawn && (self.tick - first_spawn) % r.spawn_interval_ticks == 0 {
            self.spawn_mob();
        }
        if self
            .mobs
            .iter()
            .any(|m| capsule_separation(&r, self.player, m) <= 0.0)
        {
            self.alive = false;
        }
    }

    /// Side of the nearest mob relative to the player: -1 left, +1 right, 0 none on screen.
    pub fn nearest_threat_side(&self) -> i32 {
        let (px, py) = self.player;
        self.mobs
            .iter()
            .min_by(|a, b| {
                (a.x - px)
                    .hypot(a.y - py)
                    .total_cmp(&(b.x - px).hypot(b.y - py))
            })
            .map_or(0, |m| if m.x < px { -1 } else { 1 })
    }
}

/// Advances one mob by one tick: damping, then constant-velocity motion.
pub fn advance_mob(rules: &DodgeRules, mob: &mut DodgeMob) {
    let dt = 1.0 / rules.tick_hz;
    let damp = (1.0 - rules.linear_damp * dt).max(0.0);
    mob.vx *= damp;
    mob.vy *= damp;
    mob.x += mob.vx * dt;
    mob.y += mob.vy * dt;
}

/// Gap in pixels between the player capsule and a mob capsule (<= 0 means touching).
pub fn capsule_separation(rules: &DodgeRules, player: (f64, f64), mob: &DodgeMob) -> f64 {
    let (px, py) = player;
    let p1 = (px, py - rules.player_half_segment);
    let q1 = (px, py + rules.player_half_segment);
    let speed = mob.vx.hypot(mob.vy);
    let (ux, uy) = if speed > 0.0 {
        (mob.vx / speed, mob.vy / speed)
    } else {
        (1.0, 0.0)
    };
    let h = rules.mob_half_segment;
    let p2 = (mob.x - ux * h, mob.y - uy * h);
    let q2 = (mob.x + ux * h, mob.y + uy * h);
    segment_distance(p1, q1, p2, q2) - rules.player_radius - rules.mob_radius
}

/// Closest distance between segments `p1q1` and `p2q2` (both non-degenerate here).
fn segment_distance(p1: (f64, f64), q1: (f64, f64), p2: (f64, f64), q2: (f64, f64)) -> f64 {
    let d1 = (q1.0 - p1.0, q1.1 - p1.1);
    let d2 = (q2.0 - p2.0, q2.1 - p2.1);
    let r = (p1.0 - p2.0, p1.1 - p2.1);
    let a = d1.0 * d1.0 + d1.1 * d1.1;
    let e = d2.0 * d2.0 + d2.1 * d2.1;
    let f = d2.0 * r.0 + d2.1 * r.1;
    let c = d1.0 * r.0 + d1.1 * r.1;
    let b = d1.0 * d2.0 + d1.1 * d2.1;
    let den = a * e - b * b;
    let mut s = if den > 1e-12 {
        ((b * f - c * e) / den).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let mut t = (b * s + f) / e;
    if t < 0.0 {
        t = 0.0;
        s = (-c / a).clamp(0.0, 1.0);
    } else if t > 1.0 {
        t = 1.0;
        s = ((b - c) / a).clamp(0.0, 1.0);
    }
    let c1 = (p1.0 + d1.0 * s, p1.1 + d1.1 * s);
    let c2 = (p2.0 + d2.0 * t, p2.1 + d2.1 * t);
    (c1.0 - c2.0).hypot(c1.1 - c2.1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn player_moves_400_px_per_second_normalized_and_clamped() {
        let mut w = DodgeWorld::new(DodgeRules::default(), 1);
        for _ in 0..120 {
            w.step(1, 0);
        }
        assert!(
            (w.player().0 - 480.0).abs() < 1e-9,
            "clamped at the right edge"
        );
        let mut w = DodgeWorld::new(DodgeRules::default(), 1);
        for _ in 0..12 {
            w.step(1, -1);
        }
        let (x, y) = w.player();
        let moved = (x - 240.0).hypot(y - 450.0);
        assert!((moved - 40.0).abs() < 1e-9, "diagonal moved {moved}");
    }

    #[test]
    fn mobs_spawn_from_tick_300_inward_within_speed_range_and_damp() {
        let mut w = DodgeWorld::new(DodgeRules::default(), 7);
        for _ in 0..299 {
            w.step(0, 0);
        }
        assert!(w.mobs().is_empty());
        w.step(0, 0);
        assert_eq!(w.mobs().len(), 1);
        let m = w.mobs()[0];
        let speed = m.vx.hypot(m.vy);
        assert!((150.0..=250.0).contains(&speed));
        // Heading points into the window from the border point.
        let (cx, cy) = (240.0 - m.x, 360.0 - m.y);
        assert!(m.vx * cx + m.vy * cy > 0.0, "mob heads inward");
        let mut solo = DodgeWorld::new(DodgeRules::default(), 7);
        solo.mobs.push(DodgeMob {
            x: -1000.0,
            y: -1000.0,
            vx: 200.0,
            vy: 0.0,
        });
        solo.rules.offscreen_margin = f64::INFINITY;
        for _ in 0..120 {
            solo.step(0, 0);
        }
        let ratio = solo.mobs()[0].vx / 200.0;
        assert!(
            (ratio - (-0.1f64).exp()).abs() < 1e-3,
            "damping ratio {ratio}"
        );
    }

    #[test]
    fn same_seed_replays_identically_and_contact_ends_the_game() {
        let run = |seed| {
            let mut w = DodgeWorld::new(DodgeRules::default(), seed);
            while w.alive() && w.tick() < 120 * 120 {
                w.step(0, 0);
            }
            (w.tick(), w.score())
        };
        assert_eq!(run(42), run(42));
        let (ticks, _) = run(42);
        assert!(ticks < 120 * 120, "an idle player is eventually hit");
        let r = DodgeRules::default();
        let touching = DodgeMob {
            x: 240.0 + 63.9,
            y: 450.0,
            vx: 0.0,
            vy: 200.0,
        };
        // Mob axis vertical, side by side with the player: gap = 63.9 - 64.
        assert!(capsule_separation(&r, (240.0, 450.0), &touching) < 0.0);
    }

    /// Survival in ticks for a policy choosing a direction every 8 ticks, capped at 120 s.
    fn survival(seed: u64, policy: impl Fn(&DodgeWorld) -> (i8, i8)) -> u32 {
        let mut w = DodgeWorld::new(DodgeRules::default(), seed);
        while w.alive() && w.tick() < 120 * 120 {
            let (dx, dy) = policy(&w);
            for _ in 0..8 {
                w.step(dx, dy);
            }
        }
        w.tick()
    }

    /// Moves directly away from the nearest mob within `range` px, else toward the centre.
    fn escape(w: &DodgeWorld) -> (i8, i8) {
        let (px, py) = w.player();
        let near = w
            .mobs()
            .iter()
            .map(|m| ((m.x - px).hypot(m.y - py), m))
            .filter(|(d, _)| *d < 160.0)
            .min_by(|a, b| a.0.total_cmp(&b.0));
        let sign = |v: f64| {
            if v > 8.0 {
                1
            } else if v < -8.0 {
                -1
            } else {
                0
            }
        };
        match near {
            Some((_, m)) => (sign(px - m.x), sign(py - m.y)),
            None => (sign(240.0 - px), sign(360.0 - py)),
        }
    }

    #[test]
    fn the_world_rewards_moving_away_from_mobs() {
        let seeds: Vec<u64> = (1..=60).collect();
        let mean = |f: &dyn Fn(u64) -> u32| {
            seeds.iter().map(|&s| f64::from(f(s))).sum::<f64>() / seeds.len() as f64 / 120.0
        };
        let idle = mean(&|s| survival(s, |_| (0, 0)));
        let lateral = mean(&|s| {
            survival(s, |w| match w.nearest_threat_side() {
                -1 => (1, 0),
                1 => (-1, 0),
                _ => (0, 0),
            })
        });
        let away = mean(&|s| survival(s, escape));
        println!(
            "mean survival over 60 seeds: idle {idle:.1} s, lateral {lateral:.1} s, escape {away:.1} s"
        );
        // Measured 2026-12-02: idle 5.5 s, lateral 7.0 s, escape 10.8 s.
        assert!(
            lateral > idle,
            "lateral dodge {lateral:.1} vs idle {idle:.1}"
        );
        assert!(away > 1.6 * idle, "escape {away:.1} vs idle {idle:.1}");
    }

    #[test]
    fn dropped_clicks_do_not_collapse_play_for_simple_policies() {
        // Every `drop_every`-th action is lost (the key never reaches the game), as in the DST.
        let with_drops = |seed: u64, drop_every: u32, policy: fn(&DodgeWorld) -> (i8, i8)| {
            let mut w = DodgeWorld::new(DodgeRules::default(), seed);
            let mut action = 0u32;
            while w.alive() && w.tick() < 120 * 120 {
                action += 1;
                let (dx, dy) = if drop_every > 0 && action % drop_every == 0 {
                    (0, 0)
                } else {
                    policy(&w)
                };
                for _ in 0..8 {
                    w.step(dx, dy);
                }
            }
            f64::from(w.tick()) / 120.0
        };
        fn lateral(w: &DodgeWorld) -> (i8, i8) {
            match w.nearest_threat_side() {
                -1 => (1, 0),
                1 => (-1, 0),
                _ => (0, 0),
            }
        }
        let mean = |drop_every: u32, policy: fn(&DodgeWorld) -> (i8, i8)| {
            (1..=60u64)
                .map(|s| with_drops(s, drop_every, policy))
                .sum::<f64>()
                / 60.0
        };
        let (lat_clean, lat_drop) = (mean(0, lateral), mean(10, lateral));
        let (esc_clean, esc_drop10, esc_drop3) =
            (mean(0, escape), mean(10, escape), mean(3, escape));
        println!(
            "60 seeds: lateral clean {lat_clean:.2} s, 10% dropped {lat_drop:.2} s; escape clean              {esc_clean:.2} s, 10% dropped {esc_drop10:.2} s, 33% dropped {esc_drop3:.2} s"
        );
        // Measured 2026-12-02: lateral 6.99 / 7.13 s; escape 10.82 / 12.14 / 11.89 s. Dropped
        // moves did not cost survival for either rule: the lateral rule's moves barely matter,
        // and the escape rule over-moves, so pauses slightly help it. The DST therefore checks
        // only that dropped clicks leave no key held, and this test that losing moves never
        // collapses play (within 20% of the clean run).
        for (clean, dropped) in [
            (lat_clean, lat_drop),
            (esc_clean, esc_drop10),
            (esc_clean, esc_drop3),
        ] {
            assert!(
                dropped > 0.8 * clean,
                "dropped {dropped:.2} vs clean {clean:.2}"
            );
        }
    }
}
