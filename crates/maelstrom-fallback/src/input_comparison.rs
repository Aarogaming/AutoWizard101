//! Scores predicted button presses against an opt-in input recording of the same video.
//!
//! Predictions are untrusted guesses; nothing here sends or replays input. Only presses made while
//! the game was focused are scored, matches never cross a focus loss, and automated (injected)
//! input is not treated as a person's unless asked for. It fails when the recording is unverified,
//! truncated or does not match its video.

use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "fallback.analysis.input-compare",
        inputs: &["predicted-presses", "recording"],
        outputs: &["score-report"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::Read;
use std::path::Path;

use serde::Serialize;
use serde_json::{Map, Value};

use crate::sha256::sha256_reader;

/// Largest input or prediction log read.
const MAX_LOG_BYTES: u64 = 32 * 1024 * 1024;
/// Widest matching window; beyond a second a "match" says nothing about timing.
const MAX_TOLERANCE_MS: f64 = 1000.0;
/// The recorder's fixed video file name; any other would let a log point elsewhere.
const VIDEO_FILE: &str = "capture.mp4";
const PRESSES: &str = "Focused, non-injected key-down and mouse-button-down events only; not motion, releases or gameplay success.";
const WITH_AUTOMATED: &str = "Focused key-down and mouse-button-down events, including explicitly selected automated inputs; not motion, releases or gameplay success.";

/// The score of one prediction file.
#[derive(Debug, Serialize)]
pub struct Report {
    /// Digest of the video both files are bound to, uppercase.
    pub video_sha256: String,
    /// Video interval the predictions cover.
    pub coverage_ms: [f64; 2],
    /// Matching window.
    pub tolerance_ms: f64,
    /// Observed presses matched one to one.
    pub matched_presses: u64,
    /// Predictions with no observed press.
    pub unmatched_predicted_presses: u64,
    /// Observed presses with no prediction.
    pub missed_observed_presses: u64,
    /// Predictions that could not be scored.
    pub excluded_predictions: u64,
    /// Matched share of scored predictions.
    pub precision: Option<f64>,
    /// Matched share of observed presses.
    pub recall: Option<f64>,
    /// Over matched pairs.
    pub mean_absolute_timing_error_ms: Option<f64>,
    /// Whether automated input counted as observed.
    pub includes_automated_inputs: bool,
    /// What the numbers do and do not cover.
    pub scope: &'static str,
}

fn read_log_within(path: &Path, limit: u64) -> Result<Map<String, Value>, String> {
    let mut raw = Vec::new();
    File::open(path)
        .and_then(|file| file.take(limit + 1).read_to_end(&mut raw))
        .map_err(|e| format!("read {}: {e}", path.display()))?;
    if raw.len() as u64 > limit {
        return Err("Input/prediction log exceeds 32 MiB budget".into());
    }
    let body = raw.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&raw);
    match serde_json::from_slice(body) {
        Ok(Value::Object(map)) => Ok(map),
        Ok(_) => Err("Input/prediction log must be a JSON object".into()),
        Err(e) => Err(format!("parse {}: {e}", path.display())),
    }
}

fn number(value: Option<&Value>, name: &str) -> Result<f64, String> {
    value
        .and_then(Value::as_f64)
        .filter(|found| found.is_finite())
        .ok_or_else(|| format!("Invalid {name}"))
}

fn events<'a>(log: &'a Map<String, Value>, key: &str) -> Result<&'a [Value], String> {
    match log.get(key) {
        None => Ok(&[]),
        Some(Value::Array(list)) => Ok(list),
        Some(_) => Err(format!("'{key}' must be a list")),
    }
}

fn text<'a>(event: &'a Value, key: &str) -> Option<&'a str> {
    event.get(key).and_then(Value::as_str)
}

fn upper(log: &Map<String, Value>, key: &str) -> String {
    log.get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_ascii_uppercase()
}

/// Presses of one control inside one focus interval. The interval is keyed by its start's bits.
type Key = (String, String, u64);

