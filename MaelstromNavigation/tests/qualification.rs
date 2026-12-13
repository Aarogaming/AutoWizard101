use maelstrom_navigation::{qualify, ConnectorEvidence, ConnectorQualification, EvidenceGrade};

const BUILD: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

fn evidence() -> ConnectorEvidence {
    ConnectorEvidence {
        id: "connector-1".into(),
        build_sha256: BUILD.into(),
        grade: EvidenceGrade::Candidate,
        settled_pose: true,
        corridor_clear: true,
        confidence: 0.9,
    }
}

#[test]
fn qualifies_consistent_saved_evidence() {
    assert_eq!(
        qualify(&evidence(), BUILD).unwrap(),
        ConnectorQualification {
            qualified: true,
            reason: "qualified-saved-evidence"
        }
    );
}

#[test]
fn rejects_mismatch_unknown_and_unsettled_evidence() {
    let mut wrong_build = evidence();
    wrong_build.build_sha256 = "other".into();
    assert_eq!(
        qualify(&wrong_build, BUILD).unwrap().reason,
        "build-mismatch"
    );
    let mut unknown = evidence();
    unknown.grade = EvidenceGrade::Unknown;
    assert_eq!(qualify(&unknown, BUILD).unwrap().reason, "unknown-evidence");
    let mut unsettled = evidence();
    unsettled.settled_pose = false;
    assert_eq!(
        qualify(&unsettled, BUILD).unwrap().reason,
        "unsettled-or-obstructed"
    );
    let mut invalid = evidence();
    invalid.confidence = 2.0;
    assert_eq!(
        qualify(&invalid, BUILD),
        Err("connector confidence must be finite and in [0,1]")
    );
}
