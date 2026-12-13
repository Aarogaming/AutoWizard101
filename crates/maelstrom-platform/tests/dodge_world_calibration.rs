//! Checks `dodge_world`'s rules against recorded games (roadmap O2.1).
//!
//! `fixtures/dodge-world-deaths.txt` holds, for 200 recorded private WSL Dodge runs, the two
//! audit rows before the player was hit and the first row after. The test replays each run
//! tick by tick with the model's mob physics (from the earlier row's recorded state) and the
//! player moving in a straight line between recorded positions, then asks two questions:
//! 1. Do mobs end up where the game put them? (motion and damping)
//! 2. Does the capsule contact rule put the hit in the same row as the game?
//!
//! Measured 2026-12-02 on this fixture: see the printed figures and the thresholds below. The
//! contact rule is approximate (module header of `dodge_world`), so survival numbers from the
//! model are not game scores.

use maelstrom_platform::dodge_world::{advance_mob, capsule_separation, DodgeMob, DodgeRules};

const FIXTURE: &str = include_str!("fixtures/dodge-world-deaths.txt");

struct Row {
    ticks: u32,
    alive: bool,
    player: (f64, f64),
    mobs: Vec<DodgeMob>,
}

fn parse() -> Vec<Vec<Row>> {
    let mut runs: Vec<Vec<Row>> = Vec::new();
    for line in FIXTURE.lines() {
        let f: Vec<&str> = line.split_whitespace().collect();
        let n = |i: usize| -> f64 { f[i].parse().expect("fixture number") };
        match f.first().copied() {
            Some("S") => runs.push(Vec::new()),
            Some("R") => runs.last_mut().expect("S before R").push(Row {
                ticks: f[1].parse().expect("ticks"),
                alive: f[2] == "1",
                player: (n(3), n(4)),
                mobs: Vec::new(),
            }),
            Some("M") => runs
                .last_mut()
                .and_then(|r| r.last_mut())
                .expect("R before M")
                .mobs
                .push(DodgeMob {
                    x: n(1),
                    y: n(2),
                    vx: n(3),
                    vy: n(4),
                }),
            _ => {}
        }
    }
    runs
}

#[test]
fn dodge_world_rules_match_recorded_games() {
    let rules = DodgeRules::default();
    let runs = parse();
    assert_eq!(runs.len(), 200, "fixture holds 200 recorded deaths");
    let mut residuals = Vec::new();
    let (mut exact, mut early, mut missed) = (0usize, 0usize, 0usize);
    for rows in &runs {
        assert_eq!(rows.len(), 3);
        assert!(rows[0].alive && rows[1].alive && !rows[2].alive);
        let mut predicted_row: Option<usize> = None;
        for k in 1..rows.len() {
            let (a, b) = (&rows[k - 1], &rows[k]);
            let n = b.ticks - a.ticks;
            let mut mobs = a.mobs.clone();
            for s in 1..=n {
                for m in &mut mobs {
                    advance_mob(&rules, m);
                }
                let f = f64::from(s) / f64::from(n);
                let p = (
                    a.player.0 + (b.player.0 - a.player.0) * f,
                    a.player.1 + (b.player.1 - a.player.1) * f,
                );
                if predicted_row.is_none()
                    && mobs.iter().any(|m| capsule_separation(&rules, p, m) <= 0.0)
                {
                    predicted_row = Some(k);
                }
            }
            // Motion: each propagated mob against the nearest recorded mob in the next row.
            for m in &mobs {
                let d = b
                    .mobs
                    .iter()
                    .map(|r| (r.x - m.x).hypot(r.y - m.y))
                    .fold(f64::INFINITY, f64::min);
                if d < 20.0 {
                    residuals.push(d);
                }
            }
        }
        match predicted_row {
            Some(2) => exact += 1,
            Some(_) => early += 1,
            None => missed += 1,
        }
    }
    residuals.sort_by(f64::total_cmp);
    let median = residuals[residuals.len() / 2];
    let p99 = residuals[residuals.len() * 99 / 100];
    println!(
        "mob motion residual over {} matches: median {median:.3} px, p99 {p99:.3} px",
        residuals.len()
    );
    println!(
        "hit row: exact {exact}, early {early}, missed {missed} of {}",
        runs.len()
    );
    // Positions in the fixture are rounded to 0.001 px.
    assert!(median < 0.05 && p99 < 0.2, "mob motion and damping");
    let exact_rate = exact as f64 / runs.len() as f64;
    assert!(
        exact_rate > 0.55,
        "contact rule names the hit row in {exact_rate:.2} of runs"
    );
    assert!(
        exact > 2 * missed,
        "contact rule misses too many hits ({missed})"
    );
}