/// Compares a prediction file with an input log whose video lies beside it.
pub fn compare(
    input_path: &Path,
    predictions_path: &Path,
    tolerance_ms: f64,
    include_injected: bool,
) -> Result<Report, String> {
    let truth = read_log_within(input_path, MAX_LOG_BYTES)?;
    let guesses = read_log_within(predictions_path, MAX_LOG_BYTES)?;
    if !(0.0..=MAX_TOLERANCE_MS).contains(&tolerance_ms) {
        return Err("Tolerance must be between 0 and 1000 ms".into());
    }
    if truth.get("Version").and_then(Value::as_f64) != Some(1.0)
        || truth.get("Kind").and_then(Value::as_str) != Some("observed-game-input")
        || truth.get("VideoVerified") != Some(&Value::Bool(true))
        || !matches!(
            truth.get("Truncated"),
            None | Some(Value::Null | Value::Bool(false))
        )
    {
        return Err("A complete, verified version-1 input log is required".into());
    }
    if truth.get("VideoFile").and_then(Value::as_str) != Some(VIDEO_FILE) {
        return Err("Unexpected video file name".into());
    }
    let digest = upper(&truth, "VideoSha256");
    let video = input_path.with_file_name(VIDEO_FILE);
    let actual_digest = File::open(&video)
        .and_then(sha256_reader)
        .map_err(|e| format!("read {}: {e}", video.display()))?;
    if digest != actual_digest.to_ascii_uppercase() {
        return Err("The video does not match its input log".into());
    }
    if upper(&guesses, "video_sha256") != digest {
        return Err("Predictions must be bound to the same video SHA-256".into());
    }
    if guesses
        .get("model_output_status")
        .is_some_and(|status| status.as_str() != Some("complete"))
    {
        return Err(
            "Model output is incomplete or invalid; it cannot be scored as accuracy".into(),
        );
    }
    let start = number(guesses.get("coverage_start_ms"), "prediction start")?;
    let end = number(guesses.get("coverage_end_ms"), "prediction end")?;
    let duration = number(truth.get("CaptureEndMs"), "capture end")?
        - number(truth.get("VideoCaptureOriginMs"), "capture origin")?;
    if start < 0.0 || end <= start || end > duration {
        return Err("Prediction coverage must lie inside the captured video interval".into());
    }
    let covered = |time: f64| time >= start && time < end;

    let mut allowed: BTreeSet<(&str, &str)> = events(&truth, "KeyAllowlist")?
        .iter()
        .filter_map(Value::as_str)
        .map(|key| ("key_down", key))
        .collect();
    allowed.extend(["Left", "Right", "Middle"].map(|button| ("mouse_down", button)));

    let mut recorded = Vec::new();
    for event in events(&truth, "Events")? {
        recorded.push((number(event.get("TimeMs"), "input time")?, event));
    }
    recorded.sort_by(|a, b| a.0.total_cmp(&b.0));

    let mut focus_start = None;
    let mut focus_ranges = Vec::new();
    let mut presses: BTreeMap<Key, (Vec<f64>, Vec<f64>)> = BTreeMap::new();
    let mut injected = Vec::new();
    for (time, event) in recorded {
        let (kind, control) = (text(event, "Type"), text(event, "Control"));
        match (kind, focus_start) {
            (Some("focus_gained"), None) => focus_start = Some(time),
            (Some("focus_lost"), Some(from)) => {
                focus_ranges.push((from, time));
                focus_start = None;
            }
            (Some(kind), Some(from)) if covered(time) => {
                let Some(control) = control.filter(|c| allowed.contains(&(kind, *c))) else {
                    continue;
                };
                let automated = !matches!(
                    event.get("Injected"),
                    None | Some(Value::Null | Value::Bool(false))
                );
                if automated && !include_injected {
                    injected.push((time, kind, control, from));
                } else {
                    let key = (kind.to_string(), control.to_string(), from.to_bits());
                    presses.entry(key).or_default().0.push(time);
                }
            }
            _ => {}
        }
    }
    if let Some(from) = focus_start {
        focus_ranges.push((from, duration));
    }

    let mut excluded = 0u64;
    for event in events(&guesses, "events")? {
        let time = number(event.get("time_ms"), "prediction time")?;
        let interval = focus_ranges
            .iter()
            .find(|(left, right)| *left <= time && time < *right)
            .map(|(left, _)| *left);
        let press = text(event, "type")
            .zip(text(event, "control"))
            .filter(|press| allowed.contains(press));
        let (Some(from), Some((kind, control))) = (interval, press) else {
            excluded += 1;
            continue;
        };
        // An injected input is not a person's press; guesses beside one are not scored.
        let near_injected = injected.iter().any(|&(at, k, c, segment)| {
            k == kind && c == control && segment == from && (at - time).abs() <= tolerance_ms
        });
        if !covered(time) || near_injected {
            excluded += 1;
            continue;
        }
        let key = (kind.to_string(), control.to_string(), from.to_bits());
        presses.entry(key).or_default().1.push(time);
    }

    let (mut matched, mut unmatched, mut missed) = (0u64, 0u64, 0u64);
    let mut error_total = 0.0;
    for (observed, proposed) in presses.values_mut() {
        observed.sort_by(f64::total_cmp);
        proposed.sort_by(f64::total_cmp);
        let (mut i, mut j) = (0, 0);
        while i < observed.len() && j < proposed.len() {
            let delta = proposed[j] - observed[i];
            if delta.abs() <= tolerance_ms {
                matched += 1;
                error_total += delta.abs();
                i += 1;
                j += 1;
            } else if delta < 0.0 {
                unmatched += 1;
                j += 1;
            } else {
                missed += 1;
                i += 1;
            }
        }
        missed += (observed.len() - i) as u64;
        unmatched += (proposed.len() - j) as u64;
    }
    let share = |part: f64, whole: u64| (whole > 0).then(|| part / whole as f64);
    Ok(Report {
        video_sha256: digest,
        coverage_ms: [start, end],
        tolerance_ms,
        matched_presses: matched,
        unmatched_predicted_presses: unmatched,
        missed_observed_presses: missed,
        excluded_predictions: excluded,
        precision: share(matched as f64, matched + unmatched),
        recall: share(matched as f64, matched + missed),
        mean_absolute_timing_error_ms: share(error_total, matched),
        includes_automated_inputs: include_injected,
        scope: if include_injected {
            WITH_AUTOMATED
        } else {
            PRESSES
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sha256::sha256_hex;
    use serde_json::json;
    use std::path::PathBuf;

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            // ALLOWED_AMBIENT: tests write under the system temporary folder.
            let path =
                std::env::temp_dir().join(format!("input-compare-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).expect("folder");
            std::fs::write(path.join(VIDEO_FILE), b"example").expect("video");
            Self(path)
        }

        fn run(
            &self,
            truth: &Value,
            guesses: &Value,
            include_injected: bool,
        ) -> Result<Report, String> {
            let input = self.0.join("input-events.json");
            let predictions = self.0.join("predictions.json");
            std::fs::write(&input, truth.to_string()).expect("truth");
            std::fs::write(&predictions, guesses.to_string()).expect("guesses");
            compare(&input, &predictions, 50.0, include_injected)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn logs(recorded: Value, predicted: Value) -> (Value, Value) {
        let digest = sha256_hex(b"example").to_ascii_uppercase();
        (
            json!({"Version": 1, "Kind": "observed-game-input", "VideoVerified": true,
                "Truncated": false, "VideoFile": VIDEO_FILE, "VideoSha256": digest,
                "VideoCaptureOriginMs": 1000, "CaptureEndMs": 2000, "KeyAllowlist": ["W", "A"],
                "Events": recorded}),
            json!({"video_sha256": digest, "coverage_start_ms": 0, "coverage_end_ms": 1000,
                "events": predicted}),
        )
    }

    fn guess(time: u64, control: &str) -> Value {
        json!({"time_ms": time, "type": "key_down", "control": control})
    }

    fn counts(report: &Report) -> (u64, u64, u64, u64) {
        (
            report.matched_presses,
            report.unmatched_predicted_presses,
            report.missed_observed_presses,
            report.excluded_predictions,
        )
    }

    #[test]
    fn matches_one_to_one_and_keeps_automated_input_out_unless_asked() {
        let folder = Folder::new("match");
        let (truth, guesses) = logs(
            json!([
                {"TimeMs": 50, "Type": "focus_gained"},
                {"TimeMs": 100, "Type": "key_down", "Control": "W"},
                {"TimeMs": 300, "Type": "key_down", "Control": "A"},
                {"TimeMs": 400, "Type": "key_down", "Control": "W", "Injected": true},
                {"TimeMs": 500, "Type": "focus_lost"},
            ]),
            json!([
                guess(110, "W"),
                guess(120, "W"),
                guess(400, "W"),
                guess(700, "W"),
                guess(200, "Q")
            ]),
        );
        let person = folder.run(&truth, &guesses, false).expect("scored");
        assert_eq!(counts(&person), (1, 1, 1, 3));
        assert_eq!(person.mean_absolute_timing_error_ms, Some(10.0));
        let automated = folder.run(&truth, &guesses, true).expect("scored");
        assert_eq!(counts(&automated), (2, 1, 1, 2));
        assert!(automated.includes_automated_inputs);
    }

    #[test]
    fn a_press_never_matches_across_a_focus_loss() {
        let folder = Folder::new("focus");
        let (truth, guesses) = logs(
            json!([
                {"TimeMs": 0, "Type": "focus_gained"},
                {"TimeMs": 100, "Type": "key_down", "Control": "W"},
                {"TimeMs": 110, "Type": "focus_lost"},
                {"TimeMs": 120, "Type": "focus_gained"},
            ]),
            json!([guess(130, "W")]),
        );
        let report = folder.run(&truth, &guesses, false).expect("scored");
        assert_eq!(counts(&report), (0, 1, 1, 0));
        assert_eq!(report.mean_absolute_timing_error_ms, None);
    }

    #[test]
    fn refuses_logs_it_cannot_trust() {
        let folder = Folder::new("refuse");
        let (truth, guesses) = logs(json!([]), json!([]));
        let refused = |truth: &Value, guesses: &Value, expected: &str| {
            let why = folder.run(truth, guesses, false).expect_err(expected);
            assert!(why.contains(expected), "{expected}: {why}");
        };
        let mut other = guesses.clone();
        other["video_sha256"] = json!("0".repeat(64));
        refused(&truth, &other, "same video");
        other = guesses.clone();
        other["model_output_status"] = json!("invalid");
        refused(&truth, &other, "incomplete or invalid");
        other = guesses.clone();
        other["coverage_end_ms"] = json!(1001);
        refused(&truth, &other, "inside the captured");
        for (field, value, expected) in [
            ("Truncated", json!(true), "complete"),
            ("VideoVerified", json!(false), "complete"),
            ("VideoFile", json!("../capture.mp4"), "file name"),
        ] {
            let mut changed = truth.clone();
            changed[field] = value;
            refused(&changed, &guesses, expected);
        }
        std::fs::write(folder.0.join(VIDEO_FILE), b"changed").expect("video");
        refused(&truth, &guesses, "does not match");
    }

    #[test]
    fn coverage_may_end_exactly_at_a_fractional_capture_end() {
        let folder = Folder::new("exact");
        let (mut truth, mut guesses) = logs(json!([]), json!([]));
        truth["VideoCaptureOriginMs"] = json!(0);
        // Seventeen digits, as the recorder writes; approximate parsing loses the last one.
        for end in [
            "121703.15719999372",
            "10933.543600000441",
            "118450.93200004101",
        ] {
            truth["CaptureEndMs"] = serde_json::from_str(end).expect("number");
            guesses["coverage_end_ms"] = truth["CaptureEndMs"].clone();
            let report = folder.run(&truth, &guesses, false).expect(end);
            assert_eq!(report.coverage_ms[1], end.parse::<f64>().expect("exact"));
        }
    }

    #[test]
    fn logs_are_bounded_objects_and_may_start_with_a_bom() {
        let folder = Folder::new("bounded");
        let path = folder.0.join("log.json");
        std::fs::write(&path, b"\xef\xbb\xbf{}").expect("log");
        assert!(read_log_within(&path, 5).expect("bom").is_empty());
        assert!(read_log_within(&path, 4)
            .expect_err("large")
            .contains("budget"));
        for raw in ["[]", "null", "1"] {
            std::fs::write(&path, raw).expect("log");
            assert!(read_log_within(&path, 64)
                .expect_err(raw)
                .contains("JSON object"));
        }
    }
}
