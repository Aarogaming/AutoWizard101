//! `offline_diego_tools`: Pure-Rust offline Dueling Diego observer and recorded-pack CLI tools.
//!
//! Replaces `tools/diego_vision.py` (CLI/PNG pack loader), `tools/diego_game_pack.py`,
//! `tools/diego_report.py`, `tools/check_diego_report.py`, `tools/offline_report_store.py`, and
//! `tools/build_diego_tutorial_pack.py` with native Rust commands routed through the data service:
//! - `--diego-observe <PACK_DIR> <FRAME_PNG>... [--threshold <0.8..0.999>]`
//! - `--diego-pack <REPLAY_JSON> [--output <DIR>]`
//! - `--diego-check-report <REPORT_JSON>`
//! - `--diego-report (--pack <PACK_DIR> --frame <FRAME_PNG> | --demo) --output <REPORT_JSON>`
//! - `--diego-tutorial-pack [--frames <DIR>] [--output <DIR>] [--annotations <JSON>]`
//!
//! # Safety & Fail-Closed Boundaries
//! - Offline, read-only observation and data-only pack construction: sends zero input, attaches
//!   zero hooks, and never opens a live client window.
//! - All file reads are bounded (`1 MiB` manifest, `16 MiB` PNG or replay JSON) and reject
//!   symlinks and parent-directory escapes (`..`).
//! - `--diego-pack --output <DIR>` refuses to overwrite the input replay file and writes
//!   `<DIR>/pack.json` atomically via a sibling temp file.
//! - CLI argument parsing rejects leading tokens, unknown/duplicate/valueless flags, and missing
//!   arguments so caller mistakes never run silently.

