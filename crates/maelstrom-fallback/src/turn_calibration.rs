//! Offline coverage of turn observations in a saved paired recording.
//!
//! It counts how often the decision screen was visible and how much decision context was known
//! then, and measures observation cadence inside each window. Visibility never implies a turn,
//! windows are never joined, and candidate metadata that is not qualified counts as unknown.
//! It only reads and grants no live action authority.

use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "fallback.analysis.turn-calibration",
        inputs: &["paired-recording"],
        outputs: &["coverage-report"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::Value;

use crate::routine_replay::sha256_hex;

/// UTC ticks are 100 ns, the unit of `observedUtcTicks`.
const TICKS_PER_MS: f64 = 10_000.0;
/// Largest encounter receipt or trace read.
const MAX_FILE_BYTES: u64 = 512 * 1024 * 1024;
/// Trace file name; case is ignored, as Windows file names do.
const TRACE_FILE: &str = "ui-observations.jsonl";

/// One timestamped look at the screen.
#[derive(Debug, Clone, Copy)]
pub struct TurnObservation {
    /// Observation clock.
    pub tick: i64,
    /// Whether the decision screen showed, when that is known.
    pub decision_visible: Option<bool>,
    /// A qualified round number was read.
    pub round_known: bool,
    /// Qualified card options were read.
    pub options_known: bool,
    /// Qualified participants were read.
    pub actors_known: bool,
}

/// Coverage over a set of windows. The context counts cover decision-visible samples only.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Coverage {
    /// Windows measured.
    pub windows: u64,
    /// Samples in them.
    pub samples: u64,
    /// Samples that could not say whether the decision screen showed.
    pub visibility_unknown: u64,
    /// Samples showing the decision screen.
    pub decision_visible: u64,
    /// Of those, with a round number.
    pub round_known: u64,
    /// Of those, with card options.
    pub options_known: u64,
    /// Of those, with participants.
    pub actors_known: u64,
    /// Of those, with both options and participants.
    pub hand_and_actors_known: u64,
    /// Of those, with all three.
    pub complete_context: u64,
    /// Median gap between neighbouring samples of one window.
    pub median_within_window_ms: Option<f64>,
    /// Longest such gap.
    pub max_within_window_ms: Option<f64>,
}

/// The report on one recording.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    /// Report format.
    pub schema_version: u32,
    /// Digest of `encounter.json`.
    pub receipt_sha256: String,
    /// The receipt's own video claim, copied.
    pub video_complete: Value,
    /// The receipt's video error, copied.
    pub video_error: Value,
    /// Measured coverage.
    pub coverage: Coverage,
    /// Digest of each trace, by path under the recording.
    pub source_windows: BTreeMap<String, String>,
}

/// Measures independent windows. A clock that does not advance inside a window is a defect.
pub fn calibrate(windows: &[Vec<TurnObservation>], ticks_per_ms: f64) -> Result<Coverage, String> {
    if !(ticks_per_ms.is_finite() && ticks_per_ms > 0.0) {
        return Err("positive clock scale required".into());
    }
    let mut seen = Coverage::default();
    let mut gaps = Vec::new();
    for window in windows {
        seen.windows += 1;
        for pair in window.windows(2) {
            let gap = pair[1]
                .tick
                .checked_sub(pair[0].tick)
                .filter(|gap| *gap > 0)
                .ok_or("non-increasing observation clock")?;
            gaps.push(gap as f64 / ticks_per_ms);
        }
        for sample in window {
            seen.samples += 1;
            match sample.decision_visible {
                None => seen.visibility_unknown += 1,
                Some(false) => {}
                Some(true) => {
                    let hand = sample.options_known && sample.actors_known;
                    seen.decision_visible += 1;
                    seen.round_known += u64::from(sample.round_known);
                    seen.options_known += u64::from(sample.options_known);
                    seen.actors_known += u64::from(sample.actors_known);
                    seen.hand_and_actors_known += u64::from(hand);
                    seen.complete_context += u64::from(hand && sample.round_known);
                }
            }
        }
    }
    gaps.sort_by(f64::total_cmp);
    let middle = gaps.len() / 2;
    seen.median_within_window_ms = match gaps.len() {
        0 => None,
        n if n % 2 == 1 => Some(gaps[middle]),
        _ => Some((gaps[middle - 1] + gaps[middle]) / 2.0),
    };
    seen.max_within_window_ms = gaps.last().copied();
    Ok(seen)
}

