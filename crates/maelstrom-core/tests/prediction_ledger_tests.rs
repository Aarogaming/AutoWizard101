//! Tests for `prediction_ledger` (`PROP-PREDICTION-LEDGER-01`): commitment, capacity,
//! resolution, the two baselines, the skill verdict and evidence credit.

use maelstrom_core::function_conditions::FunctionConditions;
use maelstrom_core::prediction_ledger::{
    LedgerConfig, LedgerError, PredictionLedger, PredictionRequest, SkillStatus, TagEvent,
};
use maelstrom_core::tag_db::TagDatabase;

const TAG: &str = "/world/coin#obs.flip";

fn req(predictor: &str, event: TagEvent, p: f64, basis: &[&str]) -> PredictionRequest {
    PredictionRequest {
        predictor: predictor.into(),
        tag: TAG.into(),
        event,
        horizon_ms: 100,
        probability: p,
        basis: basis.iter().map(|b| (*b).to_string()).collect(),
    }
}

/// Deterministic LCG (Numerical Recipes constants) so outcomes repeat run to run.
struct Lcg(u64);
impl Lcg {
    fn next_unit(&mut self) -> f64 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223) & 0xFFFF_FFFF;
        self.0 as f64 / 4_294_967_296.0
    }
}

#[test]
fn commitment_detects_an_edit_after_commit() {
    let mut ledger = PredictionLedger::default();
    let mut tags = TagDatabase::new();
    tags.set_tag(TAG, 1.0);
    ledger
        .commit(req("a", TagEvent::Present, 0.7, &["seen"]), 0, &tags)
        .expect("room");
    let mut p = ledger.open()[0].clone();
    assert_eq!(PredictionLedger::commitment_of(&p), p.commitment);
    p.request.probability = 0.99;
    assert_ne!(PredictionLedger::commitment_of(&p), p.commitment);
}

#[test]
fn invalid_requests_are_refused() {
    let mut ledger = PredictionLedger::default();
    let tags = TagDatabase::new();
    for bad in [
        req("a", TagEvent::Present, 1.5, &[]),
        req("a", TagEvent::Present, f64::NAN, &[]),
        req("", TagEvent::Present, 0.5, &[]),
        req("a", TagEvent::AtLeast(f64::INFINITY), 0.5, &[]),
        PredictionRequest {
            horizon_ms: 0,
            ..req("a", TagEvent::Present, 0.5, &[])
        },
    ] {
        assert!(matches!(
            ledger.commit(bad, 0, &tags),
            Err(LedgerError::Invalid(_))
        ));
    }
    assert!(ledger.open().is_empty());
}

#[test]
fn capacity_starts_at_four_and_grows_only_with_demand_and_headroom() {
    let mut ledger = PredictionLedger::default();
    let tags = TagDatabase::new();
    assert_eq!(ledger.capacity(), 4);
    for _ in 0..4 {
        ledger
            .commit(req("a", TagEvent::Absent, 0.9, &[]), 0, &tags)
            .expect("room");
    }
    assert_eq!(
        ledger.commit(req("a", TagEvent::Absent, 0.9, &[]), 0, &tags),
        Err(LedgerError::AtCapacity)
    );
    // Demand but no headroom: stays at the floor.
    assert_eq!(ledger.adapt_capacity(0.1), 4);
    assert_eq!(
        ledger.commit(req("a", TagEvent::Absent, 0.9, &[]), 0, &tags),
        Err(LedgerError::AtCapacity)
    );
    // Demand and headroom: grows by one, and the refusal count resets.
    assert_eq!(ledger.adapt_capacity(0.8), 5);
    assert_eq!(ledger.report().refused_at_capacity, 0);
    // Headroom without demand: no growth.
    assert_eq!(ledger.adapt_capacity(0.8), 5);
    // Short on time: shrinks back toward the floor.
    assert_eq!(ledger.adapt_capacity(0.05), 4);
    assert_eq!(ledger.adapt_capacity(f64::NAN), 4);
}