use maelstrom_core::data_service::{CallSpec, MasterRegistry, ModuleRegistry};
use maelstrom_reflex::diego_vision::{
    is_safe_example_filename, DiegoExamplePack, DiegoObserveRequest, DiegoObserver,
    DiegoObserverReport, DiegoRect, DiegoSceneTracker, ObserveDiegoFrame, RgbImage,
    DEFAULT_SIMILARITY_THRESHOLD, MAX_EXAMPLES,
};
use serde_json::{json, Map, Value};
use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[CallSpec {
        capability: "platform.diego.offline-tools",
        inputs: &[
            "command-line",
            "diego-pack-dir",
            "png-frames",
            "replay-json",
        ],
        outputs: &["diego-observer-report", "diego-recorded-pack"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[
        "reflex.vision.diego-observe",
        "platform.pack.validate-offline",
    ],
};

/// Maximum JSON manifest size (`1 MiB`, matching `offline_game_pack::DEFAULT_DATA_LIMIT_BYTES`).
const MAX_MANIFEST_BYTES: u64 = 1_048_576;
/// Maximum validated offline Diego report size (`256 KiB`, matching `tools/check_diego_report.py::MAX_BYTES`).
pub const MAX_DIEGO_REPORT_BYTES: u64 = 256 * 1024;
/// Maximum PNG or saved replay JSON file size (`16 MiB`).
const MAX_ASSET_BYTES: u64 = 16 * 1_048_576;
/// Maximum decoded PNG pixel count (`3840 x 2160` 4K ceiling to bound memory).
const MAX_IMAGE_PIXELS: u64 = 8_294_400;
/// Maximum frames evaluated in a single `--diego-observe` invocation.
const MAX_OBSERVE_FRAMES: usize = 512;
/// Standard 8-byte PNG signature.
const PNG_SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];

/// Canonical pack ID matching `tools/diego_game_pack.py::PACK_ID`.
pub const DIEGO_PACK_ID: &str = "diego-recorded";
/// Canonical game ID matching `tools/diego_game_pack.py::GAME_ID`.
pub const DIEGO_GAME_ID: &str = "dueling-diego";

/// Parsed CLI command for `--diego-observe` or `--diego-pack`.
#[derive(Debug, Clone, PartialEq)]
pub enum DiegoCliCommand {
    /// Run offline example-based observation across one or more PNG frames.
    Observe {
        /// Directory containing `examples.json` and referenced `.png` crops.
        pack_dir: PathBuf,
        /// Ordered sequence of PNG frames to evaluate through one `DiegoSceneTracker`.
        frames: Vec<PathBuf>,
        /// Normalized similarity threshold in `0.8..=0.999`.
        threshold: f64,
    },
    /// Build a schema-2 Dueling Diego recorded pack from a saved replay JSON.
    Pack {
        /// Saved replay JSON path containing `training` labels and optional `heldOut` entries.
        replay: PathBuf,
        /// Optional output directory where `pack.json` will be written atomically.
        output_dir: Option<PathBuf>,
    },
    /// Validate an offline Diego observer report JSON (`tools/check_diego_report.py` parity).
    CheckReport {
        /// Path to the offline observer report JSON (`<= 256 KiB`).
        report: PathBuf,
    },
    /// Produce and atomically publish an offline single-frame Diego report (`tools/diego_report.py` parity).
    Report {
        /// Example pack directory (required unless `demo` is `true`).
        pack_dir: Option<PathBuf>,
        /// Single PNG frame path (required unless `demo` is `true`).
        frame: Option<PathBuf>,
        /// Destination report JSON file written via validated sibling temp file.
        output: PathBuf,
        /// Generate synthetic plumbing demo fixtures instead of reading disk inputs.
        demo: bool,
    },
    /// Build a local reference example pack from reviewed tutorial crops (`tools/build_diego_tutorial_pack.py` parity).
    TutorialPack {
        /// Folder containing reviewed `648x400` game-area crops.
        frames_dir: PathBuf,
        /// Empty destination directory for `examples.json`, PNG crops, and `provenance.json`.
        output_dir: PathBuf,
        /// Path to `diego_tutorial_annotations.json`.
        annotations: PathBuf,
    },
}

/// Runs a `--diego-*` offline command, or returns `None` when none of the flags is present.
pub fn run(args: &[String], registry: &MasterRegistry) -> Option<Result<Value, String>> {
    let is_diego = args.iter().any(|a| {
        matches!(
            a.as_str(),
            "--diego-observe"
                | "--diego-pack"
                | "--diego-check-report"
                | "--diego-report"
                | "--diego-tutorial-pack"
        )
    });
    if !is_diego {
        return None;
    }
    Some(parse_diego_args(args).and_then(|cmd| execute_diego_command(cmd, registry)))
}

/// Strictly parses `--diego-observe` or `--diego-pack`, rejecting leading words, unknown flags,
/// duplicate flags, and missing values.
pub fn parse_diego_args(args: &[String]) -> Result<DiegoCliCommand, String> {
    let Some(first) = args.first().map(String::as_str) else {
        return Err(String::from("missing diego command"));
    };
    match first {
        "--diego-observe" => {
            let mut positional: Vec<PathBuf> = Vec::new();
            let mut threshold: Option<f64> = None;
            let mut i = 1;
            while i < args.len() {
                match args[i].as_str() {
                    "--threshold" => {
                        if threshold.is_some() {
                            return Err(String::from("duplicate --threshold argument"));
                        }
                        let val = args
                            .get(i + 1)
                            .ok_or_else(|| String::from("--threshold requires a value"))?;
                        let parsed: f64 = val
                            .parse()
                            .map_err(|_| format!("invalid --threshold '{val}'"))?;
                        threshold = Some(parsed);
                        i += 2;
                    }
                    other if other.starts_with("--") => {
                        return Err(format!("unexpected option '{other}' for --diego-observe"));
                    }
                    pos => {
                        positional.push(PathBuf::from(pos));
                        i += 1;
                    }
                }
            }
            if positional.len() < 2 {
                return Err(String::from(
                    "--diego-observe requires <PACK_DIR> <FRAME_PNG>... [--threshold <0.8..0.999>]",
                ));
            }
            let pack_dir = positional.remove(0);
            if positional.len() > MAX_OBSERVE_FRAMES {
                return Err(format!(
                    "--diego-observe accepts at most {MAX_OBSERVE_FRAMES} frames per call"
                ));
            }
            Ok(DiegoCliCommand::Observe {
                pack_dir,
                frames: positional,
                threshold: threshold.unwrap_or(DEFAULT_SIMILARITY_THRESHOLD),
            })
        }
        "--diego-pack" => {
            let mut replay: Option<PathBuf> = None;
            let mut output_dir: Option<PathBuf> = None;
            let mut i = 1;
            while i < args.len() {
                match args[i].as_str() {
                    "--output" => {
                        if output_dir.is_some() {
                            return Err(String::from("duplicate --output argument"));
                        }
                        let val = args
                            .get(i + 1)
                            .ok_or_else(|| String::from("--output requires a directory path"))?;
                        output_dir = Some(PathBuf::from(val));
                        i += 2;
                    }
                    other if other.starts_with("--") => {
                        return Err(format!("unexpected option '{other}' for --diego-pack"));
                    }
                    pos => {
                        if replay.is_some() {
                            return Err(format!(
                                "unexpected extra argument '{pos}' for --diego-pack"
                            ));
                        }
                        replay = Some(PathBuf::from(pos));
                        i += 1;
                    }
                }
            }
            let Some(replay) = replay else {
                return Err(String::from(
                    "--diego-pack requires <REPLAY_JSON> [--output <DIR>]",
                ));
            };
            Ok(DiegoCliCommand::Pack { replay, output_dir })
        }
        "--diego-check-report" => {
            if args.len() != 2 || args[1].starts_with("--") {
                return Err(String::from("--diego-check-report requires <REPORT_JSON>"));
            }
            Ok(DiegoCliCommand::CheckReport {
                report: PathBuf::from(&args[1]),
            })
        }
        "--diego-report" => {
            let mut pack_dir: Option<PathBuf> = None;
            let mut frame: Option<PathBuf> = None;
            let mut output: Option<PathBuf> = None;
            let mut demo = false;
            let mut i = 1;
            while i < args.len() {
                match args[i].as_str() {
                    "--pack" => {
                        if pack_dir.is_some() {
                            return Err(String::from("duplicate --pack argument"));
                        }
                        let val = args
                            .get(i + 1)
                            .ok_or_else(|| String::from("--pack requires a directory path"))?;
                        pack_dir = Some(PathBuf::from(val));
                        i += 2;
                    }
                    "--frame" => {
                        if frame.is_some() {
                            return Err(String::from("duplicate --frame argument"));
                        }
                        let val = args
                            .get(i + 1)
                            .ok_or_else(|| String::from("--frame requires a PNG file path"))?;
                        frame = Some(PathBuf::from(val));
                        i += 2;
                    }
                    "--output" => {
                        if output.is_some() {
                            return Err(String::from("duplicate --output argument"));
                        }
                        let val = args
                            .get(i + 1)
                            .ok_or_else(|| String::from("--output requires a file path"))?;
                        output = Some(PathBuf::from(val));
                        i += 2;
                    }
                    "--demo" => {
                        if demo {
                            return Err(String::from("duplicate --demo argument"));
                        }
                        demo = true;
                        i += 1;
                    }
                    other => {
                        return Err(format!("unexpected argument '{other}' for --diego-report"));
                    }
                }
            }
            let Some(output) = output else {
                return Err(String::from("--diego-report requires --output <REPORT_JSON>"));
            };
            if demo {
                if pack_dir.is_some() || frame.is_some() {
                    return Err(String::from(
                        "--diego-report --demo does not accept --pack or --frame",
                    ));
                }
            } else if pack_dir.is_none() || frame.is_none() {
                return Err(String::from(
                    "Supply --pack and --frame, or use --demo.",
                ));
            }
            Ok(DiegoCliCommand::Report {
                pack_dir,
                frame,
                output,
                demo,
            })
        }
        "--diego-tutorial-pack" => {
            let mut frames_dir: Option<PathBuf> = None;
            let mut output_dir: Option<PathBuf> = None;
            let mut annotations: Option<PathBuf> = None;
            let mut i = 1;
            while i < args.len() {
                match args[i].as_str() {
                    "--frames" => {
                        if frames_dir.is_some() {
                            return Err(String::from("duplicate --frames argument"));
                        }
                        let val = args
                            .get(i + 1)
                            .ok_or_else(|| String::from("--frames requires a directory path"))?;
                        frames_dir = Some(PathBuf::from(val));
                        i += 2;
                    }
                    "--output" => {
                        if output_dir.is_some() {
                            return Err(String::from("duplicate --output argument"));
                        }
                        let val = args
                            .get(i + 1)
                            .ok_or_else(|| String::from("--output requires a directory path"))?;
                        output_dir = Some(PathBuf::from(val));
                        i += 2;
                    }
                    "--annotations" => {
                        if annotations.is_some() {
                            return Err(String::from("duplicate --annotations argument"));
                        }
                        let val = args
                            .get(i + 1)
                            .ok_or_else(|| String::from("--annotations requires a JSON path"))?;
                        annotations = Some(PathBuf::from(val));
                        i += 2;
                    }
                    other => {
                        return Err(format!(
                            "unexpected argument '{other}' for --diego-tutorial-pack"
                        ));
                    }
                }
            }
            Ok(DiegoCliCommand::TutorialPack {
                frames_dir: frames_dir
                    .unwrap_or_else(|| PathBuf::from(".local/diego-observer/tutorial")),
                output_dir: output_dir
                    .unwrap_or_else(|| PathBuf::from(".local/diego-observer/tutorial-pack")),
                annotations: annotations
                    .unwrap_or_else(|| PathBuf::from("tools/diego_tutorial_annotations.json")),
            })
        }
        _ => Err(String::from(
            "--diego-observe, --diego-pack, --diego-check-report, --diego-report, or --diego-tutorial-pack must be the first argument",
        )),
    }
}

/// Executes a parsed [`DiegoCliCommand`] through the data service registry.
pub fn execute_diego_command(
    cmd: DiegoCliCommand,
    registry: &MasterRegistry,
) -> Result<Value, String> {
    match cmd {
        DiegoCliCommand::Observe {
            pack_dir,
            frames,
            threshold,
        } => {
            let pack = load_diego_example_pack(&pack_dir)?;
            let mut tracker = DiegoSceneTracker::new();
            let mut reports = Vec::with_capacity(frames.len());
            for (idx, frame_path) in frames.iter().enumerate() {
                let image = load_png_rgb(frame_path)?;
                let report = registry
                    .call::<ObserveDiegoFrame, _>(
                        &DiegoObserver,
                        DiegoObserveRequest {
                            image: &image,
                            pack: &pack,
                            threshold,
                            tracker: Some(&mut tracker),
                            frame_id: idx as i64,
                        },
                    )
                    .map_err(|e| format!("diego observe refused: {e:?}"))??;
                reports.push(observer_report_to_json(&report));
            }
            if reports.len() == 1 {
                Ok(reports.into_iter().next().unwrap_or(Value::Null))
            } else {
                Ok(json!({
                    "mode": "offline-observer",
                    "inputSent": false,
                    "packDir": pack_dir.display().to_string(),
                    "frameCount": reports.len(),
                    "reports": reports,
                }))
            }
        }
        DiegoCliCommand::Pack { replay, output_dir } => {
            if registry.resolve("platform.pack.validate-offline").is_none() {
                return Err(String::from(
                    "platform.pack.validate-offline capability is not registered",
                ));
            }
            let (pack, mut summary) = build_diego_recorded_pack(&replay)?;
            if let Some(dir) = output_dir {
                let written = write_diego_pack_atomic(&pack, &replay, &dir)?;
                if let Some(obj) = summary.as_object_mut() {
                    obj.insert(
                        String::from("written"),
                        Value::String(written.display().to_string()),
                    );
                }
            }
            Ok(summary)
        }
        DiegoCliCommand::CheckReport { report } => {
            let data = load_diego_report_file(&report)?;
            Ok(json!({
                "validOfflineReport": true,
                "mode": data["mode"],
                "inputSent": data["inputSent"],
            }))
        }
        DiegoCliCommand::Report {
            pack_dir,
            frame,
            output,
            demo,
        } => {
            let (pack, image) = if demo {
                let (demo_pack, mut frames) = synthetic_diego_demo()?;
                let first = frames
                    .drain(..)
                    .next()
                    .ok_or_else(|| String::from("synthetic demo generated no frames"))?;
                (demo_pack, first)
            } else {
                let pdir = pack_dir.ok_or_else(|| String::from("missing --pack"))?;
                let fpath = frame.ok_or_else(|| String::from("missing --frame"))?;
                if let (Ok(in_can), Ok(out_can)) =
                    (fs::canonicalize(&fpath), fs::canonicalize(&output))
                {
                    if in_can == out_can {
                        return Err(String::from(
                            "output report path must not overwrite the input frame",
                        ));
                    }
                }
                (load_diego_example_pack(&pdir)?, load_png_rgb(&fpath)?)
            };
            let report = registry
                .call::<ObserveDiegoFrame, _>(
                    &DiegoObserver,
                    DiegoObserveRequest {
                        image: &image,
                        pack: &pack,
                        threshold: DEFAULT_SIMILARITY_THRESHOLD,
                        tracker: None,
                        frame_id: 0,
                    },
                )
                .map_err(|e| format!("diego observe refused: {e:?}"))??;
            let mut result = observer_report_to_json(&report);
            if let Some(obj) = result.as_object_mut() {
                obj.insert(String::from("syntheticDemo"), Value::Bool(demo));
            }
            save_diego_report_atomic(&output, &result)?;
            Ok(json!({
                "ok": true,
                "output": output.display().to_string(),
                "syntheticDemo": demo,
                "mode": "offline-observer",
                "inputSent": false,
            }))
        }
        DiegoCliCommand::TutorialPack {
            frames_dir,
            output_dir,
            annotations,
        } => build_diego_tutorial_pack(&frames_dir, &output_dir, &annotations, registry),
    }
}

/// Decodes a local non-symlink PNG file into an owned [`RgbImage`].
#[cfg(windows)]
pub fn load_png_rgb(path: &Path) -> Result<RgbImage, String> {
    use windows::{
        Graphics::Imaging::{
            BitmapAlphaMode, BitmapDecoder, BitmapPixelFormat, BitmapTransform,
            ColorManagementMode, ExifOrientationMode,
        },
        Storage::Streams::{DataWriter, InMemoryRandomAccessStream},
    };

    let bytes = read_bounded_non_symlink(path, MAX_ASSET_BYTES)?;
    if bytes.len() < PNG_SIGNATURE.len() || bytes[..PNG_SIGNATURE.len()] != PNG_SIGNATURE {
        return Err(format!("'{}' is not a valid PNG file", path.display()));
    }

    let stream =
        InMemoryRandomAccessStream::new().map_err(|e| format!("create memory stream: {e}"))?;
    let writer =
        DataWriter::CreateDataWriter(&stream).map_err(|e| format!("create data writer: {e}"))?;
    writer
        .WriteBytes(&bytes)
        .map_err(|e| format!("stage PNG bytes: {e}"))?;
    writer
        .StoreAsync()
        .map_err(|e| format!("store PNG async: {e}"))?
        .get()
        .map_err(|e| format!("store PNG wait: {e}"))?;
    writer
        .FlushAsync()
        .map_err(|e| format!("flush PNG async: {e}"))?
        .get()
        .map_err(|e| format!("flush PNG wait: {e}"))?;
    let _ = writer.DetachStream();
    stream
        .Seek(0)
        .map_err(|e| format!("rewind PNG stream: {e}"))?;

    let decoder = BitmapDecoder::CreateAsync(&stream)
        .map_err(|e| format!("create PNG decoder: {e}"))?
        .get()
        .map_err(|e| format!("decode PNG '{}': {e}", path.display()))?;
    let width = decoder
        .PixelWidth()
        .map_err(|e| format!("read PNG width: {e}"))?;
    let height = decoder
        .PixelHeight()
        .map_err(|e| format!("read PNG height: {e}"))?;
    if width == 0
        || height == 0
        || u64::from(width).saturating_mul(u64::from(height)) > MAX_IMAGE_PIXELS
    {
        return Err(format!(
            "PNG '{}' dimensions {width}x{height} exceed supported bounds",
            path.display()
        ));
    }
    let transform = BitmapTransform::new().map_err(|e| format!("bitmap transform: {e}"))?;
    let provider = decoder
        .GetPixelDataTransformedAsync(
            BitmapPixelFormat::Rgba8,
            BitmapAlphaMode::Ignore,
            &transform,
            ExifOrientationMode::IgnoreExifOrientation,
            ColorManagementMode::DoNotColorManage,
        )
        .map_err(|e| format!("request RGBA8 pixels: {e}"))?
        .get()
        .map_err(|e| format!("decode RGBA8 pixels: {e}"))?;
    let rgba = provider
        .DetachPixelData()
        .map_err(|e| format!("detach RGBA8 pixels: {e}"))?;
    let expected_rgba = (width as usize)
        .checked_mul(height as usize)
        .and_then(|px| px.checked_mul(4))
        .ok_or_else(|| String::from("PNG pixel buffer overflow"))?;
    if rgba.len() != expected_rgba {
        return Err(format!(
            "decoded RGBA length {} does not match {}x{}x4",
            rgba.len(),
            width,
            height
        ));
    }

    let mut rgb = Vec::with_capacity(
        (width as usize)
            .saturating_mul(height as usize)
            .saturating_mul(3),
    );
    for px in rgba.chunks_exact(4) {
        rgb.push(px[0]);
        rgb.push(px[1]);
        rgb.push(px[2]);
    }
    RgbImage::new(width, height, rgb)
}

/// Non-Windows fallback returning an explicit unsupported-platform error.
#[cfg(not(windows))]
pub fn load_png_rgb(_path: &Path) -> Result<RgbImage, String> {
    Err(String::from("WinRT PNG decoding requires Windows"))
}

/// Loads and validates a Dueling Diego example pack folder (`examples.json` + local `.png` crops),
/// enforcing strict directory containment and rejecting symlinks and path escapes.
pub fn load_diego_example_pack(folder: &Path) -> Result<DiegoExamplePack, String> {
    let canonical_folder = fs::canonicalize(folder)
        .map_err(|e| format!("cannot resolve pack folder '{}': {e}", folder.display()))?;
    let manifest_path = canonical_folder.join("examples.json");
    let raw = read_bounded_non_symlink(&manifest_path, MAX_MANIFEST_BYTES)?;
    let data: Value = serde_json::from_slice(&raw)
        .map_err(|e| format!("invalid examples.json in '{}': {e}", folder.display()))?;
    let Some(obj) = data.as_object() else {
        return Err(String::from("Unsupported example pack version."));
    };
    if obj.get("version").and_then(Value::as_i64) != Some(1) {
        return Err(String::from("Unsupported example pack version."));
    }
    let size = parse_u32_pair(obj.get("size"), "Invalid example image size.")?;
    let roi = parse_rect(obj.get("roi"))?;
    let mut pack = DiegoExamplePack::new(size, roi)?;

    let Some(entries) = obj.get("examples").and_then(Value::as_array) else {
        return Err(String::from("An example pack supports up to 80 examples."));
    };
    if entries.len() > MAX_EXAMPLES {
        return Err(String::from("An example pack supports up to 80 examples."));
    }

    for entry in entries {
        let Some(entry_obj) = entry.as_object() else {
            return Err(String::from("Unrecognized example label."));
        };
        let label = entry_obj
            .get("label")
            .and_then(Value::as_str)
            .ok_or_else(|| String::from("Unrecognized example label."))?;
        let file = entry_obj.get("file").and_then(Value::as_str).unwrap_or("");
        if !is_safe_example_filename(file) {
            return Err(String::from(
                "Example files must be PNGs inside the pack folder.",
            ));
        }
        let crop_path = canonical_folder.join(file);
        let meta = fs::symlink_metadata(&crop_path)
            .map_err(|e| format!("cannot inspect example '{}': {e}", crop_path.display()))?;
        if meta.file_type().is_symlink() {
            return Err(String::from(
                "Example files must be PNGs inside the pack folder.",
            ));
        }
        let resolved = fs::canonicalize(&crop_path)
            .map_err(|e| format!("cannot resolve example '{}': {e}", crop_path.display()))?;
        if !resolved.starts_with(&canonical_folder) {
            return Err(String::from(
                "Example files must be PNGs inside the pack folder.",
            ));
        }
        let crop = load_png_rgb(&resolved)?;
        pack.add_crop(label, file, crop)?;
    }

    Ok(pack)
}

/// Serializes a [`DiegoObserverReport`] using the exact camelCase wire schema of
/// `tools/diego_vision.py::report` (`tools/fixtures/diego_observer/v1/valid/*.json`).
pub fn observer_report_to_json(report: &DiegoObserverReport) -> Value {
    let detections: Vec<Value> = report
        .detections
        .iter()
        .map(|d| {
            json!({
                "label": d.label,
                "box": d.rect.to_array(),
                "similarity": d.similarity,
            })
        })
        .collect();
    let tracks: Vec<Value> = report
        .tracks
        .iter()
        .map(|t| {
            json!({
                "label": t.detection.label,
                "box": t.detection.rect.to_array(),
                "consecutiveFrames": t.consecutive_frames,
                "relativeMotion": t.relative_motion.as_str(),
            })
        })
        .collect();
    json!({
        "mode": report.mode,
        "inputSent": report.input_sent,
        "sourceSize": report.source_size,
        "playArea": report.play_area,
        "exampleCount": report.example_count,
        "similarityThreshold": report.similarity_threshold,
        "detections": detections,
        "tracks": tracks,
        "suggestions": report.suggestions,
        "spawnSequenceAssumed": report.spawn_sequence_assumed,
        "limitations": report.limitations,
    })
}

/// Converts a Dueling Diego label into its canonical pack state identifier
/// (`tools/diego_game_pack.py::state_for`).
pub fn diego_state_for(label: &str) -> String {
    format!(
        "diego.{}",
        label.trim().to_ascii_lowercase().replace(' ', "-")
    )
}

/// Builds and validates a schema-2 Dueling Diego recorded-reference draft pack from a saved
/// owner replay JSON (`tools/diego_game_pack.py::build` + `proposals` parity).
///
/// Returns `(validated_pack_json, cli_summary_json)`.
pub fn build_diego_recorded_pack(replay_path: &Path) -> Result<(Value, Value), String> {
    let raw = read_bounded_non_symlink(replay_path, MAX_ASSET_BYTES)?;
    let replay: Value = serde_json::from_slice(&raw)
        .map_err(|e| format!("invalid replay JSON '{}': {e}", replay_path.display()))?;
    let Some(replay_obj) = replay.as_object() else {
        return Err(String::from("replay JSON must be an object"));
    };

    let mut labels = BTreeSet::<String>::new();
    if let Some(training) = replay_obj.get("training").and_then(Value::as_array) {
        for entry in training {
            if let Some(label) = entry.get("label").and_then(Value::as_str) {
                labels.insert(label.to_string());
            }
        }
    }
    if labels.is_empty() {
        return Err(String::from("the saved replay has no training labels"));
    }

    let actions = json!([
        {"id": "attack-high", "title": "High attack (A)", "key": "A", "duration_ms": 143},
        {"id": "attack-mid", "title": "Middle attack (S)", "key": "S", "duration_ms": 143},
        {"id": "attack-low", "title": "Low attack (D)", "key": "D", "duration_ms": 143},
        {"id": "jump-forward", "title": "Forward jump (W)", "key": "W", "duration_ms": 100},
    ]);

    let skills: Vec<Value> = labels
        .iter()
        .map(|label| {
            let action_id = if label == "Barrel" {
                "jump-forward"
            } else {
                "attack-mid"
            };
            json!({
                "id": format!("respond-{}", label.to_ascii_lowercase().replace(' ', "-")),
                "when": { "state": diego_state_for(label) },
                "propose": {
                    "type": "action",
                    "parameters": { "action_id": action_id },
                },
            })
        })
        .collect();

    let source_receipt = replay_obj
        .get("sourceReceipt")
        .and_then(Value::as_str)
        .unwrap_or("");
    let pack = json!({
        "schema_version": 2,
        "pack_id": DIEGO_PACK_ID,
        "title": "Dueling Diego recorded-reference pack",
        "game_id": DIEGO_GAME_ID,
        "version": "0.1.0",
        "status": "draft",
        "capabilities": ["object-observation", "bounded-action-proposal"],
        "actions": actions,
        "skills": skills,
        "fixtures": [],
        "dependencies": [
            replay_path.display().to_string(),
            source_receipt,
            "ProjectMaelstrom/Utilities/W101DuelingDiegoPlay.cs",
            "docs/coordination/results/W101-DIEGO-NATIVE-PLAY-01.md",
        ],
    });
    crate::offline_game_pack::validate_pack(&pack)?;

    let held_out = replay_obj
        .get("heldOut")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let held_out_proposals = diego_held_out_proposals(&pack, held_out)?;
    let skill_states: Vec<String> = labels.iter().map(|l| diego_state_for(l)).collect();

    let summary = json!({
        "pack_id": DIEGO_PACK_ID,
        "schema_version": 2,
        "source": replay_path.display().to_string(),
        "labels": skill_states,
        "held_out_proposals": held_out_proposals,
        "note": "data-only pack from saved owner recording; no input sent, no live proof, not qualified",
    });

    Ok((pack, summary))
}

/// Evaluates data-only proposals for the replay's held-out observation booleans
/// (`tools/diego_game_pack.py::proposals` parity).
pub fn diego_held_out_proposals(pack: &Value, held_out: &[Value]) -> Result<Vec<Value>, String> {
    let mut result = Vec::new();
    for observation in held_out {
        let mut states = Vec::new();
        if observation.get("diegoOK").and_then(Value::as_bool) == Some(true) {
            states.push(diego_state_for("Diego"));
        }
        if observation.get("barrelOK").and_then(Value::as_bool) == Some(true) {
            states.push(diego_state_for("Barrel"));
        }
        for state in states {
            let mut obs = Map::new();
            obs.insert(String::from("state"), Value::String(state));
            result.extend(crate::offline_game_pack::propose_for_observation(
                pack, &obs,
            )?);
        }
    }
    Ok(result)
}

fn write_diego_pack_atomic(
    pack: &Value,
    replay_path: &Path,
    output_dir: &Path,
) -> Result<PathBuf, String> {
    fs::create_dir_all(output_dir)
        .map_err(|e| format!("create output dir '{}': {e}", output_dir.display()))?;
    let canonical_out = fs::canonicalize(output_dir)
        .map_err(|e| format!("resolve output dir '{}': {e}", output_dir.display()))?;
    let target = canonical_out.join("pack.json");
    if let Ok(canonical_replay) = fs::canonicalize(replay_path) {
        if canonical_replay == target {
            return Err(String::from(
                "output pack.json must not overwrite the input replay file",
            ));
        }
    }
    if target.exists() {
        let meta = fs::symlink_metadata(&target)
            .map_err(|e| format!("inspect '{}': {e}", target.display()))?;
        if meta.file_type().is_symlink() {
            return Err(String::from("refusing to overwrite symlinked pack.json"));
        }
    }
    let tmp = canonical_out.join("pack.json.tmp");
    let mut encoded =
        serde_json::to_string_pretty(pack).map_err(|e| format!("serialize pack JSON: {e}"))?;
    encoded.push('\n');
    fs::write(&tmp, encoded.as_bytes())
        .map_err(|e| format!("write temporary pack '{}': {e}", tmp.display()))?;
    fs::rename(&tmp, &target).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("finalize pack '{}': {e}", target.display())
    })?;
    Ok(target)
}

