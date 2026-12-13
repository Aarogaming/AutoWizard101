//! `offline_game_pack`: Pure-Rust data-only game-pack validator, immutable draft store,
//! read-only session replay evaluator, version comparator, and G1–G3 contract-gate checker.
//!
//! Direct Rust counterpart to the packaged offline Python authoring/replay engine shipped in
//! `scripts/build_desktop.ps1`:
//! - `tools/game_data.py` (bounded, duplicate-key-free, finite-number JSON decoding)
//! - `tools/game_session.py` (versioned manifest + ordered JSONL stream + SHA-256)
//! - `tools/game_packs.py` (schema v1/v2 pack & context validation, immutable version save,
//!   proposal matching)
//! - `tools/create_game_pack.py` (`--game-pack create`)
//! - `tools/replay_session.py` (`--game-pack replay`)
//! - `tools/evaluate_game_pack.py` (`--game-pack evaluate`)
//! - `tools/compare_pack_versions.py::compare` (`--game-pack compare`)
//! - `tools/check_core_pack_contract_gates.py` (`--game-pack check-gates`)
//!
//! # Safety & Fail-Closed Boundaries
//! - Packs are data only; no code execution, subprocess launch, desktop capture, or input dispatch.
//! - Every file read is size-bounded (`1 MiB` pack/manifest/line, `16 MiB` events stream, `128 MiB`
//!   attached fixture bundle) and checked against directory-escape and symlink traversal.
//! - `evaluate` refuses to overwrite any of its input files (`pack.json`, `session.json`,
//!   `events.jsonl`, or `--expected`) and writes reports atomically via sibling temp file.
//! - CLI argument parsing rejects leading words, unknown/duplicate/valueless flags, and trailing
//!   extra arguments with exit code `2` so no caller option is ever silently ignored.

use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "platform.pack.validate-offline",
        inputs: &["pack-json", "session-snapshot"],
        outputs: &["gate-report"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

use maelstrom_core::virtual_patch::sha256_hex;
use serde::de::{DeserializeSeed, MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Number, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};

/// Supported session manifest schema version (`tools/game_session.py::SCHEMA_VERSION`).
pub const SESSION_SCHEMA_VERSION: i64 = 1;

/// Default bounded read limit for packs, manifests, and single JSONL lines (`1 MiB`).
pub const DEFAULT_DATA_LIMIT_BYTES: u64 = 1_048_576;

/// Bounded read limit for a session's `events.jsonl` file (`16 MiB`).
pub const MAX_EVENTS_FILE_BYTES: u64 = 16 * 1_048_576;

/// Bounded read limit for attached fixture evidence when saving a pack version (`128 MiB`).
pub const MAX_FIXTURE_BYTES: u64 = 128 * 1_048_576;

/// Maximum number of events admitted in a single offline session (`tools/game_session.py`).
pub const MAX_SESSION_EVENTS: usize = 20_000;

/// Maximum number of proposals admitted during a single evaluation replay (`tools/evaluate_game_pack.py`).
pub const MAX_EVAL_PROPOSALS: usize = 50_000;

/// Maximum number of example proposals retained in an evaluation or comparison report.
pub const MAX_REPORT_EXAMPLES: usize = 50;

/// Windows reserved device basenames rejected in pack/game/version IDs (`tools/game_packs.py`).
const RESERVED_IDS: &[&str] = &[
    "con", "prn", "aux", "nul", "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8",
    "com9", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9",
];

/// Validated recorded event yielded by [`read_session_snapshot`].
#[derive(Debug, Clone, PartialEq)]
pub struct SessionEvent {
    /// Unique non-empty event identifier within the session.
    pub event_id: String,
    /// Event kind (`observation`, `action_proposal`, `action_receipt`, `outcome`, or `marker`).
    pub kind: String,
    /// Strictly increasing integer sequence number.
    pub sequence: i64,
    /// Non-decreasing finite timestamp in milliseconds.
    pub time_ms: f64,
    /// JSON object payload for this event.
    pub payload: Map<String, Value>,
}

/// Validated session manifest, ordered event list, and SHA-256 content digests.
#[derive(Debug, Clone, PartialEq)]
pub struct SessionSnapshot {
    /// Validated `session.json` manifest object.
    pub manifest: Map<String, Value>,
    /// Validated `manifest.session_id`.
    pub session_id: String,
    /// Validated local `manifest.events_file`.
    pub events_file: String,
    /// Validated ordered event list.
    pub events: Vec<SessionEvent>,
    /// Lowercase SHA-256 hex digest of raw `session.json` bytes.
    pub sha256_manifest: String,
    /// Lowercase SHA-256 hex digest of raw `events.jsonl` bytes.
    pub sha256_events: String,
}

/// Single stage outcome in [`CorePackContractGateReport`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContractGateStage {
    /// Canonical stage identifier (`G1_static_dump_audit`..`G4_live_qualification`).
    pub name: String,
    /// `Some(true)` = PASS, `Some(false)` = FAIL, `None` = SKIP.
    pub passed: Option<bool>,
    /// Concise human-readable stage detail.
    pub note: String,
}

/// Offline 4-stage CORE-PACK-CONTRACTS-02 gate report (`tools/check_core_pack_contract_gates.py`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CorePackContractGateReport {
    /// Ordered stage outcomes.
    pub stages: Vec<ContractGateStage>,
}

impl CorePackContractGateReport {
    /// Returns `true` if no stage failed (`PASS` or `SKIP` only), matching the Python exit rule.
    pub fn passed(&self) -> bool {
        !self.stages.iter().any(|stage| stage.passed == Some(false))
    }

    /// Formats the tabular stdout lines matching `tools/check_core_pack_contract_gates.py::print_result`.
    pub fn format_table(&self) -> String {
        let mut out = String::new();
        for stage in &self.stages {
            let mark = match stage.passed {
                Some(true) => "PASS",
                Some(false) => "FAIL",
                None => "SKIP",
            };
            out.push_str(&format!("{:<28} {}  {}\n", stage.name, mark, stage.note));
        }
        out
    }
}

/// Parsed CLI command for `maelstrom-runner --game-pack ...`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GamePackCliCommand {
    /// Create a new immutable draft pack version (`tools/create_game_pack.py`).
    Create {
        /// Lowercase pack ID.
        pack_id: String,
        /// Human-readable pack title.
        title: String,
        /// Lowercase game ID.
        game_id: String,
        /// Target pack library root directory.
        library: PathBuf,
    },
    /// Summarize a validated session and optionally print simulated proposals (`tools/replay_session.py`).
    Replay {
        /// Path to `session.json`.
        manifest: PathBuf,
        /// Optional pack directory or `pack.json`.
        pack: Option<PathBuf>,
        /// Whether to print matched simulated proposals.
        proposals: bool,
    },
    /// Evaluate a pack against a recorded session and write deterministic evidence (`tools/evaluate_game_pack.py`).
    Evaluate {
        /// Pack directory or `pack.json`.
        pack: PathBuf,
        /// Path to `session.json`.
        session: PathBuf,
        /// Output report JSON path (must differ from all inputs).
        report: PathBuf,
        /// Optional expected proposals JSON array path.
        expected: Option<PathBuf>,
    },
    /// Compare two versions of the same pack against one recorded session (`tools/compare_pack_versions.py::compare`).
    Compare {
        /// First pack directory or `pack.json`.
        first: PathBuf,
        /// Second pack directory or `pack.json`.
        second: PathBuf,
        /// Path to `session.json`.
        session: PathBuf,
    },
    /// Compare two bounded dodge test reports (`tools/compare_pack_versions.py::compare_runs`).
    CompareRuns {
        /// First run report JSON.
        first: PathBuf,
        /// Second run report JSON.
        second: PathBuf,
    },
    /// Run offline G1–G3 contract gates for a pack directory (`tools/check_core_pack_contract_gates.py`).
    CheckGates {
        /// Pack directory containing `pack.json` and optional `session.json` / `sessions/*.json`.
        pack_dir: PathBuf,
        /// Optional expected proposals JSON array path.
        expect: Option<PathBuf>,
    },
}

/// Strictly parses `maelstrom-runner --game-pack <create|replay|evaluate|compare|check-gates> ...`.
///
/// Refuses leading arguments, unknown subcommands, unknown/duplicate/valueless flags, and extra
/// positional arguments so no option is ever silently dropped.
pub fn parse_game_pack_args(args: &[String]) -> Result<GamePackCliCommand, String> {
    if args.first().map(String::as_str) != Some("--game-pack") {
        return Err(String::from("--game-pack must be the first argument"));
    }
    let Some(sub) = args.get(1).map(String::as_str) else {
        return Err(String::from(
            "--game-pack requires a subcommand: create | replay | evaluate | compare | check-gates",
        ));
    };
    let rest = &args[2..];

    match sub {
        "create" => {
            let mut positional = Vec::new();
            let mut library: Option<PathBuf> = None;
            let mut i = 0;
            while i < rest.len() {
                match rest[i].as_str() {
                    "--library" => {
                        if library.is_some() {
                            return Err(String::from("duplicate --library argument"));
                        }
                        let val = take_flag_value(rest, i, "--library")?;
                        library = Some(PathBuf::from(val));
                        i += 2;
                    }
                    other if other.starts_with("--") => {
                        return Err(format!("unexpected option '{other}' for --game-pack create"));
                    }
                    pos => {
                        positional.push(pos.to_string());
                        i += 1;
                    }
                }
            }
            if positional.len() != 3 {
                return Err(String::from(
                    "--game-pack create requires <pack_id> <title> <game_id> [--library <DIR>]",
                ));
            }
            Ok(GamePackCliCommand::Create {
                pack_id: positional[0].clone(),
                title: positional[1].clone(),
                game_id: positional[2].clone(),
                library: library.unwrap_or_else(|| PathBuf::from(".local/game-packs")),
            })
        }
        "replay" => {
            let mut positional = Vec::new();
            let mut pack: Option<PathBuf> = None;
            let mut proposals = false;
            let mut i = 0;
            while i < rest.len() {
                match rest[i].as_str() {
                    "--pack" => {
                        if pack.is_some() {
                            return Err(String::from("duplicate --pack argument"));
                        }
                        let val = take_flag_value(rest, i, "--pack")?;
                        pack = Some(PathBuf::from(val));
                        i += 2;
                    }
                    "--proposals" => {
                        if proposals {
                            return Err(String::from("duplicate --proposals flag"));
                        }
                        proposals = true;
                        i += 1;
                    }
                    other if other.starts_with("--") => {
                        return Err(format!("unexpected option '{other}' for --game-pack replay"));
                    }
                    pos => {
                        positional.push(pos.to_string());
                        i += 1;
                    }
                }
            }
            if positional.len() != 1 {
                return Err(String::from(
                    "--game-pack replay requires <session.json> [--pack <PATH>] [--proposals]",
                ));
            }
            Ok(GamePackCliCommand::Replay {
                manifest: PathBuf::from(&positional[0]),
                pack,
                proposals,
            })
        }
        "evaluate" => {
            let mut positional = Vec::new();
            let mut report: Option<PathBuf> = None;
            let mut expected: Option<PathBuf> = None;
            let mut i = 0;
            while i < rest.len() {
                match rest[i].as_str() {
                    "--report" => {
                        if report.is_some() {
                            return Err(String::from("duplicate --report argument"));
                        }
                        let val = take_flag_value(rest, i, "--report")?;
                        report = Some(PathBuf::from(val));
                        i += 2;
                    }
                    "--expected" => {
                        if expected.is_some() {
                            return Err(String::from("duplicate --expected argument"));
                        }
                        let val = take_flag_value(rest, i, "--expected")?;
                        expected = Some(PathBuf::from(val));
                        i += 2;
                    }
                    other if other.starts_with("--") => {
                        return Err(format!(
                            "unexpected option '{other}' for --game-pack evaluate"
                        ));
                    }
                    pos => {
                        positional.push(pos.to_string());
                        i += 1;
                    }
                }
            }
            if positional.len() != 2 {
                return Err(String::from(
                    "--game-pack evaluate requires <pack> <session.json> --report <OUT> [--expected <PATH>]",
                ));
            }
            let Some(report) = report else {
                return Err(String::from("--game-pack evaluate requires --report <OUT>"));
            };
            Ok(GamePackCliCommand::Evaluate {
                pack: PathBuf::from(&positional[0]),
                session: PathBuf::from(&positional[1]),
                report,
                expected,
            })
        }
        "compare" => {
            let mut positional = Vec::new();
            for item in rest {
                if item.starts_with("--") {
                    return Err(format!("unexpected option '{item}' for --game-pack compare"));
                }
                positional.push(item.clone());
            }
            if positional.len() != 3 {
                return Err(String::from(
                    "--game-pack compare requires <first_pack> <second_pack> <session.json>",
                ));
            }
            Ok(GamePackCliCommand::Compare {
                first: PathBuf::from(&positional[0]),
                second: PathBuf::from(&positional[1]),
                session: PathBuf::from(&positional[2]),
            })
        }
        "compare-runs" => {
            let mut positional = Vec::new();
            for item in rest {
                if item.starts_with("--") {
                    return Err(format!(
                        "unexpected option '{item}' for --game-pack compare-runs"
                    ));
                }
                positional.push(item.clone());
            }
            if positional.len() != 2 {
                return Err(String::from(
                    "--game-pack compare-runs requires <first_run.json> <second_run.json>",
                ));
            }
            Ok(GamePackCliCommand::CompareRuns {
                first: PathBuf::from(&positional[0]),
                second: PathBuf::from(&positional[1]),
            })
        }
        "check-gates" => {
            let mut positional = Vec::new();
            let mut expect: Option<PathBuf> = None;
            let mut i = 0;
            while i < rest.len() {
                match rest[i].as_str() {
                    "--expect" => {
                        if expect.is_some() {
                            return Err(String::from("duplicate --expect argument"));
                        }
                        let val = take_flag_value(rest, i, "--expect")?;
                        expect = Some(PathBuf::from(val));
                        i += 2;
                    }
                    other if other.starts_with("--") => {
                        return Err(format!(
                            "unexpected option '{other}' for --game-pack check-gates"
                        ));
                    }
                    pos => {
                        positional.push(pos.to_string());
                        i += 1;
                    }
                }
            }
            if positional.len() != 1 {
                return Err(String::from(
                    "--game-pack check-gates requires <pack_dir> [--expect <expected.json>]",
                ));
            }
            Ok(GamePackCliCommand::CheckGates {
                pack_dir: PathBuf::from(&positional[0]),
                expect,
            })
        }
        other => Err(format!(
            "unknown --game-pack subcommand '{other}' (expected create|replay|evaluate|compare|check-gates)"
        )),
    }
}

