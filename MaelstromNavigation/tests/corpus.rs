use maelstrom_navigation::{EvidenceGrade, Pose2D, PurePursuit, Route, Waypoint};

const CORPUS: &str = include_str!(
    "../../ProjectMaelstrom/ProjectMaelstrom.Tests/TestData/RustParity/waypoint-observations-v1.tsv"
);
const BUILD: &str = "dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd";

fn fields(line: &str) -> Vec<&str> {
    line.split('\t').collect()
}

#[test]
fn saved_corpus_rows_are_finite_and_bounded() {
    let rows: Vec<Vec<&str>> = CORPUS
        .lines()
        .filter(|line| !line.starts_with('#'))
        .map(fields)
        .collect();
    assert!(!rows.is_empty());
    assert!(rows.iter().any(|row| row.first() == Some(&"case")));
    assert!(
        rows.iter()
            .filter(|row| row.first() == Some(&"obs"))
            .count()
            >= 5
    );
    let mut rejected = 0;
    for row in rows {
        let invalid = row.iter().skip(2).any(|value| {
            value
                .parse::<f64>()
                .map(|number| !number.is_finite())
                .unwrap_or(false)
        });
        if invalid {
            rejected += 1;
            assert_eq!(row.get(6), Some(&"stopped"));
            assert_eq!(row.get(7), Some(&"invalid-pose-or-budget"));
        }
    }
    assert!(rejected > 0, "corpus must retain its invalid-input cases");
}

#[test]
fn saved_case_drives_the_unified_steering_contract() {
    let case = CORPUS
        .lines()
        .find(|line| line.starts_with("case\t"))
        .expect("saved case");
    let case = fields(case);
    let destination = Waypoint {
        x: case[2].parse().unwrap(),
        y: case[3].parse().unwrap(),
        z: case[4].parse().unwrap(),
        clearance: 25.0,
    };
    let route = Route {
        id: "corpus".into(),
        game_id: "wizard101".into(),
        build_sha256: BUILD.into(),
        grade: EvidenceGrade::Candidate,
        source: "saved-waypoint-observations".into(),
        waypoints: vec![Waypoint::new(0.0, 0.0), destination],
    };
    let command = PurePursuit::default()
        .update(
            Pose2D {
                x: 0.0,
                y: 0.0,
                yaw_rad: 0.0,
                speed: 0.0,
            },
            &route,
        )
        .unwrap();
    assert_eq!(command.forward, 1.0);
    assert!(command.speed.is_finite() && command.speed > 0.0);
}