fn read_bounded_non_symlink(path: &Path, max_bytes: u64) -> Result<Vec<u8>, String> {
    let meta = fs::symlink_metadata(path)
        .map_err(|e| format!("cannot inspect '{}': {e}", path.display()))?;
    if meta.file_type().is_symlink() {
        return Err(format!("refusing symlink '{}'", path.display()));
    }
    if !meta.is_file() {
        return Err(format!("'{}' is not a regular file", path.display()));
    }
    if meta.len() > max_bytes {
        return Err(format!(
            "'{}' exceeds maximum size of {max_bytes} bytes",
            path.display()
        ));
    }
    let file = File::open(path).map_err(|e| format!("open '{}': {e}", path.display()))?;
    let mut buf = Vec::new();
    file.take(max_bytes.saturating_add(1))
        .read_to_end(&mut buf)
        .map_err(|e| format!("read '{}': {e}", path.display()))?;
    if buf.len() as u64 > max_bytes {
        return Err(format!(
            "'{}' exceeds maximum size of {max_bytes} bytes",
            path.display()
        ));
    }
    Ok(buf)
}

fn parse_u32_pair(val: Option<&Value>, err: &str) -> Result<(u32, u32), String> {
    let Some(arr) = val.and_then(Value::as_array) else {
        return Err(err.to_string());
    };
    if arr.len() != 2 {
        return Err(err.to_string());
    }
    let w = arr[0]
        .as_u64()
        .and_then(|v| u32::try_from(v).ok())
        .filter(|&v| v > 0)
        .ok_or_else(|| err.to_string())?;
    let h = arr[1]
        .as_u64()
        .and_then(|v| u32::try_from(v).ok())
        .filter(|&v| v > 0)
        .ok_or_else(|| err.to_string())?;
    Ok((w, h))
}