fn take_flag_value<'a>(args: &'a [String], idx: usize, flag: &str) -> Result<&'a str, String> {
    let Some(val) = args.get(idx + 1) else {
        return Err(format!("{flag} requires a value"));
    };
    if val.is_empty() || val.starts_with("--") {
        return Err(format!("{flag} requires a value, got '{val}'"));
    }
    Ok(val.as_str())
}

/// Reads at most `limit` bytes from `path`, failing closed if the file exceeds `limit`.
pub fn read_bounded_bytes(path: &Path, limit: u64) -> Result<Vec<u8>, String> {
    let file =
        File::open(path).map_err(|err| format!("Cannot open '{}': {err}", path.display()))?;
    let mut raw = Vec::new();
    file.take(limit.saturating_add(1))
        .read_to_end(&mut raw)
        .map_err(|err| format!("Cannot read '{}': {err}", path.display()))?;
    if (raw.len() as u64) > limit {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.display().to_string());
        return Err(format!("{name} exceeds the {limit}-byte limit"));
    }
    Ok(raw)
}

/// Decodes UTF-8 JSON bytes while rejecting duplicate object keys at any depth and non-finite numbers
/// (`tools/game_data.py::decode` parity).
pub fn decode_strict_json(raw: &[u8]) -> Result<Value, String> {
    let text = std::str::from_utf8(raw).map_err(|err| format!("Invalid UTF-8 JSON: {err}"))?;
    let mut de = serde_json::Deserializer::from_str(text);
    let value = StrictUniqueValueSeed
        .deserialize(&mut de)
        .map_err(|err| err.to_string())?;
    de.end().map_err(|err| err.to_string())?;
    Ok(value)
}

struct StrictUniqueValueSeed;

impl<'de> DeserializeSeed<'de> for StrictUniqueValueSeed {
    type Value = Value;

    fn deserialize<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        deserializer.deserialize_any(StrictUniqueValueVisitor)
    }
}

struct StrictUniqueValueVisitor;

impl<'de> Visitor<'de> for StrictUniqueValueVisitor {
    type Value = Value;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("valid finite JSON without duplicate object keys")
    }

    fn visit_bool<E>(self, v: bool) -> Result<Self::Value, E> {
        Ok(Value::Bool(v))
    }

    fn visit_i64<E>(self, v: i64) -> Result<Self::Value, E> {
        Ok(Value::Number(Number::from(v)))
    }

    fn visit_u64<E>(self, v: u64) -> Result<Self::Value, E> {
        Ok(Value::Number(Number::from(v)))
    }

    fn visit_f64<E>(self, v: f64) -> Result<Self::Value, E>
    where
        E: serde::de::Error,
    {
        if !v.is_finite() {
            return Err(E::custom("JSON number is out of range"));
        }
        Number::from_f64(v)
            .map(Value::Number)
            .ok_or_else(|| E::custom("JSON number is out of range"))
    }

    fn visit_str<E>(self, v: &str) -> Result<Self::Value, E> {
        Ok(Value::String(v.to_string()))
    }

    fn visit_string<E>(self, v: String) -> Result<Self::Value, E> {
        Ok(Value::String(v))
    }

    fn visit_none<E>(self) -> Result<Self::Value, E> {
        Ok(Value::Null)
    }

    fn visit_unit<E>(self) -> Result<Self::Value, E> {
        Ok(Value::Null)
    }

    fn visit_seq<A>(self, mut seq: A) -> Result<Self::Value, A::Error>
    where
        A: SeqAccess<'de>,
    {
        let mut items = Vec::new();
        while let Some(elem) = seq.next_element_seed(StrictUniqueValueSeed)? {
            items.push(elem);
        }
        Ok(Value::Array(items))
    }

    fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error>
    where
        A: MapAccess<'de>,
    {
        let mut out = Map::new();
        while let Some(key) = map.next_key::<String>()? {
            if out.contains_key(&key) {
                return Err(serde::de::Error::custom(format!(
                    "Duplicate JSON field: {key}"
                )));
            }
            let val = map.next_value_seed(StrictUniqueValueSeed)?;
            out.insert(key, val);
        }
        Ok(Value::Object(out))
    }
}

/// Validates and loads a recorded offline session manifest and ordered JSONL event stream
/// (`tools/game_session.py::read_session_snapshot` parity).
pub fn read_session_snapshot(session_path: &Path) -> Result<SessionSnapshot, String> {
    let manifest_raw = read_bounded_bytes(session_path, DEFAULT_DATA_LIMIT_BYTES)
        .map_err(|exc| format!("Cannot read session manifest: {exc}"))?;
    let manifest_val = decode_strict_json(&manifest_raw)
        .map_err(|exc| format!("Cannot read session manifest: {exc}"))?;
    let manifest = manifest_val
        .as_object()
        .ok_or_else(|| String::from("manifest must be an object"))?
        .clone();

    if strict_int(manifest.get("schema_version")) != Some(SESSION_SCHEMA_VERSION) {
        return Err(String::from("Unsupported session schema_version"));
    }
    let session_id = manifest
        .get("session_id")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| String::from("manifest.session_id is required"))?
        .to_string();
    if manifest
        .get("clock_origin")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .is_none()
    {
        return Err(String::from("manifest.clock_origin is required"));
    }
    let events_file = manifest
        .get("events_file")
        .and_then(Value::as_str)
        .filter(|name| is_local_filename(name))
        .ok_or_else(|| String::from("manifest.events_file must be a local filename"))?
        .to_string();

    let session_dir = parent_dir(session_path);
    let canonical_dir = fs::canonicalize(session_dir)
        .map_err(|err| format!("Cannot resolve session directory: {err}"))?;
    let events_path = session_dir.join(&events_file);
    let canonical_events = fs::canonicalize(&events_path)
        .map_err(|err| format!("Cannot open '{}': {err}", events_path.display()))?;
    if !canonical_events.starts_with(&canonical_dir) {
        return Err(String::from("Events file escapes session directory"));
    }

    let events_raw = read_bounded_bytes(&events_path, MAX_EVENTS_FILE_BYTES)?;
    let mut events = Vec::new();
    let mut last_sequence: i64 = -1;
    let mut last_time: f64 = 0.0;
    let mut seen_ids = BTreeSet::new();

    for (idx, raw_line) in events_raw.split_inclusive(|&b| b == b'\n').enumerate() {
        let line_number = idx + 1;
        if (raw_line.len() as u64) > DEFAULT_DATA_LIMIT_BYTES {
            return Err(format!("Event line {line_number} exceeds size limit"));
        }
        if raw_line.iter().all(|b| b.is_ascii_whitespace()) {
            continue;
        }
        let decoded = decode_strict_json(raw_line)
            .map_err(|exc| format!("Malformed event line {line_number}: {exc}"))?;
        let entry = decoded
            .as_object()
            .ok_or_else(|| format!("event line {line_number} must be an object"))?;

        let event_id = entry
            .get("event_id")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .ok_or_else(|| format!("Event line {line_number}: event_id required"))?
            .to_string();
        if seen_ids.contains(&event_id) || seen_ids.len() >= MAX_SESSION_EVENTS {
            return Err(format!(
                "Duplicate event ID or session exceeds {MAX_SESSION_EVENTS} events"
            ));
        }
        seen_ids.insert(event_id.clone());

        let kind = entry
            .get("kind")
            .and_then(Value::as_str)
            .filter(|k| {
                matches!(
                    *k,
                    "observation" | "action_proposal" | "action_receipt" | "outcome" | "marker"
                )
            })
            .ok_or_else(|| format!("Event line {line_number}: invalid kind"))?
            .to_string();

        let sequence = strict_int(entry.get("sequence"))
            .filter(|&seq| seq > last_sequence)
            .ok_or_else(|| format!("Event line {line_number}: sequence must increase"))?;

        let time_ms = finite_number(entry.get("time_ms"))
            .filter(|&t| t >= last_time)
            .ok_or_else(|| {
                format!("Event line {line_number}: time_ms must be finite and nondecreasing")
            })?;

        let payload = match entry.get("payload") {
            None => Map::new(),
            Some(val) => val
                .as_object()
                .ok_or_else(|| format!("event line {line_number} payload must be an object"))?
                .clone(),
        };

        last_sequence = sequence;
        last_time = time_ms;
        events.push(SessionEvent {
            event_id,
            kind,
            sequence,
            time_ms,
            payload,
        });
    }

    Ok(SessionSnapshot {
        manifest,
        session_id,
        events_file,
        events,
        sha256_manifest: sha256_hex(&manifest_raw),
        sha256_events: sha256_hex(&events_raw),
    })
}

/// Validates a game-context block (`tools/game_packs.py::validate_context` parity).
pub fn validate_context(context: &Value) -> Result<(), String> {
    let Some(obj) = context.as_object() else {
        return Err(String::from("Unsupported game context"));
    };
    let keys: BTreeSet<&str> = obj.keys().map(String::as_str).collect();
    let base_keys: BTreeSet<&str> = [
        "version",
        "goal",
        "states",
        "action_states",
        "identity",
        "constraints",
        "state_masks",
    ]
    .into_iter()
    .collect();
    let mut extended_keys = base_keys.clone();
    extended_keys.insert("avoidance_policy");

    if (keys != base_keys && keys != extended_keys) || strict_int(obj.get("version")) != Some(1) {
        return Err(String::from("Unsupported game context"));
    }

    if let Some(policy) = obj.get("avoidance_policy") {
        if !policy.as_str().is_some_and(is_valid_id) {
            return Err(String::from("Invalid avoidance policy ID"));
        }
    }

    let Some(goal) = obj.get("goal").and_then(Value::as_str) else {
        return Err(String::from("Context goal must be 1 to 200 characters"));
    };
    let trimmed_goal_chars = goal.trim().chars().count();
    if !(1..=200).contains(&trimmed_goal_chars) {
        return Err(String::from("Context goal must be 1 to 200 characters"));
    }

    let states = validate_unique_id_list(obj.get("states"), "Context states must be unique IDs")?;
    let active = validate_unique_id_list(
        obj.get("action_states"),
        "Context states must be unique IDs",
    )?;
    if !active.is_subset(&states) {
        return Err(String::from("Action states must appear in context states"));
    }

    let Some(identity) = obj.get("identity").and_then(Value::as_object) else {
        return Err(String::from("Invalid identification rubric"));
    };
    let id_keys: BTreeSet<&str> = identity.keys().map(String::as_str).collect();
    let expected_id_keys: BTreeSet<&str> = ["minimum_score", "signals"].into_iter().collect();
    let Some(signals) = identity.get("signals").and_then(Value::as_object) else {
        return Err(String::from("Invalid identification rubric"));
    };
    let sig_keys: BTreeSet<&str> = signals.keys().map(String::as_str).collect();
    let expected_sig_keys: BTreeSet<&str> = ["owned_session", "viewport", "visual_state"]
        .into_iter()
        .collect();
    if id_keys != expected_id_keys || sig_keys != expected_sig_keys {
        return Err(String::from("Invalid identification rubric"));
    }

    let mut weight_sum: i64 = 0;
    for val in signals.values() {
        let Some(w) = strict_int(Some(val)) else {
            return Err(String::from("Invalid identification weights"));
        };
        if !(1..=10).contains(&w) {
            return Err(String::from("Invalid identification weights"));
        }
        weight_sum += w;
    }
    let Some(min_score) = strict_int(identity.get("minimum_score")) else {
        return Err(String::from("Invalid identification weights"));
    };
    if !(1..=weight_sum).contains(&min_score) {
        return Err(String::from("Invalid identification weights"));
    }

    let Some(constraints) = obj.get("constraints").and_then(Value::as_object) else {
        return Err(String::from("Invalid context constraints"));
    };
    if !(1..=32).contains(&constraints.len()) {
        return Err(String::from("Invalid context constraints"));
    }
    for (k, v) in constraints {
        if !is_valid_id(k) {
            return Err(String::from("Invalid context constraints"));
        }
        let Some(num) = finite_number(Some(v)) else {
            return Err(String::from("Invalid context constraints"));
        };
        if !(0.0..=1_000_000.0).contains(&num) {
            return Err(String::from("Invalid context constraints"));
        }
    }

    if obj.get("avoidance_policy").and_then(Value::as_str) == Some("directional-configurable-v30") {
        let risk = strict_int(constraints.get("risk_weight_percent"));
        let edge = strict_int(constraints.get("edge_weight_percent"));
        if !risk.is_some_and(|v| (25..=400).contains(&v))
            || !edge.is_some_and(|v| (0..=300).contains(&v))
        {
            return Err(String::from("Invalid directional planning weights"));
        }
    }

    let Some(masks) = obj.get("state_masks").and_then(Value::as_object) else {
        return Err(String::from("Invalid state masks"));
    };
    let mask_keys: BTreeSet<&str> = masks.keys().map(String::as_str).collect();
    let expected_mask_keys: BTreeSet<&str> =
        ["x", "y", "width", "height", "data"].into_iter().collect();
    if mask_keys != expected_mask_keys {
        return Err(String::from("Invalid state masks"));
    }
    let (Some(x), Some(y), Some(w), Some(h)) = (
        strict_int(masks.get("x")),
        strict_int(masks.get("y")),
        strict_int(masks.get("width")),
        strict_int(masks.get("height")),
    ) else {
        return Err(String::from("Invalid state masks"));
    };
    let Some(mask_data) = masks.get("data").and_then(Value::as_object) else {
        return Err(String::from("State masks exceed their bounds"));
    };
    // Saturating: pack numbers are untrusted, and a wrapped sum would pass the frame bound.
    if x < 0
        || y < 0
        || w < 1
        || h < 1
        || x.saturating_add(w) > 160
        || y.saturating_add(h) > 250
        || mask_data.len() > 16
        || !mask_data.keys().all(|k| states.contains(k.as_str()))
    {
        return Err(String::from("State masks exceed their bounds"));
    }

    let expected_bytes = ((w * h + 7) / 8) as usize;
    for val in mask_data.values() {
        let Some(b64) = val.as_str() else {
            return Err(String::from("Invalid state mask data"));
        };
        if strict_base64_decoded_len(b64) != Some(expected_bytes) {
            return Err(String::from("Invalid state mask data"));
        }
    }

    Ok(())
}

