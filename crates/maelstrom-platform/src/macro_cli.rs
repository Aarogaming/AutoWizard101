//! `macro_cli`: Bounded CLI & MCP bridge for the pure-Rust `macro_pipeline`
//! (`tools/macro_pipeline.py` `compile` and `inspect` counterpart).
//!
//! # Safety & Fail-Closed Boundaries
//! - Offline read/compile only; never acquires an input lease or dispatches OS input.
//! - Rejects leading words before `--macro`, unknown/duplicate/valueless flags, extra
//!   positional arguments, non-finite or negative `--epsilon`, and `--out` aliasing any input.
//! - Bounds input JSON files to `16 MiB` and rejects non-finite timestamps before compilation.

use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "platform.cli.macro-compile",
        inputs: &["trace-json"],
        outputs: &["routine-graph"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

use crate::offline_game_pack::{parent_dir, read_bounded_bytes, resolve_path_for_collision};
use maelstrom_w101::macro_pipeline::{
    macro_to_graph, MacroCompiler, MacroGraph, MacroNodePayload, MacroRecorder, RawInputEvent,
    TelemetrySnapshot, MACRO_GRAPH_SCHEMA,
};
use serde_json::Value;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

/// Maximum JSON size accepted for macro input, telemetry, or compiled graph files (`16 MiB`).
pub const MAX_MACRO_FILE_BYTES: u64 = 16 * 1_048_576;

/// Default RDP waypoint tolerance (world units) matching `tools/macro_pipeline.py`.
pub const DEFAULT_MACRO_CLI_EPSILON: f64 = 35.0;

/// Parsed CLI subcommand for `maelstrom-runner --macro ...`.
#[derive(Debug, Clone, PartialEq)]
pub enum MacroCliCommand {
    /// Compile synchronized input + telemetry JSON files into a `maelstrom.macro-graph.v1` file.
    Compile {
        /// Path to `input-events.json`.
        inputs: PathBuf,
        /// Path to `telemetry.json`.
        telemetry: PathBuf,
        /// Output macro JSON path.
        out: PathBuf,
        /// RDP waypoint simplification epsilon.
        epsilon: f64,
    },
    /// Format a human-readable summary of a compiled `maelstrom.macro-graph.v1` file.
    Inspect {
        /// Path to compiled macro JSON.
        macro_path: PathBuf,
    },
}

/// Strictly parses `maelstrom-runner --macro <compile|inspect> ...`.
///
/// Refuses leading arguments, unknown subcommands, duplicate/valueless/unknown flags, invalid
/// or negative `--epsilon`, and extra positional arguments so no caller option is ever dropped.
pub fn parse_macro_cli_args(args: &[String]) -> Result<MacroCliCommand, String> {
    if args.first().map(String::as_str) != Some("--macro") {
        return Err(String::from("--macro must be the first argument"));
    }
    let Some(sub) = args.get(1).map(String::as_str) else {
        return Err(String::from(
            "--macro requires a subcommand: compile | inspect",
        ));
    };
    let rest = &args[2..];

    match sub {
        "compile" => {
            let mut inputs: Option<PathBuf> = None;
            let mut telemetry: Option<PathBuf> = None;
            let mut out: Option<PathBuf> = None;
            let mut epsilon: Option<f64> = None;

            let mut i = 0;
            while i < rest.len() {
                match rest[i].as_str() {
                    "--inputs" => {
                        if inputs.is_some() {
                            return Err(String::from("duplicate --inputs argument"));
                        }
                        inputs = Some(PathBuf::from(take_flag_val(rest, i, "--inputs")?));
                        i += 2;
                    }
                    "--telemetry" => {
                        if telemetry.is_some() {
                            return Err(String::from("duplicate --telemetry argument"));
                        }
                        telemetry = Some(PathBuf::from(take_flag_val(rest, i, "--telemetry")?));
                        i += 2;
                    }
                    "--out" => {
                        if out.is_some() {
                            return Err(String::from("duplicate --out argument"));
                        }
                        out = Some(PathBuf::from(take_flag_val(rest, i, "--out")?));
                        i += 2;
                    }
                    "--epsilon" => {
                        if epsilon.is_some() {
                            return Err(String::from("duplicate --epsilon argument"));
                        }
                        let raw = take_flag_val(rest, i, "--epsilon")?;
                        let parsed = raw
                            .parse::<f64>()
                            .map_err(|_| format!("invalid --epsilon value '{raw}'"))?;
                        if !parsed.is_finite() || parsed < 0.0 {
                            return Err(String::from(
                                "--epsilon must be a finite non-negative number",
                            ));
                        }
                        epsilon = Some(parsed);
                        i += 2;
                    }
                    other => {
                        return Err(format!("unexpected argument '{other}' for --macro compile"));
                    }
                }
            }

            let (Some(inputs), Some(telemetry), Some(out)) = (inputs, telemetry, out) else {
                return Err(String::from(
                    "--macro compile requires --inputs <PATH> --telemetry <PATH> --out <PATH>",
                ));
            };

            Ok(MacroCliCommand::Compile {
                inputs,
                telemetry,
                out,
                epsilon: epsilon.unwrap_or(DEFAULT_MACRO_CLI_EPSILON),
            })
        }
        "inspect" => {
            if rest.len() != 1 || rest[0].starts_with("--") {
                return Err(String::from("--macro inspect requires <MACRO_JSON>"));
            }
            Ok(MacroCliCommand::Inspect {
                macro_path: PathBuf::from(&rest[0]),
            })
        }
        other => Err(format!(
            "unknown --macro subcommand '{other}' (expected compile|inspect)"
        )),
    }
}

fn take_flag_val<'a>(args: &'a [String], idx: usize, flag: &str) -> Result<&'a str, String> {
    let Some(val) = args.get(idx + 1) else {
        return Err(format!("{flag} requires a value"));
    };
    if val.is_empty() || val.starts_with("--") {
        return Err(format!("{flag} requires a value, got '{val}'"));
    }
    Ok(val.as_str())
}