fn parse_rect(val: Option<&Value>) -> Result<DiegoRect, String> {
    let err = "A selection must contain four whole-number coordinates.";
    let Some(arr) = val.and_then(Value::as_array) else {
        return Err(err.to_string());
    };
    if arr.len() != 4 {
        return Err(err.to_string());
    }
    let mut nums = [0u32; 4];
    for (idx, item) in arr.iter().enumerate() {
        nums[idx] = item
            .as_u64()
            .and_then(|v| u32::try_from(v).ok())
            .ok_or_else(|| err.to_string())?;
    }
    Ok(DiegoRect::new(nums[0], nums[1], nums[2], nums[3]))
}

/// Validates a decoded JSON value against the strict offline Diego observer report contract
/// (`tools/check_diego_report.py::validate_report` parity).
pub fn validate_diego_report(data: &Value) -> Result<(), String> {
    let Some(obj) = data.as_object() else {
        return Err(String::from("Report must be an object."));
    };
    const REQUIRED: &[&str] = &[
        "mode",
        "inputSent",
        "sourceSize",
        "playArea",
        "exampleCount",
        "similarityThreshold",
        "detections",
        "tracks",
        "suggestions",
        "spawnSequenceAssumed",
        "limitations",
    ];
    let mut missing: Vec<&str> = REQUIRED
        .iter()
        .copied()
        .filter(|k| !obj.contains_key(*k))
        .collect();
    if !missing.is_empty() {
        missing.sort_unstable();
        return Err(format!("Missing report fields: {}", missing.join(", ")));
    }
    if obj.get("mode").and_then(Value::as_str) != Some("offline-observer")
        || obj.get("inputSent") != Some(&Value::Bool(false))
        || obj.get("spawnSequenceAssumed") != Some(&Value::Bool(false))
    {
        return Err(String::from(
            "Only offline reports without input or assumed spawn sequence are accepted by this fixture checker.",
        ));
    }

    let check_int_min = |v: &Value, min: i64| -> Option<i64> {
        let n = v.as_i64()?;
        (n >= min).then_some(n)
    };
    let check_finite = |v: Option<&Value>, min: f64, max: f64| -> bool {
        let Some(val) = v else {
            return false;
        };
        if val.is_boolean() {
            return false;
        }
        let Some(f) = val.as_f64() else {
            return false;
        };
        f.is_finite() && (min..=max).contains(&f)
    };
    let check_box = |v: Option<&Value>, bounds: [i64; 4]| -> Result<[i64; 4], String> {
        let Some(arr) = v.and_then(Value::as_array) else {
            return Err(String::from("Invalid integer rectangle."));
        };
        if arr.len() != 4 {
            return Err(String::from("Invalid integer rectangle."));
        }
        let mut rect = [0i64; 4];
        for (idx, item) in arr.iter().enumerate() {
            rect[idx] =
                check_int_min(item, 0).ok_or_else(|| String::from("Invalid integer rectangle."))?;
        }
        let [x, y, w, h] = rect;
        let [bx, by, bw, bh] = bounds;
        if w <= 0
            || h <= 0
            || x < bx
            || y < by
            || x.saturating_add(w) > bx.saturating_add(bw)
            || y.saturating_add(h) > by.saturating_add(bh)
        {
            return Err(String::from(
                "Rectangle is empty or outside its coordinate bounds.",
            ));
        }
        Ok(rect)
    };

    let Some(size_arr) = obj.get("sourceSize").and_then(Value::as_array) else {
        return Err(String::from("Invalid source dimensions."));
    };
    if size_arr.len() != 2 {
        return Err(String::from("Invalid source dimensions."));
    }
    let Some(sw) = check_int_min(&size_arr[0], 1).filter(|&v| v <= 16_384) else {
        return Err(String::from("Invalid source dimensions."));
    };
    let Some(sh) = check_int_min(&size_arr[1], 1).filter(|&v| v <= 16_384) else {
        return Err(String::from("Invalid source dimensions."));
    };
    let play_area = check_box(obj.get("playArea"), [0, 0, sw, sh])?;

    if obj
        .get("exampleCount")
        .and_then(|v| check_int_min(v, 0))
        .is_none()
        || !check_finite(obj.get("similarityThreshold"), 0.8, 0.999)
    {
        return Err(String::from("Invalid example count or matching threshold."));
    }

    for field in ["detections", "tracks"] {
        let Some(items) = obj.get(field).and_then(Value::as_array) else {
            return Err(format!("Invalid or excessive {field}"));
        };
        if items.len() > 1024 {
            return Err(format!("Invalid or excessive {field}"));
        }
        for item in items {
            let Some(item_obj) = item.as_object() else {
                return Err(String::from(
                    "Object label must be a nonempty bounded string.",
                ));
            };
            let Some(label) = item_obj.get("label").and_then(Value::as_str) else {
                return Err(String::from(
                    "Object label must be a nonempty bounded string.",
                ));
            };
            let label_chars = label.chars().count();
            if !(1..=256).contains(&label_chars) {
                return Err(String::from(
                    "Object label must be a nonempty bounded string.",
                ));
            }
            check_box(item_obj.get("box"), play_area)?;
            if field == "detections" && !check_finite(item_obj.get("similarity"), 0.0, 1.0) {
                return Err(String::from(
                    "Similarity must be finite and between zero and one.",
                ));
            }
            if field == "tracks" {
                let valid_frames = item_obj
                    .get("consecutiveFrames")
                    .and_then(|v| check_int_min(v, 1))
                    .is_some();
                let valid_motion = matches!(
                    item_obj.get("relativeMotion").and_then(Value::as_str),
                    Some("unknown" | "approaching" | "receding" | "steady")
                );
                if !valid_frames || !valid_motion {
                    return Err(String::from("Invalid track evidence."));
                }
            }
        }
    }

    let Some(suggestions) = obj.get("suggestions").and_then(Value::as_array) else {
        return Err(String::from("Invalid suggestion strings."));
    };
    if suggestions.len() > 64
        || suggestions
            .iter()
            .any(|v| v.as_str().map_or(true, |s| s.chars().count() > 4096))
    {
        return Err(String::from("Invalid suggestion strings."));
    }

    let valid_limitations = obj
        .get("limitations")
        .and_then(Value::as_str)
        .is_some_and(|s| {
            let n = s.chars().count();
            (1..=8192).contains(&n)
        });
    if !valid_limitations {
        return Err(String::from("Explicit report limitations are required."));
    }

    if let Some(synth) = obj.get("syntheticDemo") {
        if !synth.is_boolean() {
            return Err(String::from(
                "syntheticDemo must be a boolean when present.",
            ));
        }
    }
    Ok(())
}