/// Validates a schema v1 or v2 data-only draft game pack (`tools/game_packs.py::validate_pack` parity).
pub fn validate_pack(pack: &Value) -> Result<(), String> {
    let Some(obj) = pack.as_object() else {
        return Err(String::from("Pack must be a JSON object"));
    };
    if obj.contains_key("recognition") {
        return Err(String::from(
            "Recognition assets are not supported by this pack version; saving would not preserve their templates",
        ));
    }
    if let Some(ctx) = obj.get("context") {
        validate_context(ctx)?;
    }

    let Some(schema_version) = strict_int(obj.get("schema_version")) else {
        return Err(String::from("Unsupported pack schema_version"));
    };
    if schema_version != 1 && schema_version != 2 {
        return Err(String::from("Unsupported pack schema_version"));
    }

    for field in ["pack_id", "game_id", "version"] {
        let valid = obj
            .get(field)
            .and_then(Value::as_str)
            .is_some_and(is_valid_pack_segment_id);
        if !valid {
            return Err(format!(
                "{field} must be a lowercase ID (letters, digits, ._-)"
            ));
        }
    }

    if obj
        .get("title")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .is_none()
    {
        return Err(String::from("title is required"));
    }

    let status = obj.get("status").and_then(Value::as_str);
    if obj.contains_key("status") && status != Some("draft") {
        return Err(String::from(
            "Only draft packs are supported; replay reports do not grant qualification",
        ));
    }

    for field in ["capabilities", "skills", "fixtures", "dependencies"] {
        if !obj.get(field).is_some_and(Value::is_array) {
            return Err(format!("{field} must be an array"));
        }
    }

    let mut action_registry: BTreeSet<&str> = BTreeSet::new();
    if schema_version == 1 && obj.contains_key("actions") {
        return Err(String::from(
            "Action registry requires pack schema_version 2",
        ));
    }
    if schema_version == 2 {
        let Some(actions) = obj.get("actions").and_then(Value::as_array) else {
            return Err(String::from(
                "Actions must be an array of at most 128 entries",
            ));
        };
        if actions.len() > 128 {
            return Err(String::from(
                "Actions must be an array of at most 128 entries",
            ));
        }
        let expected_action_keys: BTreeSet<&str> =
            ["id", "title", "key", "duration_ms"].into_iter().collect();
        for action in actions {
            let Some(a_obj) = action.as_object() else {
                return Err(String::from(
                    "Each action requires id, title, key and duration_ms",
                ));
            };
            let a_keys: BTreeSet<&str> = a_obj.keys().map(String::as_str).collect();
            if a_keys != expected_action_keys {
                return Err(String::from(
                    "Each action requires id, title, key and duration_ms",
                ));
            }
            let Some(action_id) = a_obj.get("id").and_then(Value::as_str) else {
                return Err(String::from("Action IDs must be valid and unique"));
            };
            if !is_valid_id(action_id) || !action_registry.insert(action_id) {
                return Err(String::from("Action IDs must be valid and unique"));
            }
            let Some(title) = a_obj.get("title").and_then(Value::as_str) else {
                return Err(String::from("Action title must be 1 to 120 characters"));
            };
            if title.trim().is_empty() || title.chars().count() > 120 {
                return Err(String::from("Action title must be 1 to 120 characters"));
            }
            let Some(key) = a_obj.get("key").and_then(Value::as_str) else {
                return Err(String::from("Action key must be an uppercase key name"));
            };
            if !is_uppercase_key_name(key) {
                return Err(String::from("Action key must be an uppercase key name"));
            }
            let Some(duration_ms) = strict_int(a_obj.get("duration_ms")) else {
                return Err(String::from(
                    "Action duration must be 1 to 1000 milliseconds",
                ));
            };
            if !(1..=1000).contains(&duration_ms) {
                return Err(String::from(
                    "Action duration must be 1 to 1000 milliseconds",
                ));
            }
        }
    }

    let Some(skills) = obj.get("skills").and_then(Value::as_array) else {
        return Err(String::from("skills must be an array"));
    };
    if skills.len() > 128 {
        return Err(String::from("A draft supports at most 128 rules"));
    }

    let expected_skill_keys: BTreeSet<&str> = ["id", "when", "propose"].into_iter().collect();
    let expected_when_keys: BTreeSet<&str> = ["state"].into_iter().collect();
    let expected_propose_keys: BTreeSet<&str> = ["type", "parameters"].into_iter().collect();

    let mut skill_ids = BTreeSet::new();
    for skill in skills {
        let Some(s_obj) = skill.as_object() else {
            return Err(String::from("Each skill requires an id"));
        };
        let Some(skill_id) = s_obj
            .get("id")
            .and_then(Value::as_str)
            .filter(|s| is_valid_id(s))
        else {
            return Err(String::from("Each skill requires an id"));
        };
        if !skill_ids.insert(skill_id) {
            return Err(String::from("Skill IDs must be unique"));
        }

        let Some(when) = s_obj.get("when").and_then(Value::as_object) else {
            return Err(format!("Skill {skill_id} requires when.state"));
        };
        if when
            .get("state")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .is_none()
        {
            return Err(format!("Skill {skill_id} requires when.state"));
        }

        let Some(proposal) = s_obj.get("propose").and_then(Value::as_object) else {
            return Err(format!("Skill {skill_id} has unsupported proposal type"));
        };
        let Some(ptype) = proposal.get("type").and_then(Value::as_str) else {
            return Err(format!("Skill {skill_id} has unsupported proposal type"));
        };
        let supported_type =
            matches!(ptype, "key" | "click" | "wait") || (schema_version == 2 && ptype == "action");
        if !supported_type {
            return Err(format!("Skill {skill_id} has unsupported proposal type"));
        }

        let params_map = match proposal.get("parameters") {
            None => None,
            Some(val) => Some(
                val.as_object()
                    .ok_or_else(|| format!("Skill {skill_id} parameters must be an object"))?,
            ),
        };
        let empty_params = Map::new();
        let params = params_map.unwrap_or(&empty_params);

        let allowed_params: BTreeSet<&str> = match ptype {
            "key" => ["key"].into_iter().collect(),
            "click" => ["x", "y"].into_iter().collect(),
            "wait" => ["duration_ms"].into_iter().collect(),
            "action" => ["action_id"].into_iter().collect(),
            _ => BTreeSet::new(),
        };
        let param_keys: BTreeSet<&str> = params.keys().map(String::as_str).collect();
        let proposal_keys: BTreeSet<&str> = proposal.keys().map(String::as_str).collect();
        let when_keys: BTreeSet<&str> = when.keys().map(String::as_str).collect();
        let skill_keys: BTreeSet<&str> = s_obj.keys().map(String::as_str).collect();

        if param_keys != allowed_params
            || proposal_keys != expected_propose_keys
            || when_keys != expected_when_keys
            || skill_keys != expected_skill_keys
        {
            return Err(format!(
                "Skill {skill_id} has unsupported or missing fields"
            ));
        }

        match ptype {
            "wait" => {
                let duration = strict_int(params.get("duration_ms"));
                if !duration.is_some_and(|d| (0..=60_000).contains(&d)) {
                    return Err(String::from(
                        "Wait duration must be an integer from 0 to 60000 ms",
                    ));
                }
            }
            "key" => {
                if params
                    .get("key")
                    .and_then(Value::as_str)
                    .filter(|s| !s.trim().is_empty())
                    .is_none()
                {
                    return Err(format!(
                        "Skill {skill_id} key proposal requires parameters.key"
                    ));
                }
            }
            "action" => {
                let known = params
                    .get("action_id")
                    .and_then(Value::as_str)
                    .is_some_and(|id| action_registry.contains(id));
                if !known {
                    return Err(format!("Skill {skill_id} refers to an unknown action"));
                }
            }
            "click" => {
                for coord in ["x", "y"] {
                    let valid =
                        finite_number(params.get(coord)).is_some_and(|v| (0.0..=1.0).contains(&v));
                    if !valid {
                        return Err(format!(
                            "Skill {skill_id} click {coord} must be normalized 0..1"
                        ));
                    }
                }
            }
            _ => {}
        }
    }

    let serialized = serde_json::to_string(pack)
        .map_err(|_| String::from("Pack must contain finite JSON data"))?;
    if (serialized.len() as u64) > DEFAULT_DATA_LIMIT_BYTES {
        return Err(String::from("Pack exceeds 1 MiB"));
    }

    Ok(())
}

/// Creates a validated starter schema v1 draft pack (`tools/game_packs.py::new_pack` parity).
pub fn new_pack(pack_id: &str, title: &str, game_id: &str) -> Result<Value, String> {
    let pack = serde_json::json!({
        "schema_version": 1,
        "pack_id": pack_id,
        "title": title,
        "game_id": game_id,
        "version": "0.1.0",
        "status": "draft",
        "capabilities": [],
        "skills": [],
        "fixtures": [],
        "dependencies": [],
    });
    validate_pack(&pack)?;
    Ok(pack)
}

/// Loads and validates a pack from either a directory containing `pack.json` or a direct file path
/// (`tools/game_packs.py::load_pack` parity), returning both the validated JSON and its SHA-256 hex.
pub fn load_pack_with_hash(path: &Path) -> Result<(Value, String, PathBuf), String> {
    let candidate = if path.is_dir() {
        path.join("pack.json")
    } else {
        path.to_path_buf()
    };
    let raw = read_bounded_bytes(&candidate, DEFAULT_DATA_LIMIT_BYTES)
        .map_err(|exc| format!("Cannot load pack: {exc}"))?;
    let val = decode_strict_json(&raw).map_err(|exc| format!("Cannot load pack: {exc}"))?;
    validate_pack(&val).map_err(|exc| format!("Cannot load pack: {exc}"))?;
    Ok((val, sha256_hex(&raw), candidate))
}

/// Saves a validated pack into `<library>/<pack_id>/<version>/pack.json` as an immutable version,
/// refusing to overwrite an existing directory (`tools/game_packs.py::save_pack` parity).
pub fn save_pack(
    pack: &Value,
    library: &Path,
    source_directory: Option<&Path>,
) -> Result<PathBuf, String> {
    validate_pack(pack)?;
    let Some(obj) = pack.as_object() else {
        return Err(String::from("Pack must be a JSON object"));
    };
    let pack_id = obj
        .get("pack_id")
        .and_then(Value::as_str)
        .ok_or_else(|| String::from("pack_id missing"))?;
    let version = obj
        .get("version")
        .and_then(Value::as_str)
        .ok_or_else(|| String::from("version missing"))?;

    fs::create_dir_all(library)
        .map_err(|err| format!("Cannot create library '{}': {err}", library.display()))?;
    let canonical_library = fs::canonicalize(library)
        .map_err(|err| format!("Cannot resolve library '{}': {err}", library.display()))?;
    let parent_dir = canonical_library.join(pack_id);
    fs::create_dir_all(&parent_dir)
        .map_err(|err| format!("Cannot create pack directory: {err}"))?;
    let canonical_parent = fs::canonicalize(&parent_dir)
        .map_err(|err| format!("Cannot resolve pack directory: {err}"))?;
    if !canonical_parent.starts_with(&canonical_library) {
        return Err(String::from("Pack destination escapes the library"));
    }

    let destination = canonical_parent.join(version);
    if destination.exists() {
        return Err(String::from(
            "This pack version already exists; increment version to save edits",
        ));
    }

    let stage_dir = create_unique_staging_dir(&canonical_parent, ".pack-")?;
    let result = (|| -> Result<(), String> {
        let fixtures = obj
            .get("fixtures")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        if !fixtures.is_empty() {
            let Some(source_dir) = source_directory else {
                return Err(String::from(
                    "Saving attached examples requires the source pack folder",
                ));
            };
            copy_fixtures(fixtures, source_dir, &stage_dir)?;
        }
        let sorted = canonicalize_json_keys(pack);
        let mut encoded = serde_json::to_string_pretty(&sorted)
            .map_err(|err| format!("Failed to serialize pack JSON: {err}"))?;
        encoded.push('\n');
        fs::write(stage_dir.join("pack.json"), encoded.as_bytes())
            .map_err(|err| format!("Failed to write pack.json: {err}"))?;
        fs::rename(&stage_dir, &destination)
            .map_err(|err| format!("Failed to finalize pack version directory: {err}"))?;
        Ok(())
    })();

    if let Err(err) = result {
        let _ = fs::remove_dir_all(&stage_dir);
        return Err(err);
    }

    Ok(destination)
}

fn copy_fixtures(fixtures: &[Value], source: &Path, destination: &Path) -> Result<(), String> {
    let canonical_source = fs::canonicalize(source)
        .map_err(|err| format!("Cannot resolve source pack folder: {err}"))?;
    if fixtures.len() > 16 {
        return Err(String::from("At most 16 attached sessions are supported"));
    }

    let mut copied = BTreeSet::<PathBuf>::new();
    let mut total_bytes: u64 = 0;

    let mut copy_file = |path: &Path| -> Result<Vec<u8>, String> {
        let meta = fs::symlink_metadata(path)
            .map_err(|err| format!("Cannot inspect '{}': {err}", path.display()))?;
        if meta.file_type().is_symlink() {
            return Err(String::from("Example file escapes the source pack"));
        }
        let resolved = fs::canonicalize(path)
            .map_err(|err| format!("Cannot resolve '{}': {err}", path.display()))?;
        if !resolved.starts_with(&canonical_source) {
            return Err(String::from("Example file escapes the source pack"));
        }
        let relative = resolved
            .strip_prefix(&canonical_source)
            .map_err(|_| String::from("Example file escapes the source pack"))?
            .to_path_buf();
        let raw = read_bounded_bytes(&resolved, MAX_FIXTURE_BYTES)?;
        if copied.insert(relative.clone()) {
            total_bytes = total_bytes.saturating_add(raw.len() as u64);
            if total_bytes > MAX_FIXTURE_BYTES || copied.len() > 2048 {
                return Err(String::from("Attached examples exceed the pack limits"));
            }
            let target = destination.join(&relative);
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent)
                    .map_err(|err| format!("Cannot create fixture subdir: {err}"))?;
            }
            fs::write(&target, &raw)
                .map_err(|err| format!("Cannot write fixture '{}': {err}", target.display()))?;
        }
        Ok(raw)
    };

    for fixture in fixtures {
        let Some(rel) = fixture.as_str() else {
            return Err(String::from(
                "Fixture must be a relative session path inside the pack",
            ));
        };
        if rel.is_empty()
            || rel.contains('\\')
            || rel.contains(':')
            || rel.starts_with('/')
            || Path::new(rel)
                .components()
                .any(|c| matches!(c, Component::ParentDir))
        {
            return Err(String::from(
                "Fixture must be a relative session path inside the pack",
            ));
        }
        let session_path = canonical_source.join(rel);
        let resolved_session = fs::canonicalize(&session_path)
            .map_err(|_| String::from("Fixture escapes the source pack"))?;
        if !resolved_session.starts_with(&canonical_source) {
            return Err(String::from("Fixture escapes the source pack"));
        }
        let snapshot = read_session_snapshot(&resolved_session)?;
        copy_file(&resolved_session)?;
        let session_parent = resolved_session.parent().unwrap_or(&canonical_source);
        copy_file(&session_parent.join(&snapshot.events_file))?;
        for event in &snapshot.events {
            let Some(image_val) = event.payload.get("image") else {
                continue;
            };
            if image_val.is_null() {
                continue;
            }
            let Some(image) = image_val.as_str().filter(|s| is_local_filename(s)) else {
                return Err(String::from("Example image must be a local filename"));
            };
            let raw = copy_file(&session_parent.join(image))?;
            let Some(expected) = event.payload.get("sha256").and_then(Value::as_str) else {
                return Err(String::from("Example image hash does not match"));
            };
            if sha256_hex(&raw) != expected.to_ascii_lowercase() {
                return Err(String::from("Example image hash does not match"));
            }
        }
    }

    Ok(())
}