/// Whether a candidate field holds anything.
fn present(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(flag) => *flag,
        Value::Number(number) => number.as_f64() != Some(0.0),
        Value::String(text) => !text.is_empty(),
        Value::Array(items) => !items.is_empty(),
        Value::Object(members) => !members.is_empty(),
    }
}

/// The observation in one Wizard101 trace row; other row kinds are not observations.
fn w101_observation(row: &Value) -> Result<Option<TurnObservation>, String> {
    if !row.is_object() {
        return Err("trace row must be an object".into());
    }
    if row["kind"] != "tree" {
        return Ok(None);
    }
    let complete = row["complete"] == Value::Bool(true);
    let context = &row["combatContext"];
    let fields = &context["fieldCandidates"];
    // Candidate layouts may contain readable values without verified identity.
    let qualified = complete && fields["metadataQualified"] == Value::Bool(true);
    Ok(Some(TurnObservation {
        tick: row["observedUtcTicks"]
            .as_i64()
            .ok_or("observedUtcTicks must be an integer")?,
        decision_visible: context["handVisible"].as_bool().filter(|_| complete),
        round_known: qualified && (fields["round"].is_i64() || fields["round"].is_u64()),
        options_known: qualified && present(&fields["cards"]),
        actors_known: qualified && present(&fields["participants"]),
    }))
}

/// File bytes within the size limit.
fn read(path: &Path) -> Result<Vec<u8>, String> {
    let at = |why: String| format!("{}: {why}", path.display());
    let mut raw = Vec::new();
    fs::File::open(path)
        .and_then(|file| file.take(MAX_FILE_BYTES + 1).read_to_end(&mut raw))
        .map_err(|e| at(e.to_string()))?;
    if raw.len() as u64 > MAX_FILE_BYTES {
        return Err(at("exceeds the size limit".into()));
    }
    Ok(raw)
}

fn without_mark(raw: &[u8]) -> &[u8] {
    raw.strip_prefix(b"\xef\xbb\xbf").unwrap_or(raw)
}

/// One trace as a window, with its digest taken from the same bytes.
fn window(path: &Path) -> Result<(Vec<TurnObservation>, String), String> {
    let raw = read(path)?;
    let text =
        std::str::from_utf8(without_mark(&raw)).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut samples = Vec::new();
    for (index, line) in text.lines().enumerate() {
        let at = |why: String| format!("{} line {}: {why}", path.display(), index + 1);
        let row: Value = serde_json::from_str(line).map_err(|e| at(e.to_string()))?;
        samples.extend(w101_observation(&row).map_err(at)?);
    }
    Ok((samples, sha256_hex(&raw)))
}

/// Traces below `folder`. Directory links are not followed.
fn traces(folder: &Path) -> Result<Vec<PathBuf>, String> {
    let mut found = Vec::new();
    let mut pending = vec![folder.to_path_buf()];
    while let Some(current) = pending.pop() {
        let at = |e: std::io::Error| format!("{}: {e}", current.display());
        for entry in fs::read_dir(&current).map_err(at)? {
            let entry = entry.map_err(at)?;
            if entry.file_type().map_err(at)?.is_dir() {
                pending.push(entry.path());
            } else if entry
                .file_name()
                .to_string_lossy()
                .eq_ignore_ascii_case(TRACE_FILE)
            {
                found.push(entry.path());
            }
        }
    }
    found.sort();
    Ok(found)
}