/// Loads and validates a Diego report file, enforcing the `256 KiB` byte budget BEFORE parsing and
/// rejecting duplicate JSON keys or non-finite constants (`tools/check_diego_report.py::load_report`).
pub fn load_diego_report_file(path: &Path) -> Result<Value, String> {
    let meta = fs::symlink_metadata(path)
        .map_err(|e| format!("cannot inspect '{}': {e}", path.display()))?;
    if meta.file_type().is_symlink() {
        return Err(format!("refusing symlink '{}'", path.display()));
    }
    if !meta.is_file() {
        return Err(format!("'{}' is not a regular file", path.display()));
    }
    let file = File::open(path).map_err(|e| format!("open '{}': {e}", path.display()))?;
    let mut raw = Vec::new();
    file.take(MAX_DIEGO_REPORT_BYTES.saturating_add(1))
        .read_to_end(&mut raw)
        .map_err(|e| format!("read '{}': {e}", path.display()))?;
    if raw.len() as u64 > MAX_DIEGO_REPORT_BYTES {
        return Err(String::from(
            "Report exceeds the local 256 KiB fixture limit.",
        ));
    }
    let data = crate::offline_game_pack::decode_strict_json(&raw)?;
    validate_diego_report(&data)?;
    Ok(data)
}

/// Atomically publishes a validated Diego report via a sibling temporary file so readers never
/// observe partial or invalid JSON (`tools/offline_report_store.py::save_report` parity).
pub fn save_diego_report_atomic(path: &Path, data: &Value) -> Result<(), String> {
    let mut encoded =
        serde_json::to_string_pretty(data).map_err(|e| format!("serialize report: {e}"))?;
    encoded.push('\n');
    if encoded.len() as u64 > MAX_DIEGO_REPORT_BYTES {
        return Err(String::from("Report exceeds the local 256 KiB limit."));
    }
    if path.exists() {
        let meta =
            fs::symlink_metadata(path).map_err(|e| format!("inspect '{}': {e}", path.display()))?;
        if meta.file_type().is_symlink() {
            return Err(String::from("refusing to overwrite symlinked report"));
        }
    }
    let parent = match path.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."),
    };
    fs::create_dir_all(parent)
        .map_err(|e| format!("create report directory '{}': {e}", parent.display()))?;
    let file_stem = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("report.json");
    let tmp = parent.join(format!(".diego-report-{file_stem}.tmp"));
    let write_and_publish = || -> Result<(), String> {
        {
            use std::io::Write;
            let mut f = File::create(&tmp)
                .map_err(|e| format!("create temp report '{}': {e}", tmp.display()))?;
            f.write_all(encoded.as_bytes())
                .map_err(|e| format!("write temp report '{}': {e}", tmp.display()))?;
            f.sync_all()
                .map_err(|e| format!("sync temp report '{}': {e}", tmp.display()))?;
        }
        let _ = load_diego_report_file(&tmp)?;
        fs::rename(&tmp, path).map_err(|e| format!("publish report '{}': {e}", path.display()))?;
        Ok(())
    };
    let res = write_and_publish();
    if res.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    res
}