/// Returns data-only proposals matching an observation payload without ever dispatching input
/// (`tools/game_packs.py::propose_for_observation` parity).
pub fn propose_for_observation(
    pack: &Value,
    observation: &Map<String, Value>,
) -> Result<Vec<Value>, String> {
    validate_pack(pack)?;
    let Some(obj) = pack.as_object() else {
        return Ok(Vec::new());
    };
    let Some(state) = observation.get("state").and_then(Value::as_str) else {
        return Ok(Vec::new());
    };

    let schema_version = strict_int(obj.get("schema_version")).unwrap_or(1);
    if schema_version == 2
        && (state == "unknown" || observation.get("stale").and_then(Value::as_bool) == Some(true))
    {
        return Ok(Vec::new());
    }

    let mut action_by_id: BTreeMap<&str, &Value> = BTreeMap::new();
    if let Some(actions) = obj.get("actions").and_then(Value::as_array) {
        for action in actions {
            if let Some(id) = action.get("id").and_then(Value::as_str) {
                action_by_id.insert(id, action);
            }
        }
    }

    let mut matches = Vec::new();
    if let Some(skills) = obj.get("skills").and_then(Value::as_array) {
        for skill in skills {
            let skill_state = skill
                .get("when")
                .and_then(|w| w.get("state"))
                .and_then(Value::as_str);
            if skill_state != Some(state) {
                continue;
            }
            let Some(skill_id) = skill.get("id").and_then(Value::as_str) else {
                continue;
            };
            let Some(proposal) = skill.get("propose") else {
                continue;
            };

            let mut item = Map::new();
            item.insert("skill_id".to_string(), Value::String(skill_id.to_string()));
            item.insert("proposal".to_string(), proposal.clone());

            if proposal.get("type").and_then(Value::as_str) == Some("action") {
                if let Some(action_id) = proposal
                    .get("parameters")
                    .and_then(|p| p.get("action_id"))
                    .and_then(Value::as_str)
                {
                    if let Some(resolved) = action_by_id.get(action_id) {
                        item.insert("resolved_action".to_string(), (*resolved).clone());
                    }
                }
            }

            matches.push(Value::Object(item));
        }
    }
    Ok(matches)
}

/// Evaluates a validated draft pack against a recorded session read-only and returns the exact
/// report object matching `tools/evaluate_game_pack.py::evaluate`.
pub fn evaluate_game_pack(
    pack_path: &Path,
    session_path: &Path,
    expected_path: Option<&Path>,
) -> Result<Value, String> {
    let (pack, pack_sha256, _) = load_pack_with_hash(pack_path)?;
    let snapshot = read_session_snapshot(session_path)?;

    let mut event_counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut proposal_counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut unmatched_states: BTreeMap<String, usize> = BTreeMap::new();
    let mut unmatched: usize = 0;
    let mut total_observations: usize = 0;
    let mut actual: Vec<Value> = Vec::new();

    for event in &snapshot.events {
        *event_counts.entry(event.kind.clone()).or_insert(0) += 1;
        if event.kind != "observation" {
            continue;
        }
        total_observations += 1;
        let matches = propose_for_observation(&pack, &event.payload)?;
        if matches.is_empty() {
            unmatched += 1;
            let label = match event.payload.get("state").and_then(Value::as_str) {
                Some(s) if s.chars().count() <= 120 => s.to_string(),
                _ => String::from("(missing or invalid)"),
            };
            if unmatched_states.contains_key(&label) || unmatched_states.len() < 20 {
                *unmatched_states.entry(label).or_insert(0) += 1;
            } else {
                *unmatched_states.entry(String::from("(other)")).or_insert(0) += 1;
            }
        }
        for matched in matches {
            if actual.len() >= MAX_EVAL_PROPOSALS {
                return Err(format!(
                    "Replay exceeds the {MAX_EVAL_PROPOSALS}-proposal limit"
                ));
            }
            if let Some(skill_id) = matched.get("skill_id").and_then(Value::as_str) {
                *proposal_counts.entry(skill_id.to_string()).or_insert(0) += 1;
            }
            let mut with_event = Map::new();
            with_event.insert(
                "event_id".to_string(),
                Value::String(event.event_id.clone()),
            );
            if let Some(m_obj) = matched.as_object() {
                for (k, v) in m_obj {
                    with_event.insert(k.clone(), v.clone());
                }
            }
            actual.push(Value::Object(with_event));
        }
    }

    let examples: Vec<Value> = actual.iter().take(MAX_REPORT_EXAMPLES).cloned().collect();
    let examples_truncated = actual.len() > MAX_REPORT_EXAMPLES;

    let mut report = Map::new();
    report.insert("report_schema".to_string(), Value::Number(Number::from(1)));
    report.insert(
        "mode".to_string(),
        Value::String(String::from("offline_replay_read_only")),
    );
    report.insert(
        "pack".to_string(),
        serde_json::json!({
            "id": pack["pack_id"],
            "version": pack["version"],
            "sha256": pack_sha256,
        }),
    );
    report.insert(
        "session".to_string(),
        serde_json::json!({
            "id": snapshot.session_id,
            "sha256_manifest": snapshot.sha256_manifest,
            "sha256_events": snapshot.sha256_events,
        }),
    );
    report.insert("events".to_string(), counts_to_json(&event_counts));
    report.insert(
        "observations".to_string(),
        Value::Number(Number::from(total_observations)),
    );
    report.insert(
        "unmatched_observations".to_string(),
        Value::Number(Number::from(unmatched)),
    );
    report.insert(
        "unmatched_states".to_string(),
        counts_to_json(&unmatched_states),
    );
    report.insert(
        "proposals_by_skill".to_string(),
        counts_to_json(&proposal_counts),
    );
    report.insert("proposal_examples".to_string(), Value::Array(examples));
    report.insert(
        "proposal_examples_truncated".to_string(),
        Value::Bool(examples_truncated),
    );
    report.insert("dispatches".to_string(), Value::Number(Number::from(0)));
    report.insert(
        "verified_outcomes".to_string(),
        Value::Number(Number::from(0)),
    );
    report.insert(
        "qualification".to_string(),
        Value::String(String::from("draft_replay_evidence_only")),
    );

    if let Some(exp_path) = expected_path {
        let raw_exp = read_bounded_bytes(exp_path, DEFAULT_DATA_LIMIT_BYTES)?;
        let expected_val = decode_strict_json(&raw_exp)?;
        let Some(expected_items) = expected_val.as_array() else {
            return Err(String::from("Expected proposals must be a JSON array"));
        };
        let pack_actions = pack
            .get("actions")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();

        for item in expected_items {
            let Some(item_obj) = item.as_object() else {
                return Err(String::from("Malformed expected proposal"));
            };
            let mut required_fields: BTreeSet<&str> =
                ["event_id", "skill_id", "proposal"].into_iter().collect();
            let is_action_prop = item_obj
                .get("proposal")
                .and_then(Value::as_object)
                .and_then(|p| p.get("type"))
                .and_then(Value::as_str)
                == Some("action");
            if is_action_prop {
                required_fields.insert("resolved_action");
            }
            let actual_fields: BTreeSet<&str> = item_obj.keys().map(String::as_str).collect();
            let valid_event_id = item_obj
                .get("event_id")
                .and_then(Value::as_str)
                .is_some_and(|s| !s.trim().is_empty());
            if actual_fields != required_fields || !valid_event_id {
                return Err(String::from("Malformed expected proposal"));
            }

            let mut check = new_pack("expectation", "Expected proposal", "fixture")?;
            if let Some(resolved_action) = item_obj.get("resolved_action") {
                if !pack_actions.iter().any(|a| a == resolved_action) {
                    return Err(String::from(
                        "Expected action does not match the pack registry",
                    ));
                }
                if let Some(check_obj) = check.as_object_mut() {
                    check_obj.insert("schema_version".to_string(), Value::Number(Number::from(2)));
                    check_obj.insert("actions".to_string(), Value::Array(pack_actions.clone()));
                }
            }
            if let Some(check_obj) = check.as_object_mut() {
                check_obj.insert(
                    "skills".to_string(),
                    serde_json::json!([{
                        "id": item_obj["skill_id"],
                        "when": { "state": "fixture" },
                        "propose": item_obj["proposal"],
                    }]),
                );
            }
            validate_pack(&check)?;
        }

        let passed = total_observations > 0 && actual == *expected_items;
        report.insert(
            "expectations".to_string(),
            serde_json::json!({
                "sha256": sha256_hex(&raw_exp),
                "passed": passed,
                "expected": expected_val,
                "actual": Value::Array(actual),
            }),
        );
    }

    Ok(canonicalize_json_keys(&Value::Object(report)))
}

/// Validates that `report_path` does not alias any of the evaluation input files, then writes the
/// report atomically via a sibling temporary file (`tools/evaluate_game_pack.py::write_report`).
pub fn write_evaluation_report_checked(
    pack_path: &Path,
    session_path: &Path,
    expected_path: Option<&Path>,
    report_path: &Path,
    report: &Value,
) -> Result<(), String> {
    let pack_file = if pack_path.is_dir() {
        pack_path.join("pack.json")
    } else {
        pack_path.to_path_buf()
    };
    let snapshot = read_session_snapshot(session_path)?;
    let session_dir = parent_dir(session_path);

    let mut inputs = vec![
        pack_file,
        session_path.to_path_buf(),
        session_dir.join(&snapshot.events_file),
    ];
    if let Some(exp) = expected_path {
        inputs.push(exp.to_path_buf());
    }

    let report_parent = parent_dir(report_path);
    fs::create_dir_all(report_parent)
        .map_err(|err| format!("Cannot create report directory: {err}"))?;
    let report_canonical = resolve_path_for_collision(report_path)?;
    for input in &inputs {
        if let Ok(input_canonical) = fs::canonicalize(input) {
            if input_canonical == report_canonical {
                return Err(String::from(
                    "Report destination must differ from input files",
                ));
            }
        }
    }

    let sorted = canonicalize_json_keys(report);
    let mut encoded = serde_json::to_string_pretty(&sorted)
        .map_err(|err| format!("Failed to serialize evaluation report: {err}"))?;
    encoded.push('\n');

    write_atomic_bytes(report_path, encoded.as_bytes())
}

/// Compares two versions of the same pack on the same recorded session without dispatching input
/// (`tools/compare_pack_versions.py::compare` parity).
pub fn compare_pack_versions(
    first_path: &Path,
    second_path: &Path,
    session_path: &Path,
) -> Result<Value, String> {
    let (first, first_hash, _) = load_pack_with_hash(first_path)?;
    let (second, second_hash, _) = load_pack_with_hash(second_path)?;

    if first["game_id"] != second["game_id"] || first["pack_id"] != second["pack_id"] {
        return Err(String::from("Compare versions of the same pack and game"));
    }

    let snapshot = read_session_snapshot(session_path)?;
    let mut observations: usize = 0;
    let mut unchanged: usize = 0;
    let mut different: usize = 0;
    let mut changes: Vec<Value> = Vec::new();

    for event in &snapshot.events {
        if event.kind != "observation" {
            continue;
        }
        let left = propose_for_observation(&first, &event.payload)?;
        let right = propose_for_observation(&second, &event.payload)?;
        observations += 1;
        if left == right {
            unchanged += 1;
            continue;
        }
        different += 1;
        if changes.len() < MAX_REPORT_EXAMPLES {
            changes.push(serde_json::json!({
                "event_id": event.event_id,
                "time_ms": event.time_ms,
                "first": left,
                "second": right,
            }));
        }
    }

    let report = serde_json::json!({
        "report_schema": 1,
        "mode": "offline_pack_comparison",
        "first": {
            "id": first["pack_id"],
            "version": first["version"],
            "sha256": first_hash,
        },
        "second": {
            "id": second["pack_id"],
            "version": second["version"],
            "sha256": second_hash,
        },
        "session": {
            "id": snapshot.session_id,
            "sha256_manifest": snapshot.sha256_manifest,
            "sha256_events": snapshot.sha256_events,
        },
        "observations": observations,
        "unchanged": unchanged,
        "different": different,
        "examples_truncated": different > changes.len(),
        "examples": changes,
        "dispatches": 0,
        "verified_outcomes": 0,
        "note": "Different proposals do not establish that either pack plays better.",
    });

    Ok(canonicalize_json_keys(&report))
}

/// Runs the offline CORE-PACK-CONTRACTS-02 G1–G3 acceptance gates and records G4 as skipped
/// (`tools/check_core_pack_contract_gates.py` parity).
pub fn check_core_pack_contract_gates(
    pack_dir: &Path,
    expected_path: Option<&Path>,
) -> CorePackContractGateReport {
    let mut stages = Vec::new();
    let pack = match load_pack_with_hash(pack_dir) {
        Ok((pack, _, _)) => pack,
        Err(err) => {
            stages.push(ContractGateStage {
                name: String::from("G1_static_dump_audit"),
                passed: Some(false),
                note: format!("pack rejected: {err}"),
            });
            return CorePackContractGateReport { stages };
        }
    };

    let schema_ver = strict_int(pack.get("schema_version")).unwrap_or(0);
    stages.push(ContractGateStage {
        name: String::from("G1_static_dump_audit"),
        passed: Some(true),
        note: format!("pack.json valid (schema {schema_ver})"),
    });

    // Discover session: sorted `sessions/*.json` takes precedence over top-level `session.json`.
    let mut session: Option<PathBuf> = None;
    let sessions_dir = pack_dir.join("sessions");
    if let Ok(read_dir) = fs::read_dir(&sessions_dir) {
        let mut json_files: Vec<PathBuf> = read_dir
            .flatten()
            .map(|entry| entry.path())
            .filter(|p| {
                p.extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case("json"))
            })
            .collect();
        // The Python tool sorts the paths themselves, which ignores case on Windows. The original
        // name breaks ties.
        json_files.sort_by_key(|p| {
            let name = p.file_name().map(|n| n.to_string_lossy().into_owned());
            let name = name.unwrap_or_default();
            (name.to_ascii_lowercase(), name)
        });
        if let Some(first) = json_files.into_iter().next() {
            session = Some(first);
        }
    }
    if session.is_none() {
        let top = pack_dir.join("session.json");
        if top.is_file() {
            session = Some(top);
        }
    }

    let mut comparison = ContractGateStage {
        name: String::from("G2_synthetic_fixture_tests"),
        passed: None,
        note: String::from("no expected proposals supplied"),
    };
    let mut replay = ContractGateStage {
        name: String::from("G3_recorded_replay"),
        passed: None,
        note: String::from("no session found"),
    };

    let eval_result: Result<(), String> = (|| {
        if session.is_none() && expected_path.is_some() {
            return Err(String::from("expected proposals require a replay session"));
        }
        if let Some(ref session_path) = session {
            let report = evaluate_game_pack(pack_dir, session_path, expected_path)?;
            let mut expectations_passed: Option<bool> = None;
            if let Some(matches) = report.get("expectations").and_then(Value::as_object) {
                let passed = matches
                    .get("passed")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let actual_len = matches
                    .get("actual")
                    .and_then(Value::as_array)
                    .map(Vec::len)
                    .unwrap_or(0);
                let expected_len = matches
                    .get("expected")
                    .and_then(Value::as_array)
                    .map(Vec::len)
                    .unwrap_or(0);
                expectations_passed = Some(passed);
                comparison = ContractGateStage {
                    name: String::from("G2_synthetic_fixture_tests"),
                    passed: Some(passed),
                    note: format!("{actual_len} actual, {expected_len} expected proposals"),
                };
            }
            let session_name = session_path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| session_path.display().to_string());
            let obs = report
                .get("observations")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            let dispatches = report
                .get("dispatches")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            replay = ContractGateStage {
                name: String::from("G3_recorded_replay"),
                passed: Some(expectations_passed.unwrap_or(true)),
                note: format!("{session_name}: {obs} observations, {dispatches} dispatches"),
            };
        }
        Ok(())
    })();

    if let Err(err) = eval_result {
        replay = ContractGateStage {
            name: String::from("G3_recorded_replay"),
            passed: Some(false),
            note: format!("replay rejected: {err}"),
        };
        if expected_path.is_some() {
            comparison = ContractGateStage {
                name: String::from("G2_synthetic_fixture_tests"),
                passed: None,
                note: String::from("replay rejected"),
            };
        }
    }

    stages.push(comparison);
    stages.push(replay);
    stages.push(ContractGateStage {
        name: String::from("G4_live_qualification"),
        passed: None,
        note: String::from("requires a separate live run"),
    });

    CorePackContractGateReport { stages }
}

