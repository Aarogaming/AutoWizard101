//! Offline summary of live play loop latency, behind `maelstrom-runner --loop-timing`.
//!
//! The C# play loops write a `timing` block into their reports (`Utilities/LoopTiming.cs`): for each
//! stage the sample count, median, 95th percentile and worst case in milliseconds. This finds those
//! reports one folder below the operations folder and lists the newest runs first. It only reads;
//! a report that cannot be read, or carries no timing block, is left out.

use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "platform.analysis.loop-timing",
        inputs: &["operation-reports"],
        outputs: &["timing-table"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use serde::Serialize;
use serde_json::Value;

/// Rows shown unless `--limit` says otherwise.
const DEFAULT_LIMIT: usize = 20;
/// Largest report read. Play reports carry their samples, so this is generous.
const MAX_REPORT_BYTES: u64 = 32 * 1024 * 1024;
/// Reports are found by this ending; case is ignored, as Windows file names do.
const REPORT_SUFFIX: &str = "-play.json";

/// What `--loop-timing` was asked to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoopTimingArgs {
    /// Folder holding one subfolder per operation.
    pub root: PathBuf,
    /// Whether the caller named `root`; a named folder has to exist.
    pub named_root: bool,
    /// Most rows to list.
    pub limit: usize,
    /// Print JSON instead of the table.
    pub json: bool,
}

/// One play report's timing block.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TimingRow {
    /// Operation folder name.
    pub run: String,
    /// Report file name.
    pub report: String,
    /// Last write, in seconds since 1970.
    pub modified: f64,
    /// Frames the loop timed.
    pub frames: Value,
    /// Frames that sent input.
    pub inputs: Value,
    /// Capture to finished read.
    pub capture_to_read_ms: Value,
    /// Read to decision.
    pub decide_ms: Value,
    /// Decision to input sent.
    pub dispatch_ms: Value,
    /// Capture to input sent.
    pub capture_to_input_ms: Value,
}

/// Where the application keeps its operations, under the given local application data folder.
pub fn operations_root(local_app_data: Option<PathBuf>) -> PathBuf {
    local_app_data
        .unwrap_or_else(|| PathBuf::from("."))
        .join("Maelstrom")
        .join("operations")
}

/// Parses `--loop-timing [folder] [--limit N] [--json]`, refusing anything else.
pub fn parse_loop_timing_args(
    args: &[String],
    default_root: &Path,
) -> Result<LoopTimingArgs, String> {
    if args.first().map(String::as_str) != Some("--loop-timing") {
        return Err(String::from("--loop-timing must be the first argument"));
    }
    let (mut root, mut limit, mut json) = (None, None, false);
    let mut rest = args[1..].iter();
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            "--json" if !json => json = true,
            "--limit" if limit.is_none() => {
                let value = rest.next().and_then(|v| v.parse::<usize>().ok());
                limit = Some(value.ok_or("--limit needs a whole number")?);
            }
            folder if !folder.starts_with('-') && root.is_none() => {
                root = Some(PathBuf::from(folder));
            }
            other => return Err(format!("unexpected --loop-timing argument '{other}'")),
        }
    }
    Ok(LoopTimingArgs {
        named_root: root.is_some(),
        root: root.unwrap_or_else(|| default_root.to_path_buf()),
        limit: limit.unwrap_or(DEFAULT_LIMIT),
        json,
    })
}

fn read_row(path: &Path) -> Option<TimingRow> {
    let file = fs::File::open(path).ok()?;
    let modified = file.metadata().ok()?.modified().ok()?;
    let mut raw = Vec::new();
    file.take(MAX_REPORT_BYTES + 1).read_to_end(&mut raw).ok()?;
    if raw.len() as u64 > MAX_REPORT_BYTES {
        return None;
    }
    let report: Value = serde_json::from_slice(&raw).ok()?;
    let timing = report.get("timing")?.as_object()?;
    let field = |name: &str| timing.get(name).cloned().unwrap_or(Value::Null);
    let count = |name: &str| timing.get(name).cloned().unwrap_or_else(|| 0.into());
    let name = |part: Option<&std::ffi::OsStr>| part.map(|p| p.to_string_lossy().into_owned());
    Some(TimingRow {
        run: name(path.parent().and_then(Path::file_name))?,
        report: name(path.file_name())?,
        modified: modified.duration_since(UNIX_EPOCH).ok()?.as_secs_f64(),
        frames: count("frames"),
        inputs: count("inputs"),
        capture_to_read_ms: field("captureToReadMs"),
        decide_ms: field("decideMs"),
        dispatch_ms: field("dispatchMs"),
        capture_to_input_ms: field("captureToInputMs"),
    })
}

fn entries(folder: &Path) -> impl Iterator<Item = PathBuf> {
    fs::read_dir(folder)
        .into_iter()
        .flatten()
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
}

/// The timed play reports below `args.root`, newest first.
pub fn collect_timing(args: &LoopTimingArgs) -> Result<Vec<TimingRow>, String> {
    if args.named_root && !args.root.is_dir() {
        return Err(format!("no such folder: {}", args.root.display()));
    }
    let mut rows: Vec<TimingRow> = entries(&args.root)
        .flat_map(|run| entries(&run))
        .filter(|path| {
            path.file_name().is_some_and(|name| {
                name.to_string_lossy()
                    .to_ascii_lowercase()
                    .ends_with(REPORT_SUFFIX)
            })
        })
        .filter_map(|path| read_row(&path))
        .collect();
    rows.sort_by(|a, b| {
        b.modified
            .total_cmp(&a.modified)
            .then_with(|| (&a.run, &a.report).cmp(&(&b.run, &b.report)))
    });
    rows.truncate(args.limit);
    Ok(rows)
}