/// Generates a deterministic synthetic `760x420` example pack and 3-frame sequence for plumbing
/// verification (`tools/diego_vision.py::demo` parity).
pub fn synthetic_diego_demo() -> Result<(DiegoExamplePack, Vec<RgbImage>), String> {
    let (width, height) = (760u32, 420u32);
    let make_bg = || -> Vec<u8> {
        let mut buf = Vec::with_capacity((width as usize) * (height as usize) * 3);
        for _ in 0..(width * height) {
            buf.extend_from_slice(&[30, 43, 61]);
        }
        buf
    };
    // Deterministic splitmix64 PRNG seeded at 24101 (`tools/diego_vision.py::demo`) producing
    // textured `[30..240)` RGB patches for synthetic Diego (`55x76`) and Barrel (`45x45`).
    let mut state: u64 = 24_101;
    let mut next_byte = || -> u8 {
        state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^= z >> 31;
        30u8.saturating_add((z % 210) as u8)
    };
    let make_patch = |pw: u32, ph: u32, gen_byte: &mut dyn FnMut() -> u8| -> Vec<u8> {
        let mut out = Vec::with_capacity((pw as usize) * (ph as usize) * 3);
        for _ in 0..(pw * ph * 3) {
            out.push(gen_byte());
        }
        out
    };
    let player_patch = make_patch(55, 76, &mut next_byte);
    let barrel_patch = make_patch(45, 45, &mut next_byte);

    let stamp = |canvas: &mut [u8], x0: u32, y0: u32, pw: u32, ph: u32, patch: &[u8]| {
        for py in 0..ph {
            let dst_off = (((y0 + py) * width + x0) as usize) * 3;
            let src_off = ((py * pw) as usize) * 3;
            let row_bytes = (pw as usize) * 3;
            canvas[dst_off..dst_off + row_bytes]
                .copy_from_slice(&patch[src_off..src_off + row_bytes]);
        }
    };

    let mut f0 = make_bg();
    stamp(&mut f0, 120, 230, 55, 76, &player_patch);
    stamp(&mut f0, 550, 261, 45, 45, &barrel_patch);

    let mut f1 = make_bg();
    stamp(&mut f1, 120, 230, 55, 76, &player_patch);
    stamp(&mut f1, 470, 261, 45, 45, &barrel_patch);

    let mut f2 = make_bg();
    stamp(&mut f2, 120, 230, 55, 76, &player_patch);
    stamp(&mut f2, 390, 261, 45, 45, &barrel_patch);

    let img0 = RgbImage::new(width, height, f0)?;
    let img1 = RgbImage::new(width, height, f1)?;
    let img2 = RgbImage::new(width, height, f2)?;

    let mut pack = DiegoExamplePack::new((width, height), DiegoRect::new(70, 58, 620, 290))?;
    pack.add_from_image(
        &img0,
        DiegoRect::new(120, 230, 55, 76),
        "Diego",
        "diego.png",
    )?;
    pack.add_from_image(
        &img0,
        DiegoRect::new(550, 261, 45, 45),
        "Barrel",
        "barrel.png",
    )?;
    Ok((pack, vec![img0, img1, img2]))
}

/// Decodes any WinRT-supported raster image (`.png`, `.jpg`, `.bmp`) into an owned [`RgbImage`].
#[cfg(windows)]
pub fn load_image_rgb(path: &Path) -> Result<RgbImage, String> {
    use windows::{
        Graphics::Imaging::{
            BitmapAlphaMode, BitmapDecoder, BitmapPixelFormat, BitmapTransform,
            ColorManagementMode, ExifOrientationMode,
        },
        Storage::Streams::{DataWriter, InMemoryRandomAccessStream},
    };

    let bytes = read_bounded_non_symlink(path, MAX_ASSET_BYTES)?;
    let stream =
        InMemoryRandomAccessStream::new().map_err(|e| format!("create memory stream: {e}"))?;
    let writer =
        DataWriter::CreateDataWriter(&stream).map_err(|e| format!("create data writer: {e}"))?;
    writer
        .WriteBytes(&bytes)
        .map_err(|e| format!("stage image bytes: {e}"))?;
    writer
        .StoreAsync()
        .map_err(|e| format!("store image async: {e}"))?
        .get()
        .map_err(|e| format!("store image wait: {e}"))?;
    writer
        .FlushAsync()
        .map_err(|e| format!("flush image async: {e}"))?
        .get()
        .map_err(|e| format!("flush image wait: {e}"))?;
    let _ = writer.DetachStream();
    stream
        .Seek(0)
        .map_err(|e| format!("rewind image stream: {e}"))?;

    let decoder = BitmapDecoder::CreateAsync(&stream)
        .map_err(|e| format!("create image decoder: {e}"))?
        .get()
        .map_err(|e| format!("decode image '{}': {e}", path.display()))?;
    let width = decoder
        .PixelWidth()
        .map_err(|e| format!("read image width: {e}"))?;
    let height = decoder
        .PixelHeight()
        .map_err(|e| format!("read image height: {e}"))?;
    if width == 0
        || height == 0
        || u64::from(width).saturating_mul(u64::from(height)) > MAX_IMAGE_PIXELS
    {
        return Err(format!(
            "image '{}' dimensions {width}x{height} exceed supported bounds",
            path.display()
        ));
    }
    let transform = BitmapTransform::new().map_err(|e| format!("bitmap transform: {e}"))?;
    let provider = decoder
        .GetPixelDataTransformedAsync(
            BitmapPixelFormat::Rgba8,
            BitmapAlphaMode::Ignore,
            &transform,
            ExifOrientationMode::IgnoreExifOrientation,
            ColorManagementMode::DoNotColorManage,
        )
        .map_err(|e| format!("request RGBA8 pixels: {e}"))?
        .get()
        .map_err(|e| format!("decode RGBA8 pixels: {e}"))?;
    let rgba = provider
        .DetachPixelData()
        .map_err(|e| format!("detach RGBA8 pixels: {e}"))?;
    let expected_rgba = (width as usize)
        .checked_mul(height as usize)
        .and_then(|px| px.checked_mul(4))
        .ok_or_else(|| String::from("image pixel buffer overflow"))?;
    if rgba.len() != expected_rgba {
        return Err(format!(
            "decoded RGBA length {} does not match {}x{}x4",
            rgba.len(),
            width,
            height
        ));
    }
    let mut rgb = Vec::with_capacity(
        (width as usize)
            .saturating_mul(height as usize)
            .saturating_mul(3),
    );
    for px in rgba.chunks_exact(4) {
        rgb.push(px[0]);
        rgb.push(px[1]);
        rgb.push(px[2]);
    }
    RgbImage::new(width, height, rgb)
}

#[cfg(not(windows))]
/// Non-Windows fallback returning an explicit unsupported-platform error.
pub fn load_image_rgb(_path: &Path) -> Result<RgbImage, String> {
    Err(String::from("WinRT image decoding requires Windows"))
}

/// Encodes an [`RgbImage`] as a standard 8-bit RGBA PNG file on disk via WinRT `BitmapEncoder`.
#[cfg(windows)]
pub fn save_png_rgb(path: &Path, image: &RgbImage) -> Result<(), String> {
    use windows::{
        Graphics::Imaging::{BitmapAlphaMode, BitmapEncoder, BitmapPixelFormat},
        Storage::Streams::{DataReader, InMemoryRandomAccessStream},
    };

    let stream =
        InMemoryRandomAccessStream::new().map_err(|e| format!("create memory stream: {e}"))?;
    let encoder_id =
        BitmapEncoder::PngEncoderId().map_err(|e| format!("query PNG encoder ID: {e}"))?;
    let encoder = BitmapEncoder::CreateAsync(encoder_id, &stream)
        .map_err(|e| format!("create PNG encoder: {e}"))?
        .get()
        .map_err(|e| format!("init PNG encoder: {e}"))?;

    let mut rgba = Vec::with_capacity(
        (image.width as usize)
            .saturating_mul(image.height as usize)
            .saturating_mul(4),
    );
    for px in image.rgb.chunks_exact(3) {
        rgba.extend_from_slice(&[px[0], px[1], px[2], 255]);
    }
    encoder
        .SetPixelData(
            BitmapPixelFormat::Rgba8,
            BitmapAlphaMode::Ignore,
            image.width,
            image.height,
            96.0,
            96.0,
            &rgba,
        )
        .map_err(|e| format!("stage PNG pixels: {e}"))?;
    encoder
        .FlushAsync()
        .map_err(|e| format!("flush PNG encoder async: {e}"))?
        .get()
        .map_err(|e| format!("flush PNG encoder: {e}"))?;

    let size = stream
        .Size()
        .map_err(|e| format!("read PNG stream size: {e}"))?;
    let size_u32 = u32::try_from(size).map_err(|_| String::from("PNG output exceeds u32"))?;
    stream
        .Seek(0)
        .map_err(|e| format!("rewind PNG output stream: {e}"))?;
    let input = stream
        .GetInputStreamAt(0)
        .map_err(|e| format!("open PNG input stream: {e}"))?;
    let reader =
        DataReader::CreateDataReader(&input).map_err(|e| format!("create PNG data reader: {e}"))?;
    reader
        .LoadAsync(size_u32)
        .map_err(|e| format!("load PNG bytes async: {e}"))?
        .get()
        .map_err(|e| format!("load PNG bytes: {e}"))?;
    let mut bytes = vec![0u8; size_u32 as usize];
    reader
        .ReadBytes(&mut bytes)
        .map_err(|e| format!("read encoded PNG bytes: {e}"))?;
    fs::write(path, &bytes).map_err(|e| format!("write PNG '{}': {e}", path.display()))
}

#[cfg(not(windows))]
/// Non-Windows fallback returning an explicit unsupported-platform error.
pub fn save_png_rgb(_path: &Path, _image: &RgbImage) -> Result<(), String> {
    Err(String::from("WinRT PNG encoding requires Windows"))
}