/// Formats a read-only session replay summary (`tools/replay_session.py` parity).
pub fn format_session_replay_summary(
    session_path: &Path,
    pack_path: Option<&Path>,
    include_proposals: bool,
) -> Result<String, String> {
    let snapshot = read_session_snapshot(session_path)?;
    let pack = match pack_path {
        Some(path) => Some(load_pack_with_hash(path)?.0),
        None => None,
    };

    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut proposals: Vec<(i64, Value)> = Vec::new();
    for event in &snapshot.events {
        *counts.entry(event.kind.clone()).or_insert(0) += 1;
        if let Some(ref loaded_pack) = pack {
            if event.kind == "observation" {
                for result in propose_for_observation(loaded_pack, &event.payload)? {
                    proposals.push((event.sequence, result));
                }
            }
        }
    }

    let mut out = String::new();
    out.push_str(&format!("Session: {}\n", snapshot.session_id));
    out.push_str("Validated recorded events:\n");
    for (kind, count) in counts {
        out.push_str(&format!("  {kind}: {count}\n"));
    }
    out.push_str("Replay is read-only; no desktop input was sent.\n");
    if include_proposals {
        for (sequence, result) in proposals {
            let skill_id = result.get("skill_id").and_then(Value::as_str).unwrap_or("");
            let proposal = result
                .get("proposal")
                .map(|p| serde_json::to_string(p).unwrap_or_else(|_| "{}".to_string()))
                .unwrap_or_else(|| "{}".to_string());
            out.push_str(&format!(
                "SIMULATED sequence={sequence} skill={skill_id} proposal={proposal}\n"
            ));
        }
    }
    Ok(out)
}

fn strict_int(value: Option<&Value>) -> Option<i64> {
    match value {
        Some(Value::Number(n)) => n.as_i64(),
        _ => None,
    }
}

fn finite_number(value: Option<&Value>) -> Option<f64> {
    match value {
        Some(Value::Number(n)) => n.as_f64().filter(|f| f.is_finite()),
        _ => None,
    }
}

/// The folder holding `path`. A bare file name has an empty parent, which cannot be resolved.
pub(crate) fn parent_dir(path: &Path) -> &Path {
    match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => Path::new("."),
    }
}

fn is_local_filename(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && !name.contains('/')
        && !name.contains('\\')
        && !name.contains(':')
        && Path::new(name).file_name().and_then(|s| s.to_str()) == Some(name)
}

fn is_valid_id(s: &str) -> bool {
    let bytes = s.as_bytes();
    if bytes.is_empty() || bytes.len() > 64 {
        return false;
    }
    let first = bytes[0];
    if !(first.is_ascii_lowercase() || first.is_ascii_digit()) {
        return false;
    }
    bytes[1..]
        .iter()
        .all(|&b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'_' | b'-'))
}

fn is_valid_pack_segment_id(s: &str) -> bool {
    if !is_valid_id(s) || s.ends_with('.') {
        return false;
    }
    let head = s.split('.').next().unwrap_or("");
    !RESERVED_IDS.contains(&head)
}

fn is_uppercase_key_name(s: &str) -> bool {
    let bytes = s.as_bytes();
    (1..=32).contains(&bytes.len())
        && bytes
            .iter()
            .all(|&b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
}

fn validate_unique_id_list(
    value: Option<&Value>,
    err_msg: &str,
) -> Result<BTreeSet<String>, String> {
    let Some(arr) = value.and_then(Value::as_array) else {
        return Err(err_msg.to_string());
    };
    if !(1..=32).contains(&arr.len()) {
        return Err(err_msg.to_string());
    }
    let mut set = BTreeSet::new();
    for elem in arr {
        let Some(s) = elem.as_str() else {
            return Err(err_msg.to_string());
        };
        if !is_valid_id(s) || !set.insert(s.to_string()) {
            return Err(err_msg.to_string());
        }
    }
    Ok(set)
}

/// Validates strict standard Base64 (`[A-Za-z0-9+/=]` with valid padding, matching Python
/// `base64.b64decode(v, validate=True)`) and returns the exact decoded byte length.
fn strict_base64_decoded_len(input: &str) -> Option<usize> {
    let bytes = input.as_bytes();
    if !bytes.len().is_multiple_of(4) {
        return None;
    }
    if bytes.is_empty() {
        return Some(0);
    }
    let pad = if bytes.ends_with(b"==") {
        2
    } else if bytes.ends_with(b"=") {
        1
    } else {
        0
    };
    let data_len = bytes.len() - pad;
    if !bytes[..data_len]
        .iter()
        .all(|&b| b.is_ascii_alphanumeric() || b == b'+' || b == b'/')
    {
        return None;
    }
    Some((bytes.len() / 4) * 3 - pad)
}

fn counts_to_json(counts: &BTreeMap<String, usize>) -> Value {
    let mut map = Map::new();
    for (k, &v) in counts {
        map.insert(k.clone(), Value::Number(Number::from(v)));
    }
    Value::Object(map)
}

fn canonicalize_json_keys(val: &Value) -> Value {
    match val {
        Value::Object(map) => {
            let mut sorted_keys: Vec<&String> = map.keys().collect();
            sorted_keys.sort();
            let mut out = Map::new();
            for k in sorted_keys {
                out.insert(k.clone(), canonicalize_json_keys(&map[k]));
            }
            Value::Object(out)
        }
        Value::Array(items) => Value::Array(items.iter().map(canonicalize_json_keys).collect()),
        other => other.clone(),
    }
}

/// Maximum actions admitted in one bounded dodge test report (`compare_pack_versions.py`).
const MAX_DODGE_ACTIONS: usize = 10;
/// Minimum finite coordinate delta that counts as observed native movement (engine pixels).
const NATIVE_MOVEMENT_MIN_DELTA: f64 = 4.0;

/// Resolves `name` inside `run_dir`, refusing symlinks and escapes, and returns its bytes.
fn read_run_evidence(run_dir: &Path, name: &str, limit: u64) -> Result<Vec<u8>, String> {
    let file = run_dir.join(name);
    let meta = fs::symlink_metadata(&file)
        .map_err(|err| format!("Cannot read '{}': {err}", file.display()))?;
    if meta.file_type().is_symlink() {
        return Err(String::from("Evidence escapes the run folder"));
    }
    let canon_dir = fs::canonicalize(run_dir)
        .map_err(|err| format!("Cannot resolve '{}': {err}", run_dir.display()))?;
    let canon_file = fs::canonicalize(&file)
        .map_err(|err| format!("Cannot resolve '{}': {err}", file.display()))?;
    if !canon_file.starts_with(&canon_dir) {
        return Err(String::from("Evidence escapes the run folder"));
    }
    read_bounded_bytes(&file, limit)
}

fn point_pair(value: Option<&Value>) -> Option<(f64, f64)> {
    let arr = value?.as_array()?;
    if arr.len() != 2 {
        return None;
    }
    Some((finite_number(arr.first())?, finite_number(arr.get(1))?))
}

/// Checks a native action outcome against its saved, hashed engine response
/// (`check_native_action` parity).
fn check_native_action(run_dir: &Path, action: &Map<String, Value>) -> Result<(), String> {
    let status = action.get("input_status").and_then(Value::as_str);
    let outcome = action.get("outcome").and_then(Value::as_str);
    if status == Some("issued") && outcome == Some("unknown") {
        return Ok(());
    }
    if status != Some("acknowledged") {
        return Err(String::from("Invalid native action status"));
    }
    let relative = action.get("evidence").and_then(Value::as_str);
    let digest = action.get("evidence_sha256").and_then(Value::as_str);
    let (Some(relative), Some(digest)) = (relative, digest) else {
        return Err(String::from("Invalid native action evidence"));
    };
    let name_ok = relative
        .strip_prefix("channel/response-")
        .and_then(|r| r.strip_suffix(".json"))
        .is_some_and(|digits| digits.len() == 4 && digits.bytes().all(|b| b.is_ascii_digit()));
    if !name_ok {
        return Err(String::from("Invalid native action evidence"));
    }
    let channel = run_dir.join("channel");
    if fs::symlink_metadata(&channel)
        .map(|m| m.file_type().is_symlink())
        .unwrap_or(false)
    {
        return Err(String::from("Native evidence escapes the run folder"));
    }
    let raw = read_run_evidence(run_dir, relative, 64 * 1024)?;
    if !sha256_hex(&raw).eq_ignore_ascii_case(digest) {
        return Err(String::from("Native evidence hash does not match"));
    }
    let response = decode_strict_json(&raw)?;
    let kind_ok = response.get("kind").and_then(Value::as_str) == Some("action-result");
    let visible = response.get("visible").and_then(Value::as_bool);
    let action_name = action.get("action").and_then(Value::as_str);
    if !kind_ok
        || response.get("id").is_none()
        || response.get("id") != action.get("request_id")
        || response.get("action").and_then(Value::as_str) != action_name
        || visible.is_none()
    {
        return Err(String::from(
            "Native action response does not match the report",
        ));
    }
    let (Some(before), Some(after)) = (
        point_pair(response.get("before")),
        point_pair(response.get("player")),
    ) else {
        return Err(String::from("Invalid native movement positions"));
    };
    let delta = match action_name {
        Some("move-left") => before.0 - after.0,
        Some("move-right") => after.0 - before.0,
        Some("move-up") => before.1 - after.1,
        Some("move-down") => after.1 - before.1,
        _ => return Err(String::from("Invalid native action")),
    };
    let expected = if visible == Some(false) {
        "unknown"
    } else if delta >= NATIVE_MOVEMENT_MIN_DELTA {
        "movement-observed"
    } else {
        "movement-not-observed"
    };
    if outcome != Some(expected)
        || action.get("visible").and_then(Value::as_bool) != visible
        || action.get("score") != response.get("score")
    {
        return Err(String::from(
            "Native movement result does not match engine evidence",
        ));
    }
    Ok(())
}

/// Validates one bounded dodge test report and returns `(report, sha256, outcome counts)`.
fn load_dodge_run(
    path: &Path,
) -> Result<(Map<String, Value>, String, BTreeMap<String, usize>), String> {
    let raw = read_bounded_bytes(path, MAX_EVENTS_FILE_BYTES)?;
    let data = decode_strict_json(&raw)?;
    let Some(obj) = data.as_object() else {
        return Err(String::from("Choose a Dodge test report"));
    };
    let mode = obj.get("mode").and_then(Value::as_str).unwrap_or("");
    if strict_int(obj.get("schema_version")) != Some(1)
        || !matches!(mode, "bounded_dodge_test" | "godot-native-test")
    {
        return Err(String::from("Choose a Dodge test report"));
    }
    let pack_ok = obj.get("pack").and_then(Value::as_object).is_some_and(|p| {
        ["Id", "Version", "Sha256"].iter().all(|f| {
            p.get(*f)
                .and_then(Value::as_str)
                .is_some_and(|s| !s.is_empty())
        })
    });
    if !pack_ok {
        return Err(String::from("Test report lacks pack identity"));
    }
    let actions = obj.get("actions").and_then(Value::as_array);
    let count_ok = actions.is_some_and(|a| {
        a.len() <= MAX_DODGE_ACTIONS && strict_int(obj.get("action_count")) == Some(a.len() as i64)
    });
    let (true, Some(actions)) = (count_ok, actions) else {
        return Err(String::from("Invalid test action count"));
    };
    let run_dir = parent_dir(path);
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for action in actions {
        let outcome = action
            .as_object()
            .and_then(|a| a.get("outcome"))
            .and_then(Value::as_str)
            .filter(|o| {
                matches!(
                    *o,
                    "unknown" | "movement-observed" | "movement-not-observed"
                )
            });
        let (Some(action), Some(outcome)) = (action.as_object(), outcome) else {
            return Err(String::from("Invalid test outcome"));
        };
        if mode == "godot-native-test" {
            check_native_action(run_dir, action)?;
        } else if outcome != "unknown" {
            let times: Vec<Option<f64>> =
                ["source_capture_ms", "down_ms", "up_ms", "after_capture_ms"]
                    .iter()
                    .map(|n| finite_number(action.get(*n)))
                    .collect();
            let sorted = times.windows(2).all(|w| w[0] <= w[1]);
            if action.get("receipt").and_then(Value::as_str) != Some("dispatched")
                || times.iter().any(Option::is_none)
                || !sorted
            {
                return Err(String::from(
                    "Movement outcome has invalid timing or receipt",
                ));
            }
            for prefix in ["before", "after"] {
                let name = action
                    .get(&format!("{prefix}_file"))
                    .and_then(Value::as_str);
                let want = action
                    .get(&format!("{prefix}_sha256"))
                    .and_then(Value::as_str);
                let (Some(name), Some(want)) = (name, want) else {
                    return Err(String::from("Movement outcome has invalid frame evidence"));
                };
                if !is_local_filename(name) {
                    return Err(String::from("Movement outcome has invalid frame evidence"));
                }
                let frame = read_run_evidence(run_dir, name, 16 * 1_048_576)?;
                if !sha256_hex(&frame).eq_ignore_ascii_case(want) {
                    return Err(String::from("Frame evidence hash does not match"));
                }
            }
        }
        *counts.entry(outcome.to_string()).or_insert(0) += 1;
    }
    Ok((obj.clone(), sha256_hex(&raw), counts))
}

/// Summarizes two bounded dodge test reports without scoring game success
/// (`tools/compare_pack_versions.py::compare_runs` parity).
pub fn compare_dodge_runs(first_path: &Path, second_path: &Path) -> Result<Value, String> {
    let (first, first_hash, first_counts) = load_dodge_run(first_path)?;
    let (second, second_hash, second_counts) = load_dodge_run(second_path)?;
    let pack_id = |d: &Map<String, Value>| d["pack"]["Id"].clone();
    if pack_id(&first) != pack_id(&second) {
        return Err(String::from("Choose test runs of the same pack"));
    }
    if first["mode"] != second["mode"] {
        return Err(String::from(
            "Compare runs that use the same observation and input mode",
        ));
    }
    let summary = |d: &Map<String, Value>, digest: &str, counts: &BTreeMap<String, usize>| {
        serde_json::json!({
            "run_id": d.get("run_id").cloned().unwrap_or(Value::Null),
            "report_sha256": digest,
            "mode": d["mode"],
            "pack": d["pack"],
            "stop_reason": d.get("stop_reason").cloned().unwrap_or(Value::Null),
            "action_count": d["action_count"],
            "outcomes": counts_to_json(counts),
        })
    };
    Ok(canonicalize_json_keys(&serde_json::json!({
        "report_schema": 1,
        "mode": "dodge_run_comparison",
        "first": summary(&first, &first_hash, &first_counts),
        "second": summary(&second, &second_hash, &second_counts),
        "note": "Movement observations do not prove survival, causation, or that one pack plays better. Runs may differ in game state and random events.",
    })))
}

/// A resolved path as an operator would type it. `fs::canonicalize` returns Windows' extended
/// `\\?\` form, which then appears in the printed path and the suggested next command.
pub fn operator_path(path: &Path) -> String {
    let text = path.display().to_string();
    match text.strip_prefix(r"\\?\UNC\") {
        Some(share) => format!(r"\\{share}"),
        None => text.strip_prefix(r"\\?\").unwrap_or(&text).to_string(),
    }
}

/// Default pack library for `--pack-authoring-flow new` (`pack_authoring_flow.py --library` default).
pub const DEFAULT_AUTHORING_LIBRARY: &str = ".local/game-packs";

/// The eight authoring steps `(step, what, surface)` printed by `guide`
/// (`tools/pack_authoring_flow.py::FLOW_STEPS`). Live steps (2, 3, 8) need the owner's scope.
pub const FLOW_STEPS: [(&str, &str, &str); 8] = [
    (
        "1. Game library",
        "list/open packs",
        "Maelstrom.exe -> Game Pack Workshop, or tools/create_game_pack.py",
    ),
    (
        "2. Attach/observe",
        "verify target identity (live, owner scope)",
        "native W101Adapter.Attach / Wizwalker observe",
    ),
    (
        "3. Record",
        "bounded session capture (live, owner scope)",
        "native recording; saved session.json + events.jsonl",
    ),
    (
        "4. Review/label",
        "teach states from saved evidence",
        "Workshop review, tools/replay_session.py",
    ),
    (
        "5. Draft pack",
        "author actions/skills as data",
        "Workshop rule editor, tools/create_game_pack.py",
    ),
    (
        "6. Test on a separate session",
        "offline acceptance gates G1-G3",
        "tools/pack_authoring_flow.py check <pack_dir>",
    ),
    (
        "7. Inspect results",
        "replay evidence + gate report",
        "Workshop report view, tools/evaluate_game_pack.py",
    ),
    (
        "8. Live qualification",
        "gate G4 (live, owner scope)",
        "coordinator-gated bounded run; never automatic",
    ),
];

/// Formats the authoring flow map (`print_guide` parity). Performs no I/O.
pub fn format_authoring_guide() -> String {
    let mut out = String::from(
        "Maelstrom authoring flow (data-only packs; live steps need the owner's bounded scope):\n",
    );
    for (step, what, surface) in FLOW_STEPS {
        out.push_str(&format!("  {step:<32} {what:<48} {surface}\n"));
    }
    out.push_str("Next after a passing offline check: package the draft (PACKAGING.md) or request a live G4 run.\n");
    out
}

/// Footer printed after `check`; never implies a live step (`cmd_check` parity).
pub fn authoring_check_footer(passed: bool) -> &'static str {
    if passed {
        "Offline gates passed. Next: inspect the replay evidence, then request a live G4\nqualification run (owner scope) or package the draft per PACKAGING.md.\n"
    } else {
        "Offline gates failed. Fix the FAIL stages above (pack schema, expected proposals\nor session evidence) and re-run this check; no live step is implied.\n"
    }
}

/// Parsed `maelstrom-runner --pack-authoring-flow ...` command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PackAuthoringFlowCommand {
    /// Create a draft pack (`new <pack_id> <title> <game_id> [--library DIR]`).
    New {
        /// Lowercase pack ID.
        pack_id: String,
        /// Pack title.
        title: String,
        /// Lowercase game ID.
        game_id: String,
        /// Target library root.
        library: PathBuf,
    },
    /// Run offline gates (`check <pack_dir> [--expect expected.json]`).
    Check {
        /// Pack directory.
        pack_dir: PathBuf,
        /// Optional expected proposals JSON.
        expect: Option<PathBuf>,
    },
    /// Print the flow map (`guide`).
    Guide,
}