#[test]
fn capacity_never_exceeds_the_cap() {
    let mut ledger = PredictionLedger::new(LedgerConfig {
        min_capacity: 1,
        max_capacity: 2,
        ..LedgerConfig::default()
    });
    let tags = TagDatabase::new();
    for _ in 0..5 {
        let _ = ledger.commit(req("a", TagEvent::Absent, 0.9, &[]), 0, &tags);
        let _ = ledger.commit(req("a", TagEvent::Absent, 0.9, &[]), 0, &tags);
        let _ = ledger.commit(req("a", TagEvent::Absent, 0.9, &[]), 0, &tags);
        ledger.adapt_capacity(1.0);
    }
    assert_eq!(ledger.capacity(), 2);
}

#[test]
fn events_resolve_only_at_their_deadline_on_the_tag_table() {
    let mut ledger = PredictionLedger::default();
    let mut tags = TagDatabase::new();
    tags.set_tag(TAG, 3.0);
    ledger
        .commit(req("a", TagEvent::AtLeast(5.0), 0.8, &[]), 1_000, &tags)
        .expect("room");
    ledger
        .commit(req("a", TagEvent::Changes, 0.8, &[]), 1_000, &tags)
        .expect("room");
    ledger
        .commit(req("a", TagEvent::Absent, 0.1, &[]), 1_000, &tags)
        .expect("room");
    tags.set_tag(TAG, 6.0);
    assert!(ledger.resolve(1_099, &tags).is_empty(), "not due yet");
    let done = ledger.resolve(1_100, &tags);
    assert_eq!(done.len(), 3);
    assert!(done[0].outcome && done[1].outcome && !done[2].outcome);
    assert!((done[0].brier - 0.04).abs() < 1e-12);
    assert!(ledger.open().is_empty());
}

#[test]
fn an_absent_tag_satisfies_only_absent() {
    let mut ledger = PredictionLedger::default();
    let tags = TagDatabase::new();
    for event in [
        TagEvent::AtLeast(0.0),
        TagEvent::AtMost(0.0),
        TagEvent::Present,
        TagEvent::Absent,
        TagEvent::Changes,
    ] {
        ledger
            .commit(req("a", event, 0.5, &[]), 0, &tags)
            .expect("room");
        let r = ledger.resolve(100, &tags);
        assert_eq!(r[0].outcome, event == TagEvent::Absent, "{event:?}");
    }
}

/// Runs `rounds` independent coin flips. Each round both predictors commit about the next
/// flip; `informed` sees the true flip 90 % of the time, `guesser` ignores it.
fn coin_rounds(rounds: u32) -> PredictionLedger {
    let mut ledger = PredictionLedger::default();
    let mut tags = TagDatabase::new();
    let mut rng = Lcg(7);
    tags.set_tag(TAG, 0.0);
    for t in 0..u64::from(rounds) {
        let next = if rng.next_unit() < 0.5 { 1.0 } else { 0.0 };
        let hint = if rng.next_unit() < 0.9 {
            next
        } else {
            1.0 - next
        };
        let informed = if hint > 0.5 { 0.85 } else { 0.15 };
        let guess = if rng.next_unit() < 0.5 { 0.8 } else { 0.2 };
        let now = t * 1_000;
        ledger
            .commit(
                req("informed", TagEvent::AtLeast(0.5), informed, &["hint"]),
                now,
                &tags,
            )
            .expect("room");
        ledger
            .commit(
                req("guesser", TagEvent::AtLeast(0.5), guess, &["hunch"]),
                now,
                &tags,
            )
            .expect("room");
        tags.set_tag(TAG, next);
        assert_eq!(ledger.resolve(now + 100, &tags).len(), 2);
    }
    ledger
}

#[test]
fn right_answers_stay_unproven_until_the_sample_rules_out_luck() {
    let ledger = coin_rounds(10);
    assert_eq!(ledger.status("informed"), SkillStatus::Unproven);
    assert_eq!(ledger.trust("informed"), 0.0);
}

#[test]
fn an_informed_predictor_earns_skill_and_a_guesser_does_not() {
    let ledger = coin_rounds(200);
    assert_eq!(ledger.status("informed"), SkillStatus::Skilled);
    assert!(ledger.trust("informed") > 0.0);
    assert_ne!(ledger.status("guesser"), SkillStatus::Skilled);
    assert_eq!(ledger.trust("guesser"), 0.0);

    let report = ledger.report();
    let informed = report
        .predictors
        .iter()
        .find(|p| p.predictor == "informed")
        .expect("listed");
    assert!(informed.mean_brier < 0.15, "{informed:?}");
    assert!(informed.calibration_error < 0.15, "{informed:?}");
    // Evidence credit: the hint earned the hits, the hunch did not.
    assert_eq!(report.basis[0].basis, "hint");
    assert!(report.basis[0].skill_sum > 0.0);
    let hunch = report
        .basis
        .iter()
        .find(|b| b.basis == "hunch")
        .expect("cited");
    assert!(hunch.skill_sum < 0.0);
}