/// Reports on a recording folder holding `encounter.json` and `backend/`.
pub fn report(session: &Path) -> Result<Report, String> {
    let receipt_path = session.join("encounter.json");
    let raw = read(&receipt_path)?;
    let receipt: Value = serde_json::from_slice(without_mark(&raw))
        .map_err(|e| format!("{}: {e}", receipt_path.display()))?;
    if !receipt.is_object() {
        return Err(format!("{}: must be an object", receipt_path.display()));
    }
    let backend = session.join("backend");
    let paths = if backend.is_dir() {
        traces(&backend)?
    } else {
        Vec::new()
    };
    let mut windows = Vec::new();
    let mut source_windows = BTreeMap::new();
    for path in paths {
        let (samples, digest) = window(&path)?;
        let name = path.strip_prefix(session).unwrap_or(&path);
        source_windows.insert(name.display().to_string(), digest);
        windows.push(samples);
    }
    Ok(Report {
        schema_version: 1,
        receipt_sha256: sha256_hex(&raw),
        video_complete: receipt["videoComplete"].clone(),
        video_error: receipt["videoError"].clone(),
        coverage: calibrate(&windows, TICKS_PER_MS)?,
        source_windows,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sample(tick: i64, visible: Option<bool>, known: [bool; 3]) -> TurnObservation {
        TurnObservation {
            tick,
            decision_visible: visible,
            round_known: known[0],
            options_known: known[1],
            actors_known: known[2],
        }
    }

    #[test]
    fn gaps_stay_inside_windows_and_context_needs_a_visible_hand() {
        let seen = calibrate(
            &[
                vec![
                    sample(10, Some(true), [false; 3]),
                    sample(20, None, [true; 3]),
                    sample(50, Some(false), [true; 3]),
                ],
                vec![
                    sample(1000, Some(true), [true; 3]),
                    sample(1001, Some(true), [false, true, true]),
                ],
            ],
            1.0,
        )
        .expect("coverage");
        assert_eq!((seen.windows, seen.samples), (2, 5));
        assert_eq!((seen.decision_visible, seen.visibility_unknown), (3, 1));
        assert_eq!((seen.round_known, seen.hand_and_actors_known), (1, 2));
        assert_eq!(seen.complete_context, 1);
        assert_eq!(seen.median_within_window_ms, Some(10.0));
        assert_eq!(seen.max_within_window_ms, Some(30.0));
    }

    #[test]
    fn a_stopped_clock_or_bad_scale_is_refused() {
        let twice = [vec![sample(10, Some(true), [true; 3]); 2]];
        assert!(calibrate(&twice, 1.0).is_err());
        assert!(calibrate(&[], 0.0).is_err());
        assert!(calibrate(&[], f64::NAN).is_err());
        let empty = calibrate(&[], 1.0).expect("empty");
        assert_eq!(empty.median_within_window_ms, None);
    }

    #[test]
    fn unqualified_or_incomplete_rows_know_nothing() {
        let row = |complete: bool, qualified: bool| {
            json!({"kind": "tree", "observedUtcTicks": 1, "complete": complete,
                   "combatContext": {"handVisible": true, "fieldCandidates":
                       {"metadataQualified": qualified, "round": 2,
                        "cards": [1], "participants": [1]}}})
        };
        let read = |row: &Value| w101_observation(row).expect("row").expect("tree");
        assert!(read(&row(true, true)).round_known);
        let candidate = read(&row(true, false));
        assert_eq!(candidate.decision_visible, Some(true));
        assert!(!candidate.round_known && !candidate.options_known && !candidate.actors_known);
        let torn = read(&row(false, true));
        assert_eq!(torn.decision_visible, None);
        assert!(!torn.options_known);
        let mut boolean_round = row(true, true);
        boolean_round["combatContext"]["fieldCandidates"]["round"] = json!(true);
        assert!(!read(&boolean_round).round_known);
        assert!(w101_observation(&json!({"kind": "other"}))
            .expect("skip")
            .is_none());
        assert!(w101_observation(&json!({"kind": "tree"})).is_err());
        assert!(w101_observation(&json!([])).is_err());
    }

    #[test]
    fn a_recording_folder_reports_each_trace() {
        let folder = std::env::temp_dir().join(format!("turn-cal-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(folder.join("backend/read-00")).expect("mkdir");
        fs::write(
            folder.join("encounter.json"),
            "\u{feff}{\"videoComplete\": false}",
        )
        .expect("receipt");
        let trace = folder.join("backend/read-00").join(TRACE_FILE);
        fs::write(
            &trace,
            "{\"kind\":\"tree\",\"observedUtcTicks\":0}\r\n{\"kind\":\"tree\",\"observedUtcTicks\":20000}\n",
        )
        .expect("trace");
        let seen = report(&folder).expect("report");
        assert_eq!(seen.video_complete, json!(false));
        assert_eq!(seen.video_error, Value::Null);
        assert_eq!(seen.coverage.max_within_window_ms, Some(2.0));
        assert_eq!(seen.source_windows.len(), 1);
        fs::write(&trace, "not json\n").expect("trace");
        assert!(report(&folder).is_err_and(|e| e.contains("line 1")));
        let _ = fs::remove_dir_all(&folder);
    }
}