/// Compiles synchronized input & telemetry JSON payloads in memory into a [`MacroGraph`].
pub fn compile_macro_from_json_strings(
    inputs_json: &str,
    telemetry_json: &str,
    title: &str,
    epsilon: f64,
) -> Result<MacroGraph, String> {
    if !epsilon.is_finite() || epsilon < 0.0 {
        return Err(String::from("epsilon must be a finite non-negative number"));
    }
    let inputs = parse_inputs_json(inputs_json)?;
    let telemetry = parse_telemetry_json(telemetry_json)?;

    if inputs.iter().any(|e| !e.time_ms.is_finite())
        || telemetry.iter().any(|t| {
            !t.time_ms.is_finite() || !t.x.is_finite() || !t.y.is_finite() || !t.z.is_finite()
        })
    {
        return Err(String::from(
            "input/telemetry streams contain non-finite coordinates or timestamps",
        ));
    }

    let mut recorder = MacroRecorder::new();
    recorder.inputs = inputs;
    recorder.telemetry_history = telemetry;
    let paired = recorder.pair_streams();
    let compiler = MacroCompiler::new(epsilon);
    let nodes = compiler.compile(&paired);
    Ok(macro_to_graph(nodes, title))
}

/// Runs `compile` from disk paths, refusing output aliasing any input file, and writes atomically.
pub fn run_macro_compile(
    inputs_path: &Path,
    telemetry_path: &Path,
    out_path: &Path,
    epsilon: f64,
) -> Result<String, String> {
    let out_parent = parent_dir(out_path);
    fs::create_dir_all(out_parent)
        .map_err(|err| format!("Cannot create output directory: {err}"))?;
    let canonical_out = resolve_path_for_collision(out_path)?;
    for inp in [inputs_path, telemetry_path] {
        if let Ok(canon_inp) = fs::canonicalize(inp) {
            if canon_inp == canonical_out {
                return Err(String::from("Output path must differ from input files"));
            }
        }
    }

    let raw_inputs = read_bounded_bytes(inputs_path, MAX_MACRO_FILE_BYTES)?;
    let raw_telem = read_bounded_bytes(telemetry_path, MAX_MACRO_FILE_BYTES)?;
    let inputs_str = std::str::from_utf8(&raw_inputs)
        .map_err(|err| format!("Inputs file is not valid UTF-8: {err}"))?;
    let telem_str = std::str::from_utf8(&raw_telem)
        .map_err(|err| format!("Telemetry file is not valid UTF-8: {err}"))?;

    let title = out_path
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("compiled-macro");
    let graph = compile_macro_from_json_strings(inputs_str, telem_str, title, epsilon)?;
    let encoded = serde_json::to_string_pretty(&graph)
        .map_err(|err| format!("Failed to serialize macro graph: {err}"))?;
    write_atomic(out_path, encoded.as_bytes())?;

    Ok(format!(
        "Successfully compiled {} nodes to {}\n",
        graph.node_count,
        out_path.display()
    ))
}