#[test]
fn predicting_that_nothing_changes_earns_no_skill_on_a_steady_tag() {
    // The tag never moves: a confident "stays the same" predictor is always right, but so is
    // the persistence baseline, so the predictor shows no skill of its own.
    let mut ledger = PredictionLedger::default();
    let mut tags = TagDatabase::new();
    tags.set_tag(TAG, 4.0);
    for t in 0..100u64 {
        ledger
            .commit(req("steady", TagEvent::Changes, 0.1, &[]), t * 1_000, &tags)
            .expect("room");
        ledger.resolve(t * 1_000 + 100, &tags);
    }
    assert_ne!(ledger.status("steady"), SkillStatus::Skilled);
    assert_eq!(ledger.trust("steady"), 0.0);
}

#[test]
fn a_poorly_calibrated_proven_predictor_shrinks_capacity() {
    let mut ledger = PredictionLedger::new(LedgerConfig {
        min_samples: 5,
        ..LedgerConfig::default()
    });
    let mut tags = TagDatabase::new();
    tags.set_tag(TAG, 1.0);
    for t in 0..8u64 {
        // Confidently wrong every time: the tag stays present.
        ledger
            .commit(req("wrong", TagEvent::Absent, 0.95, &[]), t * 1_000, &tags)
            .expect("room");
        ledger.resolve(t * 1_000 + 100, &tags);
    }
    for _ in 0..5 {
        let _ = ledger.commit(req("wrong", TagEvent::Absent, 0.95, &[]), 9_000, &tags);
    }
    assert_eq!(ledger.adapt_capacity(1.0), 4, "miscalibrated: no growth");
    assert_eq!(ledger.status("wrong"), SkillStatus::Worse);
}

#[test]
fn a_press_expected_effects_become_change_predictions() {
    let conditions = FunctionConditions {
        primitive_id: "w101.interact".into(),
        function: Some("Interact".into()),
        preconditions: Vec::new(),
        effects: vec!["/ui/loading#obs.ui.loading".into()],
        unmapped: Vec::new(),
    };
    let reqs = conditions.effect_predictions(2_000, 0.8);
    assert_eq!(reqs.len(), 1);
    assert_eq!(reqs[0].predictor, "effects.w101.interact");
    assert_eq!(reqs[0].event, TagEvent::Changes);
    assert_eq!(reqs[0].basis, vec!["press:w101.interact".to_string()]);

    let mut ledger = PredictionLedger::default();
    let mut tags = TagDatabase::new();
    ledger
        .commit(reqs[0].clone(), 0, &tags)
        .expect("valid request");
    tags.set_tag("/ui/loading#obs.ui.loading", 1.0);
    assert!(ledger.resolve(2_000, &tags)[0].outcome);
}

fn press(effects: &[&str]) -> FunctionConditions {
    FunctionConditions {
        primitive_id: "pack.press".into(),
        function: Some("Press".into()),
        preconditions: Vec::new(),
        effects: effects.iter().map(|e| (*e).to_string()).collect(),
        unmapped: Vec::new(),
    }
}