/// Strictly parses `--pack-authoring-flow <new|check|guide> ...` by delegating to
/// [`parse_game_pack_args`], so unknown, duplicate and valueless flags and extra arguments are refused.
pub fn parse_pack_authoring_flow_args(args: &[String]) -> Result<PackAuthoringFlowCommand, String> {
    if args.first().map(String::as_str) != Some("--pack-authoring-flow") {
        return Err(String::from(
            "--pack-authoring-flow must be the first argument",
        ));
    }
    let rest = &args[2.min(args.len())..];
    match args.get(1).map(String::as_str) {
        Some("guide") => {
            if rest.is_empty() {
                Ok(PackAuthoringFlowCommand::Guide)
            } else {
                Err(String::from(
                    "--pack-authoring-flow guide takes no arguments",
                ))
            }
        }
        Some(sub @ ("new" | "check")) => {
            let mapped = if sub == "new" {
                "create"
            } else {
                "check-gates"
            };
            let mut delegated = vec![String::from("--game-pack"), String::from(mapped)];
            delegated.extend(rest.iter().cloned());
            match parse_game_pack_args(&delegated)? {
                GamePackCliCommand::CheckGates { pack_dir, expect } => {
                    Ok(PackAuthoringFlowCommand::Check { pack_dir, expect })
                }
                GamePackCliCommand::Create {
                    pack_id,
                    title,
                    game_id,
                    library,
                } => Ok(PackAuthoringFlowCommand::New {
                    pack_id,
                    title,
                    game_id,
                    library,
                }),
                _ => Err(String::from("unreachable authoring subcommand")),
            }
        }
        _ => Err(String::from(
            "--pack-authoring-flow requires: new | check | guide",
        )),
    }
}

pub(crate) fn resolve_path_for_collision(path: &Path) -> Result<PathBuf, String> {
    if path.exists() {
        return fs::canonicalize(path)
            .map_err(|err| format!("Cannot resolve '{}': {err}", path.display()));
    }
    let parent = parent_dir(path);
    let canonical_parent = fs::canonicalize(parent)
        .map_err(|err| format!("Cannot resolve '{}': {err}", parent.display()))?;
    let name = path
        .file_name()
        .ok_or_else(|| format!("Invalid destination path '{}'", path.display()))?;
    Ok(canonical_parent.join(name))
}

fn create_unique_staging_dir(parent: &Path, prefix: &str) -> Result<PathBuf, String> {
    let pid = std::process::id();
    for attempt in 0u32..1024 {
        let candidate = parent.join(format!("{prefix}{pid}-{attempt}"));
        match fs::create_dir(&candidate) {
            Ok(()) => return Ok(candidate),
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(err) => {
                return Err(format!(
                    "Cannot create staging directory '{}': {err}",
                    candidate.display()
                ));
            }
        }
    }
    Err(String::from("Could not allocate unique staging directory"))
}

fn write_atomic_bytes(destination: &Path, bytes: &[u8]) -> Result<(), String> {
    let parent = parent_dir(destination);
    fs::create_dir_all(parent)
        .map_err(|err| format!("Cannot create '{}': {err}", parent.display()))?;
    let pid = std::process::id();
    let mut temp_path: Option<PathBuf> = None;
    let mut temp_file: Option<File> = None;

    for attempt in 0u32..1024 {
        let candidate = parent.join(format!(".replay-{pid}-{attempt}.tmp"));
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(file) => {
                temp_path = Some(candidate);
                temp_file = Some(file);
                break;
            }
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(err) => {
                return Err(format!(
                    "Cannot create temporary report '{}': {err}",
                    candidate.display()
                ));
            }
        }
    }

    let (Some(tmp_path), Some(mut file)) = (temp_path, temp_file) else {
        return Err(String::from("Could not allocate temporary report file"));
    };

    let write_res = (|| -> Result<(), String> {
        file.write_all(bytes)
            .map_err(|err| format!("Cannot write report: {err}"))?;
        file.sync_all()
            .map_err(|err| format!("Cannot sync report: {err}"))?;
        drop(file);
        // On Windows, fs::rename may fail if destination already exists; replace atomically via
        // MoveFileExW when compiled on Windows.
        replace_file_atomic(&tmp_path, destination)?;
        Ok(())
    })();

    if let Err(err) = write_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }
    Ok(())
}

#[cfg(windows)]
fn replace_file_atomic(src: &Path, dst: &Path) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::Storage::FileSystem::{
        MoveFileExW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH,
    };

    let src_w: Vec<u16> = src.as_os_str().encode_wide().chain(Some(0)).collect();
    let dst_w: Vec<u16> = dst.as_os_str().encode_wide().chain(Some(0)).collect();
    // SAFETY: `src_w` and `dst_w` are NUL-terminated UTF-16 buffers alive for the duration of the call.
    unsafe {
        MoveFileExW(
            PCWSTR(src_w.as_ptr()),
            PCWSTR(dst_w.as_ptr()),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
    }
    .map_err(|err| format!("Atomic report replacement failed: {err}"))
}

#[cfg(not(windows))]
fn replace_file_atomic(src: &Path, dst: &Path) -> Result<(), String> {
    fs::rename(src, dst).map_err(|err| format!("Atomic report replacement failed: {err}"))
}

/// Canonical offline mode label when both `--pack` and `--session` are supplied (`tools/measure_reaction_latency.py::OFF_MODE`).
pub const REACTION_OFFLINE_MODE: &str = "offline";
/// Canonical smoke mode label when empty stages run (`tools/measure_reaction_latency.py::SMOKE_MODE`).
pub const REACTION_SMOKE_MODE: &str = "offline_smoke";
/// Maximum cycles permitted in one offline `--measure-reaction-latency` run.
pub const MAX_REACTION_RUNS: usize = 10_000;

/// Parsed CLI options for `maelstrom-runner --measure-reaction-latency ...`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReactionLatencyArgs {
    /// Optional live-injection window title label (recorded as metadata only; never touched offline).
    pub target: Option<String>,
    /// Number of measurement cycles (`1..=10_000`, default `5`).
    pub runs: usize,
    /// Optional explicit output JSONL receipt path.
    pub receipt: Option<PathBuf>,
    /// Optional pack directory or `pack.json` (must be paired with `session` for real offline replay).
    pub pack: Option<PathBuf>,
    /// Optional `session.json` path (must be paired with `pack` for real offline replay).
    pub session: Option<PathBuf>,
}

/// Strictly parses `maelstrom-runner --measure-reaction-latency ...` (`tools/measure_reaction_latency.py` parity).
pub fn parse_reaction_latency_args(args: &[String]) -> Result<ReactionLatencyArgs, String> {
    if args.first().map(String::as_str) != Some("--measure-reaction-latency") {
        return Err(String::from(
            "--measure-reaction-latency must be the first argument",
        ));
    }
    let mut target: Option<String> = None;
    let mut runs: Option<usize> = None;
    let mut receipt: Option<PathBuf> = None;
    let mut pack: Option<PathBuf> = None;
    let mut session: Option<PathBuf> = None;
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--target" => {
                if target.is_some() {
                    return Err(String::from("duplicate --target argument"));
                }
                let val = args
                    .get(i + 1)
                    .ok_or_else(|| String::from("--target requires a value"))?;
                target = Some(val.clone());
                i += 2;
            }
            "--runs" => {
                if runs.is_some() {
                    return Err(String::from("duplicate --runs argument"));
                }
                let val = args
                    .get(i + 1)
                    .ok_or_else(|| String::from("--runs requires an integer"))?;
                let parsed: usize = val.parse().map_err(|_| format!("invalid --runs '{val}'"))?;
                if parsed == 0 || parsed > MAX_REACTION_RUNS {
                    return Err(format!("--runs must be in 1..={MAX_REACTION_RUNS}"));
                }
                runs = Some(parsed);
                i += 2;
            }
            "--receipt" => {
                if receipt.is_some() {
                    return Err(String::from("duplicate --receipt argument"));
                }
                let val = args
                    .get(i + 1)
                    .ok_or_else(|| String::from("--receipt requires a path"))?;
                if val.trim().is_empty() {
                    return Err(String::from("--receipt path cannot be empty"));
                }
                receipt = Some(PathBuf::from(val));
                i += 2;
            }
            "--pack" => {
                if pack.is_some() {
                    return Err(String::from("duplicate --pack argument"));
                }
                let val = args
                    .get(i + 1)
                    .ok_or_else(|| String::from("--pack requires a path"))?;
                pack = Some(PathBuf::from(val));
                i += 2;
            }
            "--session" => {
                if session.is_some() {
                    return Err(String::from("duplicate --session argument"));
                }
                let val = args
                    .get(i + 1)
                    .ok_or_else(|| String::from("--session requires a path"))?;
                session = Some(PathBuf::from(val));
                i += 2;
            }
            other => {
                return Err(format!(
                    "unexpected argument '{other}' for --measure-reaction-latency"
                ));
            }
        }
    }
    Ok(ReactionLatencyArgs {
        target,
        runs: runs.unwrap_or(5),
        receipt,
        pack,
        session,
    })
}