/// Builds a local reference example pack from reviewed tutorial crops into an empty destination
/// directory (`tools/build_diego_tutorial_pack.py::build` parity).
pub fn build_diego_tutorial_pack(
    frames_folder: &Path,
    destination: &Path,
    annotations_path: &Path,
    registry: &MasterRegistry,
) -> Result<Value, String> {
    if destination.exists() {
        let mut entries = fs::read_dir(destination)
            .map_err(|e| format!("inspect destination '{}': {e}", destination.display()))?;
        if entries.next().is_some() {
            return Err(String::from(
                "Choose an empty destination; existing example packs are never overwritten.",
            ));
        }
    }
    let raw_ann = read_bounded_non_symlink(annotations_path, MAX_MANIFEST_BYTES)?;
    let annotation = crate::offline_game_pack::decode_strict_json(&raw_ann)?;
    let Some(ann_obj) = annotation.as_object() else {
        return Err(String::from("Invalid tutorial annotations object."));
    };
    let expected_size = parse_u32_pair(ann_obj.get("sourceSize"), "Invalid sourceSize.")?;
    let play_area = parse_rect(ann_obj.get("playArea"))?;
    let Some(examples) = ann_obj.get("examples").and_then(Value::as_array) else {
        return Err(String::from("Missing tutorial examples array."));
    };
    let Some(held_out) = ann_obj.get("heldOut").and_then(Value::as_array) else {
        return Err(String::from("Missing tutorial heldOut array."));
    };

    let mut frame_names = BTreeSet::new();
    for item in examples.iter().chain(held_out.iter()) {
        let name = item
            .get("frame")
            .and_then(Value::as_str)
            .ok_or_else(|| String::from("Missing frame filename in tutorial annotations."))?;
        if name.is_empty()
            || name.contains('/')
            || name.contains('\\')
            || name.contains(':')
            || name.contains("..")
        {
            return Err(format!("Unsafe frame filename '{name}'"));
        }
        frame_names.insert(name.to_string());
    }

    let mut images = std::collections::BTreeMap::new();
    for name in &frame_names {
        let img = load_image_rgb(&frames_folder.join(name))?;
        if img.size() != expected_size {
            return Err(format!(
                "{name}: expected the reviewed {}x{} game-area crop.",
                expected_size.0, expected_size.1
            ));
        }
        images.insert(name.clone(), img);
    }

    fs::create_dir_all(destination)
        .map_err(|e| format!("create destination '{}': {e}", destination.display()))?;
    let mut pack = DiegoExamplePack::new(expected_size, play_area)?;
    let mut manifest_entries = Vec::with_capacity(examples.len());
    let mut training_frames = BTreeSet::new();

    for (idx, entry) in examples.iter().enumerate() {
        let frame_name = entry
            .get("frame")
            .and_then(Value::as_str)
            .ok_or_else(|| String::from("Missing example frame"))?;
        let label = entry
            .get("label")
            .and_then(Value::as_str)
            .ok_or_else(|| String::from("Missing example label"))?;
        let rect = parse_rect(entry.get("box"))?;
        let file = format!("example-{:04}.png", idx + 1);
        let source = images
            .get(frame_name)
            .ok_or_else(|| format!("unloaded frame '{frame_name}'"))?;
        pack.add_from_image(source, rect, label, &file)?;
        let crop = source.crop(rect)?;
        save_png_rgb(&destination.join(&file), &crop)?;
        manifest_entries.push(json!({ "label": label, "file": file }));
        training_frames.insert(frame_name.to_string());
    }

    let examples_manifest = json!({
        "version": 1,
        "size": [expected_size.0, expected_size.1],
        "roi": [play_area.x, play_area.y, play_area.width, play_area.height],
        "examples": manifest_entries,
    });
    let mut manifest_text = serde_json::to_string_pretty(&examples_manifest)
        .map_err(|e| format!("serialize examples.json: {e}"))?;
    manifest_text.push('\n');
    fs::write(destination.join("examples.json"), manifest_text.as_bytes())
        .map_err(|e| format!("write examples.json: {e}"))?;

    let mut held_out_full = Vec::with_capacity(held_out.len());
    let mut held_out_summary = Vec::with_capacity(held_out.len());
    for entry in held_out {
        let frame_name = entry
            .get("frame")
            .and_then(Value::as_str)
            .ok_or_else(|| String::from("Missing heldOut frame"))?;
        let expected_labels: BTreeSet<String> = entry
            .get("expectedLabels")
            .and_then(Value::as_array)
            .ok_or_else(|| String::from("Missing heldOut expectedLabels"))?
            .iter()
            .filter_map(|v| v.as_str().map(str::to_owned))
            .collect();
        let source = images
            .get(frame_name)
            .ok_or_else(|| format!("unloaded heldOut frame '{frame_name}'"))?;
        let report = registry
            .call::<ObserveDiegoFrame, _>(
                &DiegoObserver,
                DiegoObserveRequest {
                    image: source,
                    pack: &pack,
                    threshold: DEFAULT_SIMILARITY_THRESHOLD,
                    tracker: None,
                    frame_id: 0,
                },
            )
            .map_err(|e| format!("diego observe refused: {e:?}"))??;
        let report_json = observer_report_to_json(&report);
        let actual_labels: BTreeSet<String> =
            report.detections.iter().map(|d| d.label.clone()).collect();
        let detected_vec: Vec<String> = actual_labels.iter().cloned().collect();
        let missing_vec: Vec<String> = expected_labels
            .difference(&actual_labels)
            .cloned()
            .collect();
        let expected_list = entry.get("expectedLabels").cloned().unwrap_or(Value::Null);
        held_out_summary.push(json!({
            "frame": frame_name,
            "expectedLabels": expected_list,
            "detectedLabels": detected_vec,
            "missingLabels": missing_vec,
        }));
        held_out_full.push(json!({
            "frame": frame_name,
            "expectedLabels": entry.get("expectedLabels").cloned().unwrap_or(Value::Null),
            "detectedLabels": detected_vec,
            "missingLabels": missing_vec,
            "report": report_json,
        }));
    }

    let provenance = json!({
        "source": ann_obj.get("source").cloned().unwrap_or(Value::Null),
        "credit": ann_obj.get("credit").cloned().unwrap_or(Value::Null),
        "exampleCount": manifest_entries.len(),
        "trainingFrames": training_frames.into_iter().collect::<Vec<_>>(),
        "heldOut": held_out_full,
        "liveClientValidated": false,
        "neuralNetworkTrained": false,
        "limitations": "Small historical reference pack. Held-out results are not a general accuracy estimate. Scale/layout and additional poses need current-client validation.",
    });
    let mut prov_text = serde_json::to_string_pretty(&provenance)
        .map_err(|e| format!("serialize provenance.json: {e}"))?;
    prov_text.push('\n');
    fs::write(destination.join("provenance.json"), prov_text.as_bytes())
        .map_err(|e| format!("write provenance.json: {e}"))?;

    Ok(json!({
        "exampleCount": manifest_entries.len(),
        "heldOut": held_out_summary,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data_server::MaelstromDataServer;

    fn repo_root() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("crates")
            .parent()
            .expect("repo root")
            .to_path_buf()
    }

    #[cfg(windows)]
    #[test]
    fn diego_observe_matches_checked_in_v1_golden_fixtures_exactly() {
        let fixtures = repo_root()
            .join("tools")
            .join("fixtures")
            .join("diego_observer")
            .join("v1");
        let pack_dir = fixtures.join("pack");
        let frames_dir = fixtures.join("frames");
        let valid_dir = fixtures.join("valid");

        let server = MaelstromDataServer::default();
        let args = vec![
            String::from("--diego-observe"),
            pack_dir.display().to_string(),
            frames_dir.join("frame-0000.png").display().to_string(),
            frames_dir.join("frame-0001.png").display().to_string(),
            frames_dir.join("frame-0002.png").display().to_string(),
        ];
        let result = run(&args, server.categorized.modules())
            .expect("handled")
            .expect("observe ok");
        let reports = result["reports"].as_array().expect("3 reports");
        assert_eq!(reports.len(), 3);

        for idx in 0..3 {
            let expected_raw =
                fs::read_to_string(valid_dir.join(format!("frame-000{idx}.json"))).expect("golden");
            let mut expected: Value = serde_json::from_str(&expected_raw).expect("parse golden");
            expected
                .as_object_mut()
                .expect("golden obj")
                .remove("syntheticDemo");
            assert_eq!(
                reports[idx], expected,
                "mismatch on diego_observer/v1 golden frame-000{idx}.json"
            );
        }

        // Negative frame must produce zero detections and an Unknown suggestion.
        let neg_args = vec![
            String::from("--diego-observe"),
            pack_dir.display().to_string(),
            frames_dir.join("negative.png").display().to_string(),
        ];
        let neg = run(&neg_args, server.categorized.modules())
            .expect("handled")
            .expect("neg ok");
        assert_eq!(neg["detections"].as_array().expect("dets").len(), 0);
        assert!(neg["suggestions"][0]
            .as_str()
            .expect("suggestion")
            .contains("Unknown"));
    }

    #[test]
    fn diego_pack_matches_python_contract_and_writes_validated_pack_json() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let replay_path = tmp.path().join("replay.json");
        let replay_doc = json!({
            "sourceReceipt": ".local/diego-shared-burst-20261122-002744/visit.json",
            "training": [
                {"label": "Diego", "box": [1, 2, 3, 4]},
                {"label": "Barrel", "box": [5, 6, 7, 8]},
            ],
            "heldOut": [
                {"diegoOK": true, "barrelOK": false},
                {"diegoOK": false, "barrelOK": true},
            ],
        });
        fs::write(
            &replay_path,
            serde_json::to_string_pretty(&replay_doc).unwrap(),
        )
        .expect("write replay");

        let out_dir = tmp.path().join("out");
        let server = MaelstromDataServer::default();
        let args = vec![
            String::from("--diego-pack"),
            replay_path.display().to_string(),
            String::from("--output"),
            out_dir.display().to_string(),
        ];
        let summary = run(&args, server.categorized.modules())
            .expect("handled")
            .expect("pack ok");
        assert_eq!(summary["pack_id"], DIEGO_PACK_ID);
        assert_eq!(summary["schema_version"], 2);
        let props = summary["held_out_proposals"].as_array().expect("proposals");
        assert_eq!(props.len(), 2);
        assert_eq!(props[0]["resolved_action"]["key"], "S");
        assert_eq!(props[1]["resolved_action"]["key"], "W");

        let written = out_dir.join("pack.json");
        let (loaded, _, _) =
            crate::offline_game_pack::load_pack_with_hash(&written).expect("roundtrip load_pack");
        assert_eq!(loaded["pack_id"], DIEGO_PACK_ID);
        assert_eq!(loaded["game_id"], DIEGO_GAME_ID);

        // Empty training list must fail closed.
        let empty_path = tmp.path().join("empty.json");
        fs::write(&empty_path, r#"{"training":[]}"#).expect("write empty");
        assert!(build_diego_recorded_pack(&empty_path).is_err());
    }

    #[test]
    fn cli_parser_rejects_leading_tokens_unknown_flags_and_withdrawn_capabilities() {
        assert!(parse_diego_args(&[
            String::from("extra"),
            String::from("--diego-pack"),
            String::from("r.json"),
        ])
        .is_err());
        assert!(parse_diego_args(&[
            String::from("--diego-observe"),
            String::from("pack"),
            String::from("f.png"),
            String::from("--bogus"),
        ])
        .is_err());
        assert!(parse_diego_args(&[
            String::from("--diego-pack"),
            String::from("r.json"),
            String::from("--output"),
        ])
        .is_err());

        // Withdrawing capability from an empty registry fails closed.
        let empty_registry = MasterRegistry::default();
        let tmp = tempfile::tempdir().expect("tempdir");
        let replay = tmp.path().join("r.json");
        fs::write(&replay, r#"{"training":[{"label":"Diego"}]}"#).expect("write");
        let res = run(
            &[String::from("--diego-pack"), replay.display().to_string()],
            &empty_registry,
        )
        .expect("handled");
        assert!(res.is_err());
    }

    #[test]
    fn diego_check_report_enforces_all_v1_fixture_cases_and_byte_budget() {
        let fixtures = repo_root()
            .join("tools")
            .join("fixtures")
            .join("diego_observer")
            .join("v1");
        let manifest_raw = fs::read(fixtures.join("manifest.json")).expect("read manifest");
        let manifest = crate::offline_game_pack::decode_strict_json(&manifest_raw).expect("parse");
        let cases = manifest["cases"].as_array().expect("cases array");
        assert_eq!(cases.len(), 16);
        for case in cases {
            let rel = case["path"].as_str().expect("case path");
            let expect = case["expect"].as_str().expect("case expect");
            let label = case["case"].as_str().unwrap_or(rel);
            let res = load_diego_report_file(&fixtures.join(rel));
            if expect == "accept" {
                let doc = res.unwrap_or_else(|e| panic!("expected accept on {label} ({rel}): {e}"));
                assert_eq!(doc["inputSent"], Value::Bool(false));
            } else {
                assert!(res.is_err(), "expected reject on {label} ({rel}), got Ok");
            }
        }

        let unknown = load_diego_report_file(&fixtures.join("valid/unknown.json")).expect("unk");
        assert_eq!(unknown["detections"].as_array().expect("dets").len(), 0);
        assert!(unknown["suggestions"][0]
            .as_str()
            .unwrap_or("")
            .contains("Unknown"));
        let extra =
            load_diego_report_file(&fixtures.join("valid/additional-field.json")).expect("extra");
        assert!(extra.get("futureReadOnlyMetadata").is_some());

        let tmp = tempfile::tempdir().expect("tempdir");
        let oversize = tmp.path().join("oversize.json");
        fs::write(&oversize, vec![b' '; (MAX_DIEGO_REPORT_BYTES as usize) + 1]).expect("write");
        let err = load_diego_report_file(&oversize).expect_err("oversize must fail");
        assert!(err.contains("exceeds"), "{err}");
    }

    #[cfg(windows)]
    #[test]
    fn diego_report_and_tutorial_pack_commands_roundtrip_atomically() {
        let fixtures = repo_root()
            .join("tools")
            .join("fixtures")
            .join("diego_observer")
            .join("v1");
        let tmp = tempfile::tempdir().expect("tempdir");
        let out_report = tmp.path().join("single.json");
        let server = MaelstromDataServer::default();

        // 1. Headless `--diego-report` matches pinned `valid/single-frame.json` (with syntheticDemo=false).
        let args = vec![
            String::from("--diego-report"),
            String::from("--pack"),
            fixtures.join("pack").display().to_string(),
            String::from("--frame"),
            fixtures.join("frames/frame-0000.png").display().to_string(),
            String::from("--output"),
            out_report.display().to_string(),
        ];
        let summary = run(&args, server.categorized.modules())
            .expect("handled")
            .expect("report ok");
        assert_eq!(summary["ok"], true);
        let actual = load_diego_report_file(&out_report).expect("load actual");
        let mut expected =
            load_diego_report_file(&fixtures.join("valid/single-frame.json")).expect("expected");
        expected["syntheticDemo"] = Value::Bool(false);
        assert_eq!(actual, expected);

        // 2. `--diego-report --demo` publishes a valid synthetic report.
        let demo_out = tmp.path().join("demo.json");
        let demo_res = run(
            &[
                String::from("--diego-report"),
                String::from("--demo"),
                String::from("--output"),
                demo_out.display().to_string(),
            ],
            server.categorized.modules(),
        )
        .expect("handled")
        .expect("demo ok");
        assert_eq!(demo_res["syntheticDemo"], true);
        let demo_loaded = load_diego_report_file(&demo_out).expect("load demo");
        assert_eq!(demo_loaded["syntheticDemo"], true);

        // 3. `--diego-tutorial-pack` builds an example pack into an empty directory and refuses overwrite.
        let frames_dir = tmp.path().join("tutorial-frames");
        fs::create_dir_all(&frames_dir).expect("mkdir frames");
        let (_, demo_frames) = synthetic_diego_demo().expect("demo frames");
        let frame_crop = demo_frames[0]
            .crop(DiegoRect::new(60, 10, 648, 400))
            .expect("crop 648x400");
        save_png_rgb(&frames_dir.join("f0.png"), &frame_crop).expect("save f0");
        let ann_path = tmp.path().join("annotations.json");
        fs::write(
            &ann_path,
            serde_json::to_string_pretty(&json!({
                "version": 1,
                "source": "synthetic-test",
                "credit": "unit-test",
                "sourceSize": [648, 400],
                "playArea": [0, 45, 648, 355],
                "examples": [
                    {"frame": "f0.png", "label": "Diego", "box": [60, 220, 55, 76]},
                    {"frame": "f0.png", "label": "Barrel", "box": [490, 251, 45, 45]}
                ],
                "heldOut": [
                    {"frame": "f0.png", "expectedLabels": ["Diego", "Barrel"]}
                ]
            }))
            .unwrap(),
        )
        .expect("write ann");

        let pack_out = tmp.path().join("tutorial-pack");
        let tut = run(
            &[
                String::from("--diego-tutorial-pack"),
                String::from("--frames"),
                frames_dir.display().to_string(),
                String::from("--output"),
                pack_out.display().to_string(),
                String::from("--annotations"),
                ann_path.display().to_string(),
            ],
            server.categorized.modules(),
        )
        .expect("handled")
        .expect("tutorial pack ok");
        assert_eq!(tut["exampleCount"], 2);
        assert!(tut["heldOut"][0]["missingLabels"]
            .as_array()
            .expect("missing")
            .is_empty());
        assert!(pack_out.join("examples.json").is_file());
        assert!(pack_out.join("provenance.json").is_file());

        // Second run into non-empty destination must fail closed.
        let overwrite = build_diego_tutorial_pack(
            &frames_dir,
            &pack_out,
            &ann_path,
            server.categorized.modules(),
        );
        assert!(overwrite.is_err());
    }
}