#[test]
fn a_trial_is_met_only_when_every_expected_effect_happens() {
    use maelstrom_core::prediction_ledger::ExpectationVerdict;
    let mut ledger = PredictionLedger::default();
    let mut tags = TagDatabase::new();
    tags.set_tag("/ui/a#obs.x", 0.0);
    tags.set_tag("/ui/b#obs.x", 0.0);
    let conds = press(&["/ui/a#obs.x", "/ui/b#obs.x"]);
    let exp = ledger
        .expect_trial("t1", conds.effect_predictions(500, 0.8), 0, &tags)
        .expect("fits");
    assert_eq!(exp.prediction_ids.len(), 2);
    // Before the deadline: pending, and not countable either way.
    let early = ledger.grade_trial(&exp, &[]);
    assert_eq!(early.verdict, ExpectationVerdict::Pending);
    assert_eq!(early.verdict.counts_as_pass(true), None);

    tags.set_tag("/ui/a#obs.x", 1.0);
    let resolved = ledger.resolve(500, &tags);
    let grade = ledger.grade_trial(&exp, &resolved);
    assert_eq!(grade.verdict, ExpectationVerdict::Missed, "b never changed");
    assert_eq!(grade.expected[0].outcome, Some(true));
    assert_eq!(grade.expected[1].outcome, Some(false));
    // The screen moved enough for the visual grader, but not as the key promises.
    assert_eq!(grade.verdict.counts_as_pass(true), Some(false));

    let exp2 = ledger
        .expect_trial("t2", conds.effect_predictions(500, 0.8), 1_000, &tags)
        .expect("fits");
    tags.set_tag("/ui/a#obs.x", 2.0);
    tags.set_tag("/ui/b#obs.x", 2.0);
    let resolved = ledger.resolve(1_500, &tags);
    let grade = ledger.grade_trial(&exp2, &resolved);
    assert_eq!(grade.verdict, ExpectationVerdict::Met);
    assert_eq!(grade.verdict.counts_as_pass(true), Some(true));
    assert_eq!(grade.verdict.counts_as_pass(false), Some(false));
}

#[test]
fn a_key_without_effects_leaves_the_visual_grader_in_charge() {
    use maelstrom_core::prediction_ledger::ExpectationVerdict;
    let mut ledger = PredictionLedger::default();
    let tags = TagDatabase::new();
    let exp = ledger
        .expect_trial("t", press(&[]).effect_predictions(500, 0.8), 0, &tags)
        .expect("nothing to commit");
    let grade = ledger.grade_trial(&exp, &[]);
    assert_eq!(grade.verdict, ExpectationVerdict::NoExpectation);
    assert_eq!(grade.verdict.counts_as_pass(true), Some(true));
}

#[test]
fn trial_expectations_commit_all_or_nothing() {
    let mut ledger = PredictionLedger::default();
    let tags = TagDatabase::new();
    let five = press(&["/a#x", "/b#x", "/c#x", "/d#x", "/e#x"]);
    assert_eq!(
        ledger.expect_trial("t", five.effect_predictions(500, 0.8), 0, &tags),
        Err(LedgerError::AtCapacity)
    );
    assert!(ledger.open().is_empty());
    let mut reqs = press(&["/a#x"]).effect_predictions(500, 0.8);
    reqs.push(PredictionRequest {
        probability: 2.0,
        ..reqs[0].clone()
    });
    assert!(matches!(
        ledger.expect_trial("t", reqs, 0, &tags),
        Err(LedgerError::Invalid(_))
    ));
    assert!(
        ledger.open().is_empty(),
        "the valid first request was rolled back"
    );
}

#[test]
fn only_a_proven_predictor_large_miss_recommends_a_hold() {
    // Train "informed" to Skilled on coin flips, then make it confidently wrong once.
    let mut ledger = coin_rounds(200);
    let mut tags = TagDatabase::new();
    tags.set_tag(TAG, 0.0);
    ledger
        .commit(
            req("informed", TagEvent::AtLeast(0.5), 0.99, &["hint"]),
            500_000,
            &tags,
        )
        .expect("room");
    ledger
        .commit(
            req("guesser", TagEvent::AtLeast(0.5), 0.99, &["hunch"]),
            500_000,
            &tags,
        )
        .expect("room");
    let tick = ledger.tick(500_100, &tags, 0.5);
    assert_eq!(tick.resolved.len(), 2);
    let s = tick
        .surprise
        .as_ref()
        .expect("skilled predictor missed at p=0.99");
    assert_eq!(
        s.predictor, "informed",
        "the unproven guesser's miss is not news"
    );
    assert!(s.bits > 6.0);
    assert!(tick.hold_recommended());

    // A miss within its stated uncertainty is no surprise.
    ledger
        .commit(
            req("informed", TagEvent::AtLeast(0.5), 0.85, &["hint"]),
            600_000,
            &tags,
        )
        .expect("room");
    assert!(!ledger.tick(600_100, &tags, 0.5).hold_recommended());
}