fn round_3(val: f64) -> f64 {
    (val * 1_000.0).round() / 1_000.0
}

fn round_6(val: f64) -> f64 {
    (val * 1_000_000.0).round() / 1_000_000.0
}

/// Executes one four-stage reaction-latency cycle (`perception -> decision -> dispatch -> observe`)
/// over an injected monotonic seconds clock (`tools/measure_reaction_latency.py::run_cycle` parity).
pub fn run_reaction_cycle(
    clock_s: &mut dyn FnMut() -> f64,
    perception_fn: &mut dyn FnMut() -> Value,
    decision_fn: &mut dyn FnMut(&Value) -> Value,
    dispatch_fn: &mut dyn FnMut(&Value) -> Value,
    observe_fn: &mut dyn FnMut() -> Value,
) -> Map<String, Value> {
    let t_capture = clock_s();
    let frame = perception_fn();
    let t_perception = clock_s();
    let proposal = decision_fn(&frame);
    let t_decision = clock_s();
    let _ = dispatch_fn(&proposal);
    let t_dispatch = clock_s();
    let observed = observe_fn();
    let t_observed = clock_s();

    let mut out = Map::new();
    out.insert(
        String::from("t_capture_s"),
        serde_json::json!(round_6(t_capture)),
    );
    out.insert(
        String::from("perception_ms"),
        serde_json::json!(round_3((t_perception - t_capture).max(0.0) * 1_000.0)),
    );
    out.insert(
        String::from("decision_ms"),
        serde_json::json!(round_3((t_decision - t_perception).max(0.0) * 1_000.0)),
    );
    out.insert(
        String::from("dispatch_ms"),
        serde_json::json!(round_3((t_dispatch - t_decision).max(0.0) * 1_000.0)),
    );
    out.insert(
        String::from("observed_ms"),
        serde_json::json!(round_3((t_observed - t_dispatch).max(0.0) * 1_000.0)),
    );
    out.insert(
        String::from("response_gap_ms"),
        serde_json::json!(round_3((t_observed - t_perception).max(0.0) * 1_000.0)),
    );
    out.insert(
        String::from("total_ms"),
        serde_json::json!(round_3((t_observed - t_capture).max(0.0) * 1_000.0)),
    );
    out.insert(String::from("observed"), observed);
    out
}

/// Computes `n`, `mean_ms`, `p50_ms`, `p95_ms`, `p99_ms`, and `worst_ms` over non-empty latencies
/// (`tools/measure_reaction_latency.py::p_stats` parity).
pub fn reaction_p_stats(vals: &[f64]) -> Value {
    if vals.is_empty() {
        return serde_json::json!({
            "n": 0,
            "mean_ms": 0.0,
            "p50_ms": 0.0,
            "p95_ms": 0.0,
            "p99_ms": 0.0,
            "worst_ms": 0.0,
        });
    }
    let mut sorted = vals.to_vec();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let n = sorted.len();
    let pct = |p: f64| -> f64 {
        let idx = (((n - 1) as f64) * p) as usize;
        round_3(sorted[idx.min(n - 1)])
    };
    let sum: f64 = sorted.iter().sum();
    serde_json::json!({
        "n": n,
        "mean_ms": round_3(sum / (n as f64)),
        "p50_ms": pct(0.50),
        "p95_ms": pct(0.95),
        "p99_ms": pct(0.99),
        "worst_ms": round_3(sorted[n - 1]),
    })
}