fn shown(value: &Value) -> String {
    match value {
        Value::Null => String::from("-"),
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

/// `median/p95/worst` of one stage, or `-` when the loop recorded no samples for it.
fn cell(stats: &Value) -> String {
    if !stats.is_object() {
        return String::from("-");
    }
    ["P50", "P95", "Max"]
        .map(|key| shown(&stats[key]))
        .join("/")
}

/// The table `--loop-timing` prints.
pub fn format_timing_table(rows: &[TimingRow]) -> String {
    if rows.is_empty() {
        return String::from(
            "No play reports with timing yet (they appear after the next live rounds).\n",
        );
    }
    let line = |cells: [&str; 7]| {
        let [report, frames, inputs, read, decide, dispatch, total] = cells;
        format!(
            "{report:<26} {frames:>6} {inputs:>6}  {read:>14} {decide:>12} {dispatch:>14} {total:>16}\n"
        )
    };
    let mut out = String::from("ms as median/p95/worst\n");
    out.push_str(&line([
        "report",
        "frames",
        "inputs",
        "read",
        "decide",
        "dispatch",
        "capture->input",
    ]));
    for row in rows {
        out.push_str(&line([
            &row.report,
            &shown(&row.frames),
            &shown(&row.inputs),
            &cell(&row.capture_to_read_ms),
            &cell(&row.decide_ms),
            &cell(&row.dispatch_ms),
            &cell(&row.capture_to_input_ms),
        ]));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, SystemTime};

    struct Folder(PathBuf);

    impl Folder {
        fn new(label: &str) -> Self {
            let path =
                std::env::temp_dir().join(format!("loop-timing-{label}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).expect("mkdir");
            Self(path)
        }

        /// Writes `run/report`, last written `age` seconds ago.
        fn report(&self, run: &str, report: &str, body: &str, age: u64) {
            fs::create_dir_all(self.0.join(run)).expect("mkdir run");
            let path = self.0.join(run).join(report);
            fs::write(&path, body).expect("write report");
            fs::File::options()
                .write(true)
                .open(&path)
                .and_then(|file| file.set_modified(SystemTime::now() - Duration::from_secs(age)))
                .expect("set time");
        }

        fn args(&self, extra: &[&str]) -> LoopTimingArgs {
            let mut args = vec![String::from("--loop-timing"), self.0.display().to_string()];
            args.extend(extra.iter().map(|a| a.to_string()));
            parse_loop_timing_args(&args, Path::new("unused")).expect("parse")
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    const TIMED: &str = r#"{"reason":"end-panel","timing":{"frames":100,"inputs":40,
        "captureToReadMs":{"N":100,"P50":12,"P95":20,"Max":31},
        "decideMs":{"N":100,"P50":1.5,"P95":3,"Max":6},
        "dispatchMs":{"N":40,"P50":30,"P95":45,"Max":60},
        "captureToInputMs":null}}"#;

    #[test]
    fn lists_timed_reports_newest_first_and_skips_the_rest() {
        let folder = Folder::new("list");
        folder.report("older", "doodle-doug-play.json", TIMED, 600);
        folder.report("newer", "Hot-Shots-PLAY.json", TIMED, 60);
        folder.report(
            "untimed",
            "skull-riders-play.json",
            r#"{"reason":"old"}"#,
            1,
        );
        folder.report("broken", "hot-shots-play.json", "not json", 1);
        folder.report("other", "summary.json", TIMED, 1);

        let rows = collect_timing(&folder.args(&[])).expect("collect");
        let runs: Vec<&str> = rows.iter().map(|row| row.run.as_str()).collect();
        assert_eq!(runs, ["newer", "older"]);
        let table = format_timing_table(&rows);
        assert_eq!(table.lines().count(), 4);
        assert!(table.contains("12/20/31"));
        assert!(table.contains("1.5/3/6"));
        assert!(table
            .lines()
            .nth(2)
            .is_some_and(|line| line.ends_with(" -")));
        let json = serde_json::to_value(&rows).expect("json");
        assert_eq!(json[0]["captureToReadMs"]["P95"], 20);
        assert!(json[0]["captureToInputMs"].is_null());

        let one = collect_timing(&folder.args(&["--limit", "1"])).expect("collect");
        assert_eq!(one.len(), 1);
        assert_eq!(one[0].run, "newer");
    }

    #[test]
    fn says_plainly_when_nothing_has_timing_and_refuses_a_missing_folder() {
        let folder = Folder::new("empty");
        let rows = collect_timing(&folder.args(&["--json"])).expect("collect");
        assert!(rows.is_empty());
        assert!(format_timing_table(&rows).starts_with("No play reports with timing yet"));

        let mut missing = folder.args(&[]);
        missing.root = folder.0.join("gone");
        assert!(collect_timing(&missing).is_err());
        missing.named_root = false;
        assert!(collect_timing(&missing).expect("default folder").is_empty());
    }

    #[test]
    fn arguments_are_strict() {
        let parse = |args: &[&str]| {
            let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
            parse_loop_timing_args(&args, Path::new("default"))
        };
        let plain = parse(&["--loop-timing"]).expect("plain");
        assert_eq!(plain.root, PathBuf::from("default"));
        assert_eq!(
            (plain.limit, plain.json, plain.named_root),
            (20, false, false)
        );
        for bad in [
            &["x", "--loop-timing"][..],
            &["--loop-timing", "a", "b"],
            &["--loop-timing", "--limit"],
            &["--loop-timing", "--limit", "-1"],
            &["--loop-timing", "--json", "--json"],
            &["--loop-timing", "--all"],
        ] {
            assert!(parse(bad).is_err(), "{bad:?}");
        }
        assert_eq!(
            operations_root(Some(PathBuf::from("base"))),
            Path::new("base").join("Maelstrom").join("operations")
        );
    }
}