/// Formats an inspection report of a compiled `maelstrom.macro-graph.v1` JSON file
/// matching `tools/macro_pipeline.py` `inspect`.
pub fn run_macro_inspect(macro_path: &Path) -> Result<String, String> {
    let raw = read_bounded_bytes(macro_path, MAX_MACRO_FILE_BYTES)?;
    let graph: MacroGraph =
        serde_json::from_slice(&raw).map_err(|err| format!("Invalid macro JSON: {err}"))?;
    if graph.schema != MACRO_GRAPH_SCHEMA {
        return Err(format!(
            "Unsupported macro schema '{}' (expected '{MACRO_GRAPH_SCHEMA}')",
            graph.schema
        ));
    }

    let mut out = String::new();
    out.push_str(&format!("Macro: {}\n", graph.title));
    out.push_str(&format!("Schema: {}\n", graph.schema));
    out.push_str(&format!("Total Nodes: {}\n", graph.nodes.len()));
    for (idx, node) in graph.nodes.iter().enumerate() {
        let num = idx + 1;
        match (&*node.kind, &node.payload) {
            ("navigate_path", MacroNodePayload::NavigatePath { waypoints, .. }) => {
                let start = waypoints
                    .first()
                    .map(|w| format!("{{x: {}, y: {}, z: {}}}", w.x, w.y, w.z))
                    .unwrap_or_else(|| "none".to_string());
                let end = waypoints
                    .last()
                    .map(|w| format!("{{x: {}, y: {}, z: {}}}", w.x, w.y, w.z))
                    .unwrap_or_else(|| "none".to_string());
                out.push_str(&format!(
                    "  {num}. [{}] {} waypoints (start={start} end={end})\n",
                    node.kind,
                    waypoints.len()
                ));
            }
            ("interact_key", MacroNodePayload::InteractKey { key, .. }) => {
                out.push_str(&format!("  {num}. [{}] Key='{key}'\n", node.kind));
            }
            (
                "click_ui",
                MacroNodePayload::ClickUi {
                    client_x,
                    client_y,
                    ui_window,
                },
            ) => {
                let cx = client_x
                    .map(|v| v.to_string())
                    .unwrap_or_else(|| "None".to_string());
                let cy = client_y
                    .map(|v| v.to_string())
                    .unwrap_or_else(|| "None".to_string());
                let win = ui_window.as_deref().unwrap_or("None");
                out.push_str(&format!(
                    "  {num}. [{}] ({cx}, {cy}) window='{win}'\n",
                    node.kind
                ));
            }
            ("combat_gate", MacroNodePayload::CombatGate { resume_on_peace }) => {
                out.push_str(&format!(
                    "  {num}. [{}] ResumeOnPeace={resume_on_peace}\n",
                    node.kind
                ));
            }
            _ => {
                out.push_str(&format!("  {num}. [{}]\n", node.kind));
            }
        }
    }
    Ok(out)
}

fn parse_inputs_json(raw: &str) -> Result<Vec<RawInputEvent>, String> {
    let val: Value = serde_json::from_str(raw).map_err(|e| format!("Invalid inputs JSON: {e}"))?;
    let list = if let Some(obj) = val.as_object() {
        obj.get("Events")
            .ok_or_else(|| String::from("Inputs object missing 'Events' array"))?
            .clone()
    } else {
        val
    };
    serde_json::from_value(list).map_err(|e| format!("Invalid input event array: {e}"))
}

fn parse_telemetry_json(raw: &str) -> Result<Vec<TelemetrySnapshot>, String> {
    let val: Value =
        serde_json::from_str(raw).map_err(|e| format!("Invalid telemetry JSON: {e}"))?;
    let list = if let Some(obj) = val.as_object() {
        obj.get("snapshots")
            .ok_or_else(|| String::from("Telemetry object missing 'snapshots' array"))?
            .clone()
    } else {
        val
    };
    serde_json::from_value(list).map_err(|e| format!("Invalid telemetry snapshot array: {e}"))
}