/// Runs `cfg.runs` reaction-latency cycles (real offline pack+session replay when both `--pack` and
/// `--session` are supplied, else honest `offline_smoke`), writes JSONL receipts, and returns
/// `(summary_json, optional_stderr_warning)`.
pub fn measure_reaction_latency(
    cfg: &ReactionLatencyArgs,
    default_stamp: &str,
    clock_s: &mut dyn FnMut() -> f64,
) -> Result<(Value, Option<String>), String> {
    let out_path = cfg.receipt.clone().unwrap_or_else(|| {
        PathBuf::from(format!("receipts/reaction-latency-{default_stamp}.jsonl"))
    });
    if let (Some(ref pack), Some(ref out_can)) = (
        cfg.pack.as_ref().and_then(|p| fs::canonicalize(p).ok()),
        fs::canonicalize(&out_path).ok(),
    ) {
        if pack == out_can {
            return Err(String::from("--receipt must not overwrite --pack"));
        }
    }
    if let (Some(ref sess), Some(ref out_can)) = (
        cfg.session.as_ref().and_then(|p| fs::canonicalize(p).ok()),
        fs::canonicalize(&out_path).ok(),
    ) {
        if sess == out_can {
            return Err(String::from("--receipt must not overwrite --session"));
        }
    }

    let mut warning = None;
    let eval_report = match (&cfg.pack, &cfg.session) {
        (Some(pack_dir), Some(session_path)) => {
            Some(evaluate_game_pack(pack_dir, session_path, None)?)
        }
        (None, None) => None,
        _ => {
            warning = Some(String::from(
                "WARN: --pack and --session must be given together; running the smoke path.",
            ));
            None
        }
    };

    let target_val = match cfg.target {
        Some(ref t) => Value::String(t.clone()),
        None => Value::Null,
    };
    let mut receipts: Vec<Map<String, Value>> = Vec::with_capacity(cfg.runs);
    let mode = if let Some(ref rep) = eval_report {
        let obs_count = rep.get("observations").and_then(Value::as_u64).unwrap_or(0) as usize;
        let mode_str = rep
            .get("mode")
            .and_then(Value::as_str)
            .unwrap_or("offline_replay_read_only")
            .to_string();
        let unmatched = rep
            .get("unmatched_observations")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let first_example: Vec<Value> = rep
            .get("proposal_examples")
            .and_then(Value::as_array)
            .map(|arr| arr.iter().take(1).cloned().collect())
            .unwrap_or_default();

        for _ in 0..cfg.runs {
            let mut perception = || {
                let mut facts = Map::new();
                for idx in 0..obs_count {
                    facts.insert(format!("obs_{idx:04}"), Value::String(mode_str.clone()));
                }
                serde_json::json!({ "source": mode_str, "facts": facts })
            };
            let mut decision = |_frame: &Value| {
                serde_json::json!({
                    "pipeline": "offline_game_pack::evaluate_game_pack",
                    "proposals": first_example,
                })
            };
            let mut dispatch = |_proposal: &Value| {
                serde_json::json!({
                    "sent": false,
                    "reason": "offline: offline tools have no dispatch surface",
                })
            };
            let mut observe = || {
                serde_json::json!({
                    "source": mode_str,
                    "observations": obs_count,
                    "unmatched_observations": unmatched,
                })
            };
            let mut r = run_reaction_cycle(
                clock_s,
                &mut perception,
                &mut decision,
                &mut dispatch,
                &mut observe,
            );
            r.insert(
                String::from("mode"),
                Value::String(String::from(REACTION_OFFLINE_MODE)),
            );
            r.insert(
                String::from("pipeline"),
                Value::String(String::from("offline_replay_read_only")),
            );
            r.insert(String::from("target_requested"), target_val.clone());
            receipts.push(r);
        }
        REACTION_OFFLINE_MODE
    } else {
        for _ in 0..cfg.runs {
            let mut perception = || serde_json::json!({});
            let mut decision = |_frame: &Value| Value::Null;
            let mut dispatch = |_proposal: &Value| Value::Null;
            let mut observe = || serde_json::json!({ "status": "offline-smoke" });
            let mut r = run_reaction_cycle(
                clock_s,
                &mut perception,
                &mut decision,
                &mut dispatch,
                &mut observe,
            );
            r.insert(
                String::from("mode"),
                Value::String(String::from(REACTION_SMOKE_MODE)),
            );
            r.insert(String::from("target_requested"), target_val.clone());
            receipts.push(r);
        }
        REACTION_SMOKE_MODE
    };

    let parent = parent_dir(&out_path);
    fs::create_dir_all(parent)
        .map_err(|e| format!("create receipt directory '{}': {e}", parent.display()))?;
    let mut jsonl = String::new();
    for rec in &receipts {
        let line = serde_json::to_string(&Value::Object(rec.clone()))
            .map_err(|e| format!("serialize receipt: {e}"))?;
        jsonl.push_str(&line);
        jsonl.push('\n');
    }
    fs::write(&out_path, jsonl.as_bytes())
        .map_err(|e| format!("write receipts '{}': {e}", out_path.display()))?;

    let metric_keys = [
        "perception_ms",
        "decision_ms",
        "dispatch_ms",
        "observed_ms",
        "response_gap_ms",
        "total_ms",
    ];
    let mut stats = Map::new();
    for key in metric_keys {
        let vals: Vec<f64> = receipts
            .iter()
            .filter_map(|r| r.get(key).and_then(Value::as_f64))
            .collect();
        stats.insert(String::from(key), reaction_p_stats(&vals));
    }

    let mut summary = Map::new();
    summary.insert(String::from("runs"), Value::from(cfg.runs));
    summary.insert(String::from("mode"), Value::String(String::from(mode)));
    summary.insert(
        String::from("receipt"),
        Value::String(operator_path(&out_path)),
    );
    summary.insert(String::from("stats"), Value::Object(stats));
    if eval_report.is_some() {
        summary.insert(
            String::from("pipeline"),
            Value::String(String::from("offline_replay_read_only")),
        );
    }
    Ok((Value::Object(summary), warning))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    fn repo_root() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
    }

    fn temp_dir(label: &str) -> PathBuf {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "maelstrom_offline_pack_{label}_{}_{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn dodge_report(dir: &Path, name: &str, pack_id: &str, hash: &str) -> PathBuf {
        let frame = dir.join("f.bin");
        fs::write(&frame, b"frame").unwrap();
        let sha = if hash.is_empty() {
            sha256_hex(b"frame")
        } else {
            hash.to_string()
        };
        let report = serde_json::json!({
            "schema_version": 1, "mode": "bounded_dodge_test", "run_id": name,
            "pack": {"Id": pack_id, "Version": "1", "Sha256": "ab"},
            "action_count": 1,
            "actions": [{"outcome": "movement-observed", "receipt": "dispatched",
                "source_capture_ms": 1, "down_ms": 2, "up_ms": 3, "after_capture_ms": 4,
                "before_file": "f.bin", "before_sha256": sha,
                "after_file": "f.bin", "after_sha256": sha}]
        });
        let path = dir.join(name);
        fs::write(&path, serde_json::to_vec(&report).unwrap()).unwrap();
        path
    }

    #[test]
    fn native_runs_must_match_the_saved_engine_response() {
        let tmp = temp_dir("cmp_native");
        fs::create_dir_all(tmp.join("channel")).unwrap();
        // Writes one response and a one-action report that claims `outcome` for it.
        let run = |moved_to: f64, visible: bool, outcome: &str, score: i64| {
            let response = serde_json::json!({
                "kind": "action-result", "id": "r1", "action": "move-right",
                "visible": visible, "before": [10, 10], "player": [moved_to, 10], "score": 3
            });
            let raw = serde_json::to_vec(&response).unwrap();
            fs::write(tmp.join("channel/response-0001.json"), &raw).unwrap();
            let report = serde_json::json!({
                "schema_version": 1, "mode": "godot-native-test", "run_id": "n",
                "pack": {"Id": "p", "Version": "1", "Sha256": "ab"},
                "action_count": 1,
                "actions": [{"outcome": outcome, "input_status": "acknowledged",
                    "evidence": "channel/response-0001.json", "evidence_sha256": sha256_hex(&raw),
                    "request_id": "r1", "action": "move-right", "visible": visible, "score": score}]
            });
            let path = tmp.join("run.json");
            fs::write(&path, serde_json::to_vec(&report).unwrap()).unwrap();
            compare_dodge_runs(&path, &path)
        };
        for (moved_to, visible, outcome) in [
            (14.0, true, "movement-observed"),
            (13.9, true, "movement-not-observed"),
            (40.0, false, "unknown"),
        ] {
            let report = run(moved_to, visible, outcome, 3).unwrap();
            assert_eq!(report["first"]["outcomes"][outcome], 1);
        }
        for claimed in [
            run(13.9, true, "movement-observed", 3),
            run(40.0, false, "movement-observed", 3),
            run(14.0, true, "movement-observed", 4),
        ] {
            assert!(claimed
                .unwrap_err()
                .contains("does not match engine evidence"));
        }
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn compare_dodge_runs_accepts_matching_runs_and_fails_closed() {
        let tmp = temp_dir("cmp_runs");
        let a = dodge_report(&tmp, "a.json", "p", "");
        let b = dodge_report(&tmp, "b.json", "p", "");
        let rep = compare_dodge_runs(&a, &b).unwrap();
        assert_eq!(rep["mode"], "dodge_run_comparison");
        assert_eq!(rep["first"]["outcomes"]["movement-observed"], 1);

        let other = dodge_report(&tmp, "c.json", "q", "");
        assert!(compare_dodge_runs(&a, &other)
            .unwrap_err()
            .contains("same pack"));

        let bad = dodge_report(&tmp, "d.json", "p", &"0".repeat(64));
        assert!(compare_dodge_runs(&a, &bad)
            .unwrap_err()
            .contains("hash does not match"));

        let not_report = tmp.join("e.json");
        fs::write(&not_report, b"{}").unwrap();
        assert!(compare_dodge_runs(&a, &not_report).is_err());

        let parsed = parse_game_pack_args(&[
            "--game-pack".into(),
            "compare-runs".into(),
            "x".into(),
            "y".into(),
        ])
        .unwrap();
        assert!(matches!(parsed, GamePackCliCommand::CompareRuns { .. }));
        assert!(
            parse_game_pack_args(&["--game-pack".into(), "compare-runs".into(), "x".into(),])
                .is_err()
        );
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn operator_paths_drop_the_extended_prefix() {
        for (resolved, shown) in [
            (r"\\?\C:\packs\p\0.1.0", r"C:\packs\p\0.1.0"),
            (r"\\?\UNC\server\share\p", r"\\server\share\p"),
            ("packs/p", "packs/p"),
        ] {
            assert_eq!(operator_path(Path::new(resolved)), shown);
        }
    }

    #[test]
    fn pack_authoring_flow_guide_footers_and_strict_args() {
        let guide = format_authoring_guide();
        assert_eq!(guide.lines().count(), 10);
        assert!(guide.contains("8. Live qualification"));
        assert!(guide.contains("never automatic"));
        assert!(authoring_check_footer(true).contains("Offline gates passed"));
        assert!(authoring_check_footer(false).contains("no live step is implied"));

        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        assert_eq!(
            parse_pack_authoring_flow_args(&s(&["--pack-authoring-flow", "guide"])).unwrap(),
            PackAuthoringFlowCommand::Guide
        );
        assert!(
            parse_pack_authoring_flow_args(&s(&["--pack-authoring-flow", "guide", "x"])).is_err()
        );
        assert!(parse_pack_authoring_flow_args(&s(&["--pack-authoring-flow"])).is_err());
        assert!(parse_pack_authoring_flow_args(&s(&["--pack-authoring-flow", "bogus"])).is_err());
        assert!(
            parse_pack_authoring_flow_args(&s(&["x", "--pack-authoring-flow", "guide"])).is_err()
        );
        let new =
            parse_pack_authoring_flow_args(&s(&["--pack-authoring-flow", "new", "p", "T", "g"]))
                .unwrap();
        assert_eq!(
            new,
            PackAuthoringFlowCommand::New {
                pack_id: "p".into(),
                title: "T".into(),
                game_id: "g".into(),
                library: PathBuf::from(DEFAULT_AUTHORING_LIBRARY),
            }
        );
        assert!(parse_pack_authoring_flow_args(&s(&[
            "--pack-authoring-flow",
            "check",
            "d",
            "--bogus"
        ]))
        .is_err());
        assert!(matches!(
            parse_pack_authoring_flow_args(&s(&[
                "--pack-authoring-flow",
                "check",
                "d",
                "--expect",
                "e.json"
            ]))
            .unwrap(),
            PackAuthoringFlowCommand::Check {
                expect: Some(_),
                ..
            }
        ));
    }

    #[test]
    fn gate_session_discovery_matches_json_extension_case_insensitively() {
        let tmp = temp_dir("gate_case");
        let pack_dir = tmp.join("pack");
        fs::create_dir_all(pack_dir.join("sessions")).unwrap();
        fs::copy(
            repo_root().join("tools/fixtures/game_packs/pet-dance/pack.json"),
            pack_dir.join("pack.json"),
        )
        .unwrap();
        // Only an upper-case extension: must be discovered (and rejected as invalid), not
        // reported as "no session found".
        fs::write(pack_dir.join("sessions").join("A.JSON"), b"{}").unwrap();
        let report = check_core_pack_contract_gates(&pack_dir, None);
        let g3 = report
            .stages
            .iter()
            .find(|s| s.name == "G3_recorded_replay")
            .unwrap();
        assert_eq!(g3.passed, Some(false), "got: {}", g3.note);
        assert!(g3.note.contains("replay rejected"), "got: {}", g3.note);

        // Byte order would take `B.json` first; the case-blind order takes `a.json`. Only
        // `B.json` is a non-object, so the rejection reason says which one was read.
        fs::remove_file(pack_dir.join("sessions").join("A.JSON")).unwrap();
        fs::write(pack_dir.join("sessions").join("a.json"), b"{}").unwrap();
        fs::write(pack_dir.join("sessions").join("B.json"), b"[]").unwrap();
        let report = check_core_pack_contract_gates(&pack_dir, None);
        let g3 = report
            .stages
            .iter()
            .find(|s| s.name == "G3_recorded_replay")
            .unwrap();
        assert!(g3.note.contains("schema_version"), "got: {}", g3.note);
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn strict_json_rejects_duplicate_keys_and_nonfinite_numbers() {
        let dup = br#"{"a": 1, "a": 2}"#;
        let err = decode_strict_json(dup).unwrap_err();
        assert!(err.contains("Duplicate JSON field: a"), "got: {err}");

        let nested_dup = br#"{"outer": {"k": 1, "k": 2}}"#;
        assert!(decode_strict_json(nested_dup)
            .unwrap_err()
            .contains("Duplicate JSON field: k"));

        assert!(decode_strict_json(br#"{"n": NaN}"#).is_err());
        assert!(decode_strict_json(br#"{"n": Infinity}"#).is_err());
    }

    #[test]
    fn cli_arg_parser_enforces_strict_arguments_across_all_subcommands() {
        let err = parse_game_pack_args(&["lead".into(), "--game-pack".into(), "create".into()])
            .unwrap_err();
        assert!(err.contains("first argument"));

        let err = parse_game_pack_args(&[
            "--game-pack".into(),
            "evaluate".into(),
            "p".into(),
            "s".into(),
            "--report".into(),
            "r".into(),
            "--bogus".into(),
        ])
        .unwrap_err();
        assert!(err.contains("unexpected option"));

        let err = parse_game_pack_args(&[
            "--game-pack".into(),
            "check-gates".into(),
            "dir".into(),
            "--expect".into(),
        ])
        .unwrap_err();
        assert!(err.contains("--expect requires a value"));

        let parsed = parse_game_pack_args(&[
            "--game-pack".into(),
            "create".into(),
            "demo".into(),
            "Demo".into(),
            "w101".into(),
            "--library".into(),
            "lib".into(),
        ])
        .unwrap();
        assert_eq!(
            parsed,
            GamePackCliCommand::Create {
                pack_id: "demo".into(),
                title: "Demo".into(),
                game_id: "w101".into(),
                library: PathBuf::from("lib"),
            }
        );
    }

    #[test]
    fn validates_all_checked_in_game_pack_fixtures_and_evaluates_expectations() {
        let fixtures_root = repo_root().join("tools/fixtures/game_packs");
        let session = fixtures_root.join("session.json");
        let mut validated = 0usize;

        for entry in fs::read_dir(&fixtures_root).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() && path.join("pack.json").is_file() {
                let (pack, hash, _) = load_pack_with_hash(&path).unwrap();
                assert_eq!(hash.len(), 64);
                assert!(pack["pack_id"].is_string());
                validated += 1;
            }
        }
        assert!(
            validated >= 20,
            "expected >= 20 fixture packs, found {validated}"
        );

        // Pet Dance expected evaluation passes
        let pet_dance = fixtures_root.join("pet-dance");
        let report =
            evaluate_game_pack(&pet_dance, &session, Some(&pet_dance.join("expected.json")))
                .unwrap();
        assert_eq!(report["expectations"]["passed"], Value::Bool(true));
        assert_eq!(report["dispatches"], Value::Number(Number::from(0)));

        // Potion Motion expected evaluation passes
        let potion = fixtures_root.join("potion-motion");
        let report_pm =
            evaluate_game_pack(&potion, &session, Some(&potion.join("expected.json"))).unwrap();
        assert_eq!(report_pm["expectations"]["passed"], Value::Bool(true));
    }

    #[test]
    fn save_pack_enforces_immutability_and_evaluate_refuses_input_overwrite() {
        let tmp = temp_dir("immut");
        let lib = tmp.join("lib");
        let pack = new_pack("sample-pack", "Sample Pack", "wizard101").unwrap();
        let saved = save_pack(&pack, &lib, None).unwrap();
        assert!(saved.join("pack.json").is_file());

        // Second save of same version fails closed
        let err = save_pack(&pack, &lib, None).unwrap_err();
        assert!(err.contains("already exists"), "got: {err}");

        // Reserved device ID fails closed
        assert!(new_pack("con", "Bad", "w101").is_err());

        // Refuses overwriting an input file
        let session = repo_root().join("tools/fixtures/game_packs/session.json");
        let report = evaluate_game_pack(&saved, &session, None).unwrap();
        let err = write_evaluation_report_checked(
            &saved,
            &session,
            None,
            &saved.join("pack.json"),
            &report,
        )
        .unwrap_err();
        assert!(err.contains("must differ from input files"), "got: {err}");

        let out = tmp.join("report.json");
        write_evaluation_report_checked(&saved, &session, None, &out, &report).unwrap();
        assert!(out.is_file());

        // Contract gates fail closed when --expect is given without a session
        let gates = check_core_pack_contract_gates(
            &saved,
            Some(&repo_root().join("tools/fixtures/game_packs/pet-dance/expected.json")),
        );
        assert!(!gates.passed());
        assert_eq!(gates.stages[0].passed, Some(true));
        assert_eq!(gates.stages[2].passed, Some(false));

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn state_mask_rectangle_cannot_wrap_past_its_bounds() {
        let (pack, _, _) =
            load_pack_with_hash(&repo_root().join("tools/fixtures/game_packs/dodge-context"))
                .unwrap();
        let context = &pack["context"];
        validate_context(context).unwrap();

        // Each pair overflows `origin + extent`, which must not read as inside the frame.
        for (origin, extent) in [("x", "width"), ("y", "height")] {
            for (first, second) in [(i64::MAX, 1), (1, i64::MAX)] {
                let mut hostile = context.clone();
                hostile["state_masks"][origin] = Value::from(first);
                hostile["state_masks"][extent] = Value::from(second);
                let err = validate_context(&hostile).unwrap_err();
                assert!(err.contains("exceed their bounds"), "got: {err}");
            }
        }
    }

    #[test]
    fn mismatched_expectations_fail_and_compare_reports_each_difference() {
        let tmp = temp_dir("compare");
        let fixtures_root = repo_root().join("tools/fixtures/game_packs");
        let session = fixtures_root.join("session.json");
        let pet_dance = fixtures_root.join("pet-dance");

        let wanted = tmp.join("expected.json");
        fs::write(&wanted, b"[]").unwrap();
        let report = evaluate_game_pack(&pet_dance, &session, Some(&wanted)).unwrap();
        assert_eq!(report["expectations"]["passed"], Value::Bool(false));

        let (mut silent, _, _) = load_pack_with_hash(&pet_dance).unwrap();
        silent["skills"] = Value::Array(Vec::new());
        let silent_path = tmp.join("pack.json");
        fs::write(&silent_path, serde_json::to_vec(&silent).unwrap()).unwrap();

        let same = compare_pack_versions(&pet_dance, &pet_dance, &session).unwrap();
        assert_eq!(same["different"], Value::from(0));
        assert_eq!(same["unchanged"], same["observations"]);

        let changed = compare_pack_versions(&pet_dance, &silent_path, &session).unwrap();
        let different = changed["different"].as_u64().unwrap();
        assert!(different > 0);
        assert_eq!(
            different + changed["unchanged"].as_u64().unwrap(),
            changed["observations"].as_u64().unwrap()
        );
        assert_eq!(changed["dispatches"], Value::from(0));

        let summary = format_session_replay_summary(&session, Some(&pet_dance), true).unwrap();
        assert!(summary.contains("no desktop input was sent"));
        assert!(summary.contains("SIMULATED sequence="), "got: {summary}");

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn reaction_latency_follows_injected_clock_smoke_and_real_offline_pipeline() {
        // 1. Exact injected-clock deltas matching test_measure_reaction_latency.py::test_deltas_follow_the_injected_clock.
        let mut ticks = [10.0, 10.001, 10.003, 10.006, 10.010].into_iter();
        let mut clock = || ticks.next().unwrap_or(10.010);
        let rec = run_reaction_cycle(
            &mut clock,
            &mut || serde_json::json!({"frame": 1}),
            &mut |_| serde_json::json!("go"),
            &mut |_| Value::Null,
            &mut || serde_json::json!({"status": "x"}),
        );
        assert_eq!(rec["perception_ms"], 1.0);
        assert_eq!(rec["decision_ms"], 2.0);
        assert_eq!(rec["dispatch_ms"], 3.0);
        assert_eq!(rec["observed_ms"], 4.0);
        assert_eq!(rec["response_gap_ms"], 9.0);
        assert_eq!(rec["total_ms"], 10.0);
        assert_eq!(rec["observed"], serde_json::json!({"status": "x"}));

        // 2. Percentiles and single-value p_stats.
        let p5 = reaction_p_stats(&[5.0, 1.0, 3.0, 2.0, 4.0]);
        assert_eq!(
            (
                p5["n"].as_u64(),
                p5["mean_ms"].as_f64(),
                p5["p50_ms"].as_f64(),
                p5["worst_ms"].as_f64()
            ),
            (Some(5), Some(3.0), Some(3.0), Some(5.0))
        );
        let p1 = reaction_p_stats(&[7.5]);
        assert_eq!(
            (
                p1["n"].as_u64(),
                p1["p50_ms"].as_f64(),
                p1["p99_ms"].as_f64(),
                p1["worst_ms"].as_f64()
            ),
            (Some(1), Some(7.5), Some(7.5), Some(7.5))
        );

        // 3. Smoke mode and lone --pack warning fallback.
        let tmp = temp_dir("reaction_lat");
        let smoke_out = tmp.join("smoke.jsonl");
        let mut monotonic = 0.0f64;
        let mut step_clock = || {
            monotonic += 0.0005;
            monotonic
        };
        let smoke_cfg = parse_reaction_latency_args(&[
            String::from("--measure-reaction-latency"),
            String::from("--target"),
            String::from("Some Window"),
            String::from("--runs"),
            String::from("3"),
            String::from("--pack"),
            tmp.display().to_string(),
            String::from("--receipt"),
            smoke_out.display().to_string(),
        ])
        .expect("parse smoke");
        let (smoke_sum, warn) =
            measure_reaction_latency(&smoke_cfg, "20261206-000000", &mut step_clock)
                .expect("smoke run");
        assert!(warn
            .as_deref()
            .unwrap_or("")
            .contains("must be given together"));
        assert_eq!(smoke_sum["mode"], REACTION_SMOKE_MODE);
        let smoke_lines: Vec<Value> = fs::read_to_string(&smoke_out)
            .expect("read smoke")
            .lines()
            .map(|l| serde_json::from_str(l).expect("json line"))
            .collect();
        assert_eq!(smoke_lines.len(), 3);
        assert!(smoke_lines
            .iter()
            .all(|l| l["mode"] == REACTION_SMOKE_MODE && l["target_requested"] == "Some Window"));

        // 4. Real offline pipeline against potion-motion + session.json.
        let fixtures = repo_root().join("tools/fixtures/game_packs");
        let real_out = tmp.join("nested/real.jsonl");
        let real_cfg = parse_reaction_latency_args(&[
            String::from("--measure-reaction-latency"),
            String::from("--pack"),
            fixtures.join("potion-motion").display().to_string(),
            String::from("--session"),
            fixtures.join("session.json").display().to_string(),
            String::from("--runs"),
            String::from("2"),
            String::from("--receipt"),
            real_out.display().to_string(),
        ])
        .expect("parse real");
        let (real_sum, real_warn) =
            measure_reaction_latency(&real_cfg, "20261206-000000", &mut step_clock)
                .expect("real run");
        assert!(real_warn.is_none());
        assert_eq!(real_sum["mode"], REACTION_OFFLINE_MODE);
        assert_eq!(real_sum["pipeline"], "offline_replay_read_only");
        let real_lines: Vec<Value> = fs::read_to_string(&real_out)
            .expect("read real")
            .lines()
            .map(|l| serde_json::from_str(l).expect("json line"))
            .collect();
        assert_eq!(real_lines.len(), 2);
        assert!(real_lines.iter().all(|l| {
            l["mode"] == REACTION_OFFLINE_MODE
                && l["observed"]["observations"].as_u64().unwrap_or(0) > 0
        }));

        let _ = fs::remove_dir_all(&tmp);
    }
}
