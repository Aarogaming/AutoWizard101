//! `reader_scorecard`: readers earn per-fact trust against a trusted value on the same frame.

use maelstrom_core::reader_scorecard::{
    ReadGrade, ReaderRead, ReaderScorecard, ReaderTrust, ScorecardConfig, TruthStamp,
};

fn truth(seq: u64, value: &str) -> TruthStamp {
    TruthStamp {
        fact_id: "hud.position".into(),
        frame_seq: seq,
        value: value.into(),
        source: "owner-label".into(),
        rect: Some([10, 10, 200, 20]),
    }
}

fn read(reader: &str, seq: u64, value: Option<&str>) -> ReaderRead {
    ReaderRead {
        reader_id: reader.into(),
        fact_id: "hud.position".into(),
        frame_seq: seq,
        value: value.map(Into::into),
    }
}

#[test]
fn grades_exact_wrong_and_missing_reads_with_edit_distance() {
    let mut card = ReaderScorecard::new(ScorecardConfig::default()).unwrap();
    // The live WinRT misread: 108 read as 18.
    let grades = card
        .record(
            &truth(1, "225, 108, -54"),
            &[
                read("font", 1, Some("225, 108, -54")),
                read("winrt", 1, Some("225, 18, -54")),
                read("model", 1, None),
            ],
        )
        .unwrap();
    assert_eq!(
        grades,
        vec![
            ReadGrade::Exact,
            ReadGrade::Wrong { edits: 1 },
            ReadGrade::NoRead
        ]
    );
    let w = card.tally("winrt", "hud.position").unwrap();
    assert_eq!((w.exact, w.wrong, w.edits, w.truth_chars), (0, 1, 1, 13));
    assert_eq!(
        card.tally("model", "hud.position").unwrap().coverage(),
        Some(0.0)
    );
    let label = card.labels().next().unwrap();
    assert_eq!(label.misread_by, vec!["winrt".to_string()]);
    assert_eq!(label.rect, Some([10, 10, 200, 20]));
}

#[test]
fn trust_needs_samples_and_a_lower_bound_above_the_bar() {
    let mut card = ReaderScorecard::new(ScorecardConfig::default()).unwrap();
    for seq in 0..40 {
        let v = format!("{seq}, 64, 0");
        // winrt is wrong one time in four; font is always right; nothing reads on odd frames.
        let winrt = if seq % 4 == 0 {
            "0, 64, O".to_string()
        } else {
            v.clone()
        };
        card.record(
            &truth(seq, &v),
            &[
                read("font", seq, Some(&v)),
                read("winrt", seq, Some(&winrt)),
                read("sparse", seq, (seq % 2 == 0).then_some(v.as_str())),
            ],
        )
        .unwrap();
    }
    // 40 straight exact reads: lower bound ~0.91, short of 0.95, so still unproven.
    assert_eq!(card.trust("font", "hud.position"), ReaderTrust::Unproven);
    assert!(matches!(
        card.trust("winrt", "hud.position"),
        ReaderTrust::Untrusted { .. }
    ));
    // 20 attempts: below min_samples, whatever the record.
    assert_eq!(card.trust("sparse", "hud.position"), ReaderTrust::Unproven);
    for seq in 40..120 {
        let v = format!("{seq}, 64, 0");
        card.record(&truth(seq, &v), &[read("font", seq, Some(&v))])
            .unwrap();
    }
    match card.trust("font", "hud.position") {
        ReaderTrust::Trusted { precision_lower } => assert!(precision_lower >= 0.95),
        other => panic!("{other:?}"),
    }
    assert_eq!(card.trust("font", "vitals.health"), ReaderTrust::Unproven);
}

#[test]
fn reads_from_another_frame_or_fact_are_refused_and_nothing_is_recorded() {
    let mut card = ReaderScorecard::new(ScorecardConfig::default()).unwrap();
    let late = card.record(
        &truth(5, "1, 2, 3"),
        &[
            read("font", 5, Some("1, 2, 3")),
            read("winrt", 6, Some("1, 2, 3")),
        ],
    );
    assert!(late.is_err());
    let mut other = read("winrt", 5, Some("1, 2, 3"));
    other.fact_id = "vitals.health".into();
    assert!(card.record(&truth(5, "1, 2, 3"), &[other]).is_err());
    let dup = card.record(
        &truth(5, "1, 2, 3"),
        &[read("font", 5, Some("1, 2, 3")), read("font", 5, None)],
    );
    assert!(dup.is_err());
    assert!(card.tally("font", "hud.position").is_none());
    assert_eq!(card.labels().count(), 0);
}

#[test]
fn an_impossible_bar_is_refused() {
    for bar in [0.0, 1.5, f64::NAN] {
        let cfg = ScorecardConfig {
            min_precision_lower: bar,
            ..ScorecardConfig::default()
        };
        assert!(ReaderScorecard::new(cfg).is_err());
    }
}