fn write_atomic(destination: &Path, bytes: &[u8]) -> Result<(), String> {
    let parent = parent_dir(destination);
    let pid = std::process::id();
    for attempt in 0u32..1024 {
        let tmp = parent.join(format!(".macro-{pid}-{attempt}.tmp"));
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp)
        {
            Ok(mut file) => {
                let res = file
                    .write_all(bytes)
                    .and_then(|()| file.sync_all())
                    .map_err(|e| format!("Cannot write macro graph: {e}"));
                drop(file);
                if let Err(err) = res {
                    let _ = fs::remove_file(&tmp);
                    return Err(err);
                }
                #[cfg(windows)]
                {
                    use std::os::windows::ffi::OsStrExt;
                    use windows::core::PCWSTR;
                    use windows::Win32::Storage::FileSystem::{
                        MoveFileExW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH,
                    };
                    let src_w: Vec<u16> = tmp.as_os_str().encode_wide().chain(Some(0)).collect();
                    let dst_w: Vec<u16> = destination
                        .as_os_str()
                        .encode_wide()
                        .chain(Some(0))
                        .collect();
                    // SAFETY: NUL-terminated UTF-16 buffers stay alive for MoveFileExW.
                    unsafe {
                        MoveFileExW(
                            PCWSTR(src_w.as_ptr()),
                            PCWSTR(dst_w.as_ptr()),
                            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
                        )
                    }
                    .map_err(|e| {
                        let _ = fs::remove_file(&tmp);
                        format!("Atomic write failed: {e}")
                    })?;
                }
                #[cfg(not(windows))]
                {
                    fs::rename(&tmp, destination).map_err(|e| {
                        let _ = fs::remove_file(&tmp);
                        format!("Atomic write failed: {e}")
                    })?;
                }
                return Ok(());
            }
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(err) => {
                return Err(format!(
                    "Cannot create staging file '{}': {err}",
                    tmp.display()
                ));
            }
        }
    }
    Err(String::from("Could not allocate unique temp file"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    fn temp_dir(label: &str) -> PathBuf {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "maelstrom_macro_cli_{label}_{}_{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn parser_enforces_position_flags_and_bounds() {
        let err =
            parse_macro_cli_args(&["lead".into(), "--macro".into(), "inspect".into()]).unwrap_err();
        assert!(err.contains("first argument"));

        let err = parse_macro_cli_args(&[
            "--macro".into(),
            "compile".into(),
            "--inputs".into(),
            "a.json".into(),
            "--telemetry".into(),
            "b.json".into(),
            "--out".into(),
            "c.json".into(),
            "--epsilon".into(),
            "-1".into(),
        ])
        .unwrap_err();
        assert!(err.contains("non-negative"));

        let err = parse_macro_cli_args(&[
            "--macro".into(),
            "compile".into(),
            "--inputs".into(),
            "a.json".into(),
            "--telemetry".into(),
            "b.json".into(),
            "--out".into(),
            "c.json".into(),
            "--bogus".into(),
        ])
        .unwrap_err();
        assert!(err.contains("unexpected argument"));
    }

    #[test]
    fn a_bare_output_name_resolves_in_the_working_folder() {
        // Resolves only; nothing is written.
        let resolved = resolve_path_for_collision(Path::new("no-such-macro.json")).unwrap();
        assert_eq!(
            resolved,
            fs::canonicalize(".").unwrap().join("no-such-macro.json")
        );
    }

    #[test]
    fn compile_and_inspect_roundtrip_and_refuse_input_alias() {
        let tmp = temp_dir("roundtrip");
        let inputs_path = tmp.join("input-events.json");
        let telem_path = tmp.join("telemetry.json");
        let out_path = tmp.join("demo-macro.json");

        fs::write(
            &inputs_path,
            r#"{"Events":[
                {"TimeMs":10,"Type":"key_down","Control":"W"},
                {"TimeMs":100,"Type":"key_down","Control":"W"},
                {"TimeMs":200,"Type":"key_down","Control":"X"},
                {"TimeMs":300,"Type":"click","Control":"Left","X":120,"Y":240}
            ]}"#,
        )
        .unwrap();
        fs::write(
            &telem_path,
            r#"{"snapshots":[
                {"TimeMs":10,"X":0,"Y":0,"Z":0,"Yaw":0},
                {"TimeMs":100,"X":60,"Y":0,"Z":0,"Yaw":0},
                {"TimeMs":200,"X":60,"Y":0,"Z":0,"Yaw":0,"DialogOpen":true},
                {"TimeMs":300,"X":60,"Y":0,"Z":0,"Yaw":0,"ActiveWindow":"Dialog"}
            ]}"#,
        )
        .unwrap();

        // Output aliasing an input fails closed.
        let alias_err =
            run_macro_compile(&inputs_path, &telem_path, &inputs_path, 35.0).unwrap_err();
        assert!(alias_err.contains("must differ from input files"));

        let msg = run_macro_compile(&inputs_path, &telem_path, &out_path, 35.0).unwrap();
        assert!(msg.contains("Successfully compiled 3 nodes"));

        let summary = run_macro_inspect(&out_path).unwrap();
        assert!(summary.contains("Macro: demo-macro"));
        assert!(summary.contains("Total Nodes: 3"));
        assert!(summary.contains("[navigate_path] 2 waypoints"));
        assert!(summary.contains("[interact_key] Key='X'"));
        assert!(summary.contains("[click_ui] (120, 240) window='Dialog'"));

        let _ = fs::remove_dir_all(&tmp);
    }
}
