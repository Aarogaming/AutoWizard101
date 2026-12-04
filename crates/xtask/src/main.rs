#![forbid(unsafe_code)]
//! `xtask`: Pure-Rust repository verification & governance CLI (`PROP-RUST-ECOSYSTEM-01`, Phase O4.1).
//!
//! Owns offline parity verification matching `tools/check_glassbox.py`,
//! `tools/check_project_board.py`, `tools/check_ffi_abi.py`, `tools/adapter_manifest.py`,
//! and `tools/replay_scorecard.py` without invoking Python.
//!
//! Subcommands:
//! - `cargo xtask verify-packs`: Validates `games/*/manifest.json`, `build-specs.json`, and `hud-calib.json`.
//! - `cargo xtask verify-board`: Validates `docs/coordination/workstreams.json` and `claims.json`.
//! - `cargo xtask verify-ffi-abi`: Verifies `MaelstromRustBridge.cs` `[DllImport]` parity with `crates/maelstrom-ffi/src/lib.rs`.
//! - `cargo xtask scorecard`: Evaluates `tools/fixtures/replay_scorecard_baseline.json`.
//! - `cargo xtask verify-glassbox`: Scans all workspace Rust sources against `tools/glassbox_baseline.json`
//!   (zero stubs, unwrap/expect ratchet, undocumented `unsafe` ratchet, ambient authority ratchet).
//! - `cargo xtask verify-docs`: Documentation ratchet against `crates/xtask/doc_baseline.json`.
//! - `cargo xtask update-doc-baseline [root]`: Lowers that baseline; never raises it.
//! - `cargo xtask check`: Runs all six checks.

mod doc_ratchet;

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};

use maelstrom_core::adapter_manifest::AdapterManifest;
use maelstrom_core::replay_scorecard::{
    score_replay_report_json, ReplayGateStatus, ReplayScorecardThresholds,
};
use maelstrom_core::universal_goal::BuildSpec;

/// Summary metrics produced by pure-Rust GlassBox scanning across workspace crates.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GlassBoxCrateMetrics {
    pub unwrap_expect: usize,
    pub undocumented_unsafe: usize,
    pub ambient_authority: usize,
}

/// Workspace-wide GlassBox scan report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GlassBoxWorkspaceReport {
    pub crate_count: usize,
    pub total_unwrap_expect: usize,
    pub total_undocumented_unsafe: usize,
    pub total_ambient_authority: usize,
    pub per_crate: BTreeMap<String, GlassBoxCrateMetrics>,
}

fn repo_root() -> Result<PathBuf, String> {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    manifest
        .parent()
        .and_then(|p| p.parent())
        .map(Path::to_path_buf)
        .ok_or_else(|| String::from("cannot resolve repo root from CARGO_MANIFEST_DIR"))
}

pub fn verify_packs(root: &Path) -> Result<usize, String> {
    let games_dir = root.join("games");
    let entries =
        fs::read_dir(&games_dir).map_err(|e| format!("read {}: {e}", games_dir.display()))?;
    let mut verified_workspaces = 0usize;

    for entry in entries {
        let entry = entry.map_err(|e| format!("dir entry: {e}"))?;
        let ws = entry.path();
        if !ws.is_dir() {
            continue;
        }
        let slug = ws
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| String::from("non-utf8 workspace dir"))?;
        let manifest_path = ws.join("manifest.json");
        if !manifest_path.exists() {
            continue;
        }
        let manifest_raw = fs::read_to_string(&manifest_path)
            .map_err(|e| format!("read {}: {e}", manifest_path.display()))?;
        let manifest = AdapterManifest::from_json(&manifest_raw)
            .map_err(|e| format!("manifest '{slug}' invalid: {e:?}"))?;

        let mut bound_set: BTreeSet<String> = manifest
            .requires_functions
            .keys()
            .chain(manifest.provides_data.keys())
            .cloned()
            .collect();
        bound_set.extend(manifest.skeleton_slots.keys().cloned());
        let bound_caps: Vec<String> = bound_set.into_iter().collect();

        let specs_path = ws.join("build-specs.json");
        if specs_path.exists() {
            let specs_raw = fs::read_to_string(&specs_path)
                .map_err(|e| format!("read {}: {e}", specs_path.display()))?;
            let specs: Vec<BuildSpec> = serde_json::from_str(&specs_raw)
                .map_err(|e| format!("parse {}: {e}", specs_path.display()))?;
            for spec in &specs {
                let rep = spec.validate(&bound_caps);
                if !rep.ok {
                    return Err(format!(
                        "games/{slug}/build-specs.json '{}' invalid: {}",
                        spec.spec_id,
                        rep.errors.join("; ")
                    ));
                }
            }
        }

        let hud_calib_path = ws.join("hud-calib.json");
        if hud_calib_path.exists() {
            let calib_raw = fs::read_to_string(&hud_calib_path)
                .map_err(|e| format!("read {}: {e}", hud_calib_path.display()))?;
            let calib_val: serde_json::Value = serde_json::from_str(&calib_raw)
                .map_err(|e| format!("parse {}: {e}", hud_calib_path.display()))?;
            let Some(hud_obj) = calib_val.get("hud").and_then(|v| v.as_object()) else {
                return Err(format!(
                    "games/{slug}/hud-calib.json missing 'hud' object map"
                ));
            };
            if hud_obj.is_empty() {
                return Err(format!(
                    "games/{slug}/hud-calib.json has empty 'hud' object map"
                ));
            }
        }
        verified_workspaces += 1;
    }

    if verified_workspaces == 0 {
        return Err(String::from("no game packs verified under games/"));
    }
    Ok(verified_workspaces)
}

pub fn verify_board(root: &Path) -> Result<usize, String> {
    let board_path = root
        .join("docs")
        .join("coordination")
        .join("workstreams.json");
    let raw = fs::read_to_string(&board_path)
        .map_err(|e| format!("read {}: {e}", board_path.display()))?;
    let val: serde_json::Value =
        serde_json::from_str(&raw).map_err(|e| format!("parse workstreams.json: {e}"))?;

    let vocab: BTreeSet<&str> = val
        .get("status_vocabulary")
        .and_then(|v| v.as_array())
        .ok_or_else(|| String::from("workstreams.json missing status_vocabulary"))?
        .iter()
        .filter_map(|v| v.as_str())
        .collect();

    let workstreams = val
        .get("workstreams")
        .and_then(|v| v.as_array())
        .ok_or_else(|| String::from("workstreams.json missing workstreams array"))?;

    let mut seen_ids = BTreeSet::new();
    for ws in workstreams {
        let id = ws
            .get("id")
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty())
            .ok_or_else(|| String::from("workstream missing non-empty id"))?;
        if !seen_ids.insert(id.to_string()) {
            return Err(format!("duplicate workstream id '{id}'"));
        }
        let status = ws
            .get("status")
            .and_then(|v| v.as_str())
            .ok_or_else(|| format!("workstream '{id}' missing status"))?;
        if !vocab.contains(status) {
            return Err(format!("workstream '{id}' has unknown status '{status}'"));
        }
    }

    // Validate claims.json when present: unique task_ids, valid workstream_ids, and
    // non-empty release_note on released claims.
    let claims_path = root.join("docs").join("coordination").join("claims.json");
    if claims_path.exists() {
        let claims_raw = fs::read_to_string(&claims_path)
            .map_err(|e| format!("read {}: {e}", claims_path.display()))?;
        let claims_val: serde_json::Value =
            serde_json::from_str(&claims_raw).map_err(|e| format!("parse claims.json: {e}"))?;
        let claims = claims_val
            .get("claims")
            .and_then(|v| v.as_array())
            .ok_or_else(|| String::from("claims.json missing claims array"))?;
        let mut seen_tasks = BTreeSet::new();
        for claim in claims {
            let task_id = claim
                .get("task_id")
                .and_then(|v| v.as_str())
                .filter(|s| !s.trim().is_empty())
                .ok_or_else(|| String::from("claim missing non-empty task_id"))?;
            if !seen_tasks.insert(task_id.to_string()) {
                return Err(format!("duplicate claim task_id '{task_id}'"));
            }
            let ws_id = claim
                .get("workstream_id")
                .and_then(|v| v.as_str())
                .ok_or_else(|| format!("claim '{task_id}' missing workstream_id"))?;
            if !seen_ids.contains(ws_id) {
                return Err(format!(
                    "claim '{task_id}' references unknown workstream_id '{ws_id}'"
                ));
            }
            let state = claim
                .get("state")
                .and_then(|v| v.as_str())
                .ok_or_else(|| format!("claim '{task_id}' missing state"))?;
            if state == "released" {
                let note = claim
                    .get("release_note")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                if note.trim().is_empty() {
                    return Err(format!(
                        "released claim '{task_id}' missing non-empty release_note"
                    ));
                }
            }
        }
    }
    Ok(seen_ids.len())
}

pub fn verify_ffi_abi(root: &Path) -> Result<usize, String> {
    let cs_path = root
        .join("ProjectMaelstrom")
        .join("ProjectMaelstrom")
        .join("Utilities")
        .join("MaelstromRustBridge.cs");
    let ffi_path = root
        .join("crates")
        .join("maelstrom-ffi")
        .join("src")
        .join("lib.rs");
    if !cs_path.exists() {
        return Ok(0);
    }

    let cs_raw =
        fs::read_to_string(&cs_path).map_err(|e| format!("read {}: {e}", cs_path.display()))?;
    let ffi_raw =
        fs::read_to_string(&ffi_path).map_err(|e| format!("read {}: {e}", ffi_path.display()))?;

    let mut exports = BTreeSet::new();
    for line in ffi_raw.lines() {
        if let Some(idx) = line.find("extern \"C\" fn ") {
            let rest = &line[idx + "extern \"C\" fn ".len()..];
            if let Some(end) = rest.find('(') {
                let sym = rest[..end].trim();
                if !sym.is_empty() {
                    exports.insert(sym.to_string());
                }
            }
        }
    }

    let mut checked = 0usize;
    let lines: Vec<&str> = cs_raw.lines().collect();
    for (i, line) in lines.iter().enumerate() {
        if line.contains("[DllImport(") {
            for candidate in lines.iter().skip(i + 1).take(6) {
                if candidate.contains("static extern ") {
                    if let Some(paren) = candidate.find('(') {
                        let before = candidate[..paren].trim();
                        if let Some(sym) = before.split_whitespace().last() {
                            checked += 1;
                            if !exports.contains(sym) {
                                return Err(format!(
                                    "FFI ABI parity failed: C# DllImport '{sym}' missing in crates/maelstrom-ffi/src/lib.rs"
                                ));
                            }
                        }
                    }
                    break;
                }
            }
        }
    }
    Ok(checked)
}

pub fn verify_scorecard(root: &Path) -> Result<usize, String> {
    let fixture = root
        .join("tools")
        .join("fixtures")
        .join("replay_scorecard_baseline.json");
    let raw =
        fs::read_to_string(&fixture).map_err(|e| format!("read {}: {e}", fixture.display()))?;
    let res = score_replay_report_json(&raw, ReplayScorecardThresholds::default())?;
    if res.status != ReplayGateStatus::Pass {
        return Err(format!(
            "baseline scorecard held: {}",
            res.reasons.join("; ")
        ));
    }
    Ok(res.observed_cases)
}

/// Replaces comments (`//`, nested `/* ... */`), string/raw-string literals, and char literals
/// with spaces while preserving line breaks (mirrors `tools/check_glassbox.py::mask_rust_code`).
pub fn mask_rust_code(text: &str) -> String {
    let bytes = text.as_bytes();
    let n = bytes.len();
    let mut out = bytes.to_vec();

    let blank_range = |buf: &mut [u8], start: usize, end: usize| {
        for b in &mut buf[start..end.min(n)] {
            if *b != b'\n' {
                *b = b' ';
            }
        }
    };

    let is_ident = |b: u8| b.is_ascii_alphanumeric() || b == b'_';

    let mut i = 0usize;
    while i < n {
        let ch = bytes[i];
        // Line comment `// ...`
        if ch == b'/' && i + 1 < n && bytes[i + 1] == b'/' {
            let start = i;
            i += 2;
            while i < n && bytes[i] != b'\n' {
                i += 1;
            }
            blank_range(&mut out, start, i);
            continue;
        }
        // Nested block comment `/* ... */`
        if ch == b'/' && i + 1 < n && bytes[i + 1] == b'*' {
            let start = i;
            let mut depth = 1usize;
            i += 2;
            while i < n && depth > 0 {
                if bytes[i] == b'/' && i + 1 < n && bytes[i + 1] == b'*' {
                    depth += 1;
                    i += 2;
                } else if bytes[i] == b'*' && i + 1 < n && bytes[i + 1] == b'/' {
                    depth -= 1;
                    i += 2;
                } else {
                    i += 1;
                }
            }
            blank_range(&mut out, start, i);
            continue;
        }
        // Raw string `r#"..."#` or `br#"..."#`
        if ch == b'r' || (ch == b'b' && i + 1 < n && bytes[i + 1] == b'r') {
            let prev_is_ident = i > 0 && is_ident(bytes[i - 1]);
            if !prev_is_ident {
                let mut j = i + if ch == b'b' { 2 } else { 1 };
                let mut hashes = 0usize;
                while j < n && bytes[j] == b'#' {
                    hashes += 1;
                    j += 1;
                }
                if j < n && bytes[j] == b'"' {
                    let start = i;
                    i = j + 1;
                    let mut closing = Vec::with_capacity(1 + hashes);
                    closing.push(b'"');
                    for _ in 0..hashes {
                        closing.push(b'#');
                    }
                    let mut found = None;
                    let mut k = i;
                    while k + closing.len() <= n {
                        if &bytes[k..k + closing.len()] == closing.as_slice() {
                            found = Some(k + closing.len());
                            break;
                        }
                        k += 1;
                    }
                    i = found.unwrap_or(n);
                    blank_range(&mut out, start, i);
                    continue;
                }
            }
        }
        // Normal or byte string `"..."` / `b"..."`
        if ch == b'"'
            || (ch == b'b'
                && i + 1 < n
                && bytes[i + 1] == b'"'
                && (i == 0 || !is_ident(bytes[i - 1])))
        {
            let start = i;
            i += if ch == b'b' { 2 } else { 1 };
            while i < n {
                if bytes[i] == b'\\' && i + 1 < n {
                    i += 2;
                } else if bytes[i] == b'"' {
                    i += 1;
                    break;
                } else {
                    i += 1;
                }
            }
            blank_range(&mut out, start, i);
            continue;
        }
        // Char literal `'x'` / `'\n'` / `b'x'`
        if ch == b'\''
            || (ch == b'b'
                && i + 1 < n
                && bytes[i + 1] == b'\''
                && (i == 0 || !is_ident(bytes[i - 1])))
        {
            let q = if ch == b'b' { i + 1 } else { i };
            if q + 1 < n && bytes[q + 1] == b'\\' {
                let mut k = q + 2;
                while k < n && k <= q + 10 && bytes[k] != b'\n' {
                    if bytes[k] == b'\'' {
                        blank_range(&mut out, i, k + 1);
                        i = k + 1;
                        break;
                    }
                    k += 1;
                }
                if i > q + 1 {
                    continue;
                }
            } else if q + 2 < n && bytes[q + 2] == b'\'' && bytes[q + 1] != b'\n' {
                blank_range(&mut out, i, q + 3);
                i = q + 3;
                continue;
            }
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Masks out `#[cfg(test)]` items and `mod tests { ... }` blocks while preserving line breaks
/// (mirrors `tools/check_glassbox.py::mask_cfg_test_items`).
pub fn mask_cfg_test_items(masked: &str) -> String {
    let mut bytes = masked.as_bytes().to_vec();
    let n = bytes.len();

    let blank_range = |buf: &mut [u8], start: usize, end: usize| {
        for b in &mut buf[start..end.min(n)] {
            if *b != b'\n' {
                *b = b' ';
            }
        }
    };

    let mut pos = 0usize;
    while pos < n {
        let Some(rel) = find_cfg_test_attr(&bytes[pos..]) else {
            break;
        };
        let start = pos + rel.0;
        let mut i = pos + rel.1;
        let mut advanced = false;
        while i < n {
            if bytes[i] == b'#' {
                if let Some(br_rel) = bytes[i..].iter().position(|&b| b == b'[') {
                    let mut depth = 1usize;
                    let mut j = i + br_rel + 1;
                    while j < n && depth > 0 {
                        if bytes[j] == b'[' {
                            depth += 1;
                        } else if bytes[j] == b']' {
                            depth -= 1;
                        }
                        j += 1;
                    }
                    i = j;
                    continue;
                }
                break;
            }
            if bytes[i] == b'{' {
                let mut depth = 1usize;
                let mut j = i + 1;
                while j < n && depth > 0 {
                    if bytes[j] == b'{' {
                        depth += 1;
                    } else if bytes[j] == b'}' {
                        depth -= 1;
                    }
                    j += 1;
                }
                blank_range(&mut bytes, start, j);
                pos = j;
                advanced = true;
                break;
            }
            if bytes[i] == b';' {
                blank_range(&mut bytes, start, i + 1);
                pos = i + 1;
                advanced = true;
                break;
            }
            i += 1;
        }
        if !advanced {
            pos = pos + rel.1;
        }
    }

    // Also mask top-level `mod tests { ... }` / `mod test { ... }` blocks.
    let mut line_start = 0usize;
    while line_start < n {
        let line_end = bytes[line_start..]
            .iter()
            .position(|&b| b == b'\n')
            .map(|rel| line_start + rel + 1)
            .unwrap_or(n);
        let line_str = String::from_utf8_lossy(&bytes[line_start..line_end]);
        let trimmed = line_str.trim_start();
        let is_mod_test = (trimmed.starts_with("mod tests") || trimmed.starts_with("mod test"))
            && trimmed.contains('{');
        if is_mod_test {
            if let Some(brace_rel) = bytes[line_start..].iter().position(|&b| b == b'{') {
                let mut depth = 1usize;
                let mut j = line_start + brace_rel + 1;
                while j < n && depth > 0 {
                    if bytes[j] == b'{' {
                        depth += 1;
                    } else if bytes[j] == b'}' {
                        depth -= 1;
                    }
                    j += 1;
                }
                blank_range(&mut bytes, line_start, j);
                line_start = j;
                continue;
            }
        }
        line_start = line_end;
    }

    String::from_utf8_lossy(&bytes).into_owned()
}

fn find_cfg_test_attr(haystack: &[u8]) -> Option<(usize, usize)> {
    let n = haystack.len();
    let mut i = 0usize;
    while i + 12 <= n {
        if haystack[i] == b'#' {
            let mut j = i + 1;
            while j < n && haystack[j].is_ascii_whitespace() {
                j += 1;
            }
            if j < n && haystack[j] == b'[' {
                j += 1;
                while j < n && haystack[j].is_ascii_whitespace() {
                    j += 1;
                }
                if haystack[j..].starts_with(b"cfg") {
                    j += 3;
                    while j < n && haystack[j].is_ascii_whitespace() {
                        j += 1;
                    }
                    if j < n && haystack[j] == b'(' {
                        j += 1;
                        while j < n && haystack[j].is_ascii_whitespace() {
                            j += 1;
                        }
                        if haystack[j..].starts_with(b"test") {
                            j += 4;
                            while j < n && haystack[j].is_ascii_whitespace() {
                                j += 1;
                            }
                            if j < n && haystack[j] == b')' {
                                j += 1;
                                while j < n && haystack[j].is_ascii_whitespace() {
                                    j += 1;
                                }
                                if j < n && haystack[j] == b']' {
                                    return Some((i, j + 1));
                                }
                            }
                        }
                    }
                }
            }
        }
        i += 1;
    }
    None
}

fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn contains_word(line: &str, word: &str) -> bool {
    let hb = line.as_bytes();
    let wb = word.as_bytes();
    if wb.is_empty() || hb.len() < wb.len() {
        return false;
    }
    let mut i = 0usize;
    while i + wb.len() <= hb.len() {
        if &hb[i..i + wb.len()] == wb {
            let left_ok = i == 0 || !is_ident_byte(hb[i - 1]);
            let right_ok = i + wb.len() == hb.len() || !is_ident_byte(hb[i + wb.len()]);
            if left_ok && right_ok {
                return true;
            }
        }
        i += 1;
    }
    false
}

fn contains_macro_stub(line: &str) -> Option<&'static str> {
    for kw in ["todo", "unimplemented"] {
        let hb = line.as_bytes();
        let kb = kw.as_bytes();
        let mut i = 0usize;
        while i + kb.len() < hb.len() {
            if &hb[i..i + kb.len()] == kb {
                let left_ok = i == 0 || !is_ident_byte(hb[i - 1]);
                if left_ok {
                    let mut j = i + kb.len();
                    while j < hb.len() && hb[j].is_ascii_whitespace() {
                        j += 1;
                    }
                    if j < hb.len() && hb[j] == b'!' {
                        return Some(kw);
                    }
                }
            }
            i += 1;
        }
    }
    None
}

fn count_unwrap_expect_calls(line: &str) -> usize {
    let hb = line.as_bytes();
    let mut count = 0usize;
    let mut i = 0usize;
    while i < hb.len() {
        if hb[i] == b'.' {
            for kw in [b"unwrap".as_slice(), b"expect".as_slice()] {
                if hb[i + 1..].starts_with(kw) {
                    let mut j = i + 1 + kw.len();
                    while j < hb.len() && hb[j].is_ascii_whitespace() {
                        j += 1;
                    }
                    if j < hb.len() && hb[j] == b'(' {
                        count += 1;
                        i = j;
                        break;
                    }
                }
            }
        }
        i += 1;
    }
    count
}

fn contains_ambient_call(line: &str) -> bool {
    let patterns = [
        "SystemTime::now",
        "Instant::now",
        "env::var",
        "env::var_os",
        "env::set_var",
        "env::remove_var",
        "env::temp_dir",
        "env::current_dir",
        "thread::spawn",
    ];
    let compact: String = line.chars().filter(|c| !c.is_ascii_whitespace()).collect();
    for pat in patterns {
        let hb = compact.as_bytes();
        let pb = pat.as_bytes();
        let mut i = 0usize;
        while i + pb.len() <= hb.len() {
            if &hb[i..i + pb.len()] == pb {
                let left_ok = i == 0 || !is_ident_byte(hb[i - 1]);
                let right_ok = i + pb.len() == hb.len() || !is_ident_byte(hb[i + pb.len()]);
                if left_ok && right_ok {
                    return true;
                }
            }
            i += 1;
        }
    }
    false
}

fn has_safety_comment(orig_lines: &[&str], line_idx: usize) -> bool {
    if orig_lines[line_idx].contains("// SAFETY:") {
        return true;
    }
    let lower = line_idx.saturating_sub(10);
    for k in (lower..line_idx).rev() {
        let ln = orig_lines[k];
        if ln.contains("// SAFETY:") || ln.contains("/// # Safety") || ln.contains("// # Safety") {
            return true;
        }
    }
    false
}

/// Scans a single Rust source file for GlassBox metrics and hard stub violations.
pub fn scan_rust_source_glassbox(
    rel_file: &str,
    original: &str,
    is_bootstrap: bool,
) -> (GlassBoxCrateMetrics, Vec<String>) {
    let mut metrics = GlassBoxCrateMetrics::default();
    let mut hard_errors = Vec::new();
    let masked = mask_rust_code(original);
    let prod_masked = mask_cfg_test_items(&masked);
    let orig_lines: Vec<&str> = original.lines().collect();
    let prod_lines: Vec<&str> = prod_masked.lines().collect();
    let n = orig_lines.len().min(prod_lines.len());
    let allow_file_ambient = original.contains("#![allow(ambient_authority)]");

    for idx in 0..n {
        let code = prod_lines[idx];
        if code.trim().is_empty() {
            continue;
        }
        if let Some(stub) = contains_macro_stub(code) {
            hard_errors.push(format!(
                "stub forbidden ({stub}!) at {rel_file}:{}",
                idx + 1
            ));
        }
        let unwraps = count_unwrap_expect_calls(code);
        if unwraps > 0 {
            let prev = if idx > 0 { orig_lines[idx - 1] } else { "" };
            if !orig_lines[idx].contains("// INFALLIBLE:") && !prev.contains("// INFALLIBLE:") {
                metrics.unwrap_expect += unwraps;
            }
        }
        if contains_word(code, "unsafe") && !has_safety_comment(&orig_lines, idx) {
            metrics.undocumented_unsafe += 1;
        }
        if !is_bootstrap && !allow_file_ambient && contains_ambient_call(code) {
            let start = idx.saturating_sub(3);
            let allowed = (start..=idx).any(|k| {
                orig_lines[k].contains("ALLOWED_AMBIENT")
                    || orig_lines[k].contains("allow(ambient_authority)")
            });
            if !allowed {
                metrics.ambient_authority += 1;
            }
        }
    }
    (metrics, hard_errors)
}

fn parse_workspace_members(root: &Path) -> Result<Vec<(String, PathBuf)>, String> {
    let cargo_toml =
        fs::read_to_string(root.join("Cargo.toml")).map_err(|e| format!("read Cargo.toml: {e}"))?;
    let mut in_members = false;
    let mut member_rels = Vec::new();
    for line in cargo_toml.lines() {
        let t = line.trim();
        if t.starts_with("members") && t.contains('[') {
            in_members = true;
            if let Some(bracket) = t.find('[') {
                for quoted in extract_quoted_strings(&t[bracket + 1..]) {
                    member_rels.push(quoted);
                }
                if t[bracket + 1..].contains(']') {
                    in_members = false;
                }
            }
            continue;
        }
        if in_members {
            for quoted in extract_quoted_strings(t) {
                member_rels.push(quoted);
            }
            if t.contains(']') {
                in_members = false;
            }
        }
    }
    if member_rels.is_empty() {
        return Err(String::from("Cargo.toml missing [workspace].members"));
    }

    let mut crates = Vec::new();
    for rel in member_rels {
        let dir = root.join(&rel);
        let mf_raw = fs::read_to_string(dir.join("Cargo.toml"))
            .map_err(|e| format!("read {rel}/Cargo.toml: {e}"))?;
        let pkg_name = parse_package_name(&mf_raw)
            .ok_or_else(|| format!("{rel}/Cargo.toml missing [package].name"))?;
        crates.push((pkg_name, dir));
    }
    crates.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(crates)
}

fn extract_quoted_strings(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let bytes = s.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'"' {
            let start = i + 1;
            i = start;
            while i < bytes.len() && bytes[i] != b'"' {
                i += 1;
            }
            if i < bytes.len() {
                out.push(String::from_utf8_lossy(&bytes[start..i]).into_owned());
            }
        }
        i += 1;
    }
    out
}

fn parse_package_name(cargo_toml: &str) -> Option<String> {
    let mut in_pkg = false;
    for line in cargo_toml.lines() {
        let t = line.trim();
        if t.starts_with('[') {
            in_pkg = t == "[package]";
            continue;
        }
        if in_pkg && t.starts_with("name") && t.contains('=') {
            return extract_quoted_strings(t).into_iter().next();
        }
    }
    None
}

fn extract_path_attr_targets(source: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in source.lines() {
        let t = line.trim();
        if t.starts_with("#[") && t.contains("path") && t.contains('=') {
            if let Some(target) = extract_quoted_strings(t).into_iter().next() {
                if target.ends_with(".rs") {
                    out.push(target);
                }
            }
        }
    }
    out
}

fn collect_rs_files_recursive(dir: &Path, out: &mut Vec<PathBuf>) -> Result<(), String> {
    let entries = fs::read_dir(dir).map_err(|e| format!("read {}: {e}", dir.display()))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("dir entry: {e}"))?;
        let p = entry.path();
        if p.is_dir() {
            collect_rs_files_recursive(&p, out)?;
        } else if p.extension().and_then(|e| e.to_str()) == Some("rs") {
            out.push(p);
        }
    }
    Ok(())
}

fn collect_crate_rust_files(root: &Path, crate_dir: &Path) -> Result<Vec<PathBuf>, String> {
    let src_dir = crate_dir.join("src");
    if !src_dir.is_dir() {
        return Ok(Vec::new());
    }
    let root_canon = fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    let mut initial = Vec::new();
    collect_rs_files_recursive(&src_dir, &mut initial)?;
    initial.sort();

    let mut seen = BTreeSet::new();
    let mut ordered = Vec::new();
    let mut queue: VecDeque<PathBuf> = initial
        .into_iter()
        .map(|p| fs::canonicalize(&p).unwrap_or(p))
        .collect();

    while let Some(path) = queue.pop_front() {
        if !seen.insert(path.clone()) || !path.is_file() {
            continue;
        }
        let text = fs::read_to_string(&path).unwrap_or_default();
        if let Some(parent) = path.parent() {
            for rel_target in extract_path_attr_targets(&text) {
                let candidate = parent.join(rel_target);
                if let Ok(canon) = fs::canonicalize(&candidate) {
                    if canon.starts_with(&root_canon) && canon.is_file() && !seen.contains(&canon) {
                        queue.push_back(canon);
                    }
                }
            }
        }
        ordered.push(path);
    }
    Ok(ordered)
}

fn is_bootstrap_path(crate_dir: &Path, file_path: &Path) -> bool {
    let name = file_path.file_name().and_then(|n| n.to_str()).unwrap_or("");
    if name == "main.rs" || name == "build.rs" || name.ends_with("_main.rs") {
        return true;
    }
    let crate_canon = fs::canonicalize(crate_dir).unwrap_or_else(|_| crate_dir.to_path_buf());
    file_path
        .strip_prefix(&crate_canon)
        .ok()
        .is_some_and(|rel| rel.components().any(|c| c.as_os_str() == "bin"))
}

/// Scans all workspace Rust sources against `tools/glassbox_baseline.json` ratchets and `deny.toml`.
pub fn verify_glassbox_baseline(root: &Path) -> Result<GlassBoxWorkspaceReport, String> {
    let deny_path = root.join("deny.toml");
    if !deny_path.exists() {
        return Err(String::from("missing deny.toml at repo root"));
    }
    let baseline_path = root.join("tools").join("glassbox_baseline.json");
    let raw = fs::read_to_string(&baseline_path)
        .map_err(|e| format!("read {}: {e}", baseline_path.display()))?;
    let val: serde_json::Value =
        serde_json::from_str(&raw).map_err(|e| format!("parse glassbox_baseline.json: {e}"))?;
    let baseline_crates = val
        .get("crates")
        .and_then(|v| v.as_object())
        .ok_or_else(|| String::from("glassbox_baseline.json missing crates object"))?;

    let workspace_crates = parse_workspace_members(root)?;
    let mut per_crate = BTreeMap::new();
    let mut hard_errors = Vec::new();
    let mut total_unwrap = 0usize;
    let mut total_unsafe = 0usize;
    let mut total_ambient = 0usize;

    for (crate_name, crate_dir) in &workspace_crates {
        let mut crate_metrics = GlassBoxCrateMetrics::default();
        for file_path in collect_crate_rust_files(root, crate_dir)? {
            let content = fs::read_to_string(&file_path)
                .map_err(|e| format!("read {}: {e}", file_path.display()))?;
            let rel = file_path
                .strip_prefix(fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf()))
                .unwrap_or(&file_path)
                .to_string_lossy()
                .replace('\\', "/");
            let (fm, errs) =
                scan_rust_source_glassbox(&rel, &content, is_bootstrap_path(crate_dir, &file_path));
            crate_metrics.unwrap_expect += fm.unwrap_expect;
            crate_metrics.undocumented_unsafe += fm.undocumented_unsafe;
            crate_metrics.ambient_authority += fm.ambient_authority;
            hard_errors.extend(errs);
        }

        let Some(base) = baseline_crates.get(crate_name) else {
            return Err(format!(
                "crate '{crate_name}' missing from tools/glassbox_baseline.json"
            ));
        };
        let max_unwrap = base
            .get("unwrap_expect")
            .and_then(|v| v.as_u64())
            .ok_or_else(|| format!("crate '{crate_name}' missing unwrap_expect baseline"))?
            as usize;
        let max_unsafe = base
            .get("undocumented_unsafe")
            .and_then(|v| v.as_u64())
            .ok_or_else(|| format!("crate '{crate_name}' missing undocumented_unsafe baseline"))?
            as usize;
        let max_ambient = base
            .get("ambient_authority")
            .and_then(|v| v.as_u64())
            .ok_or_else(|| format!("crate '{crate_name}' missing ambient_authority baseline"))?
            as usize;

        if crate_metrics.unwrap_expect > max_unwrap {
            hard_errors.push(format!(
                "crate '{crate_name}' unwrap_expect {} exceeds baseline {max_unwrap}",
                crate_metrics.unwrap_expect
            ));
        }
        if crate_metrics.undocumented_unsafe > max_unsafe {
            hard_errors.push(format!(
                "crate '{crate_name}' undocumented_unsafe {} exceeds baseline {max_unsafe}",
                crate_metrics.undocumented_unsafe
            ));
        }
        if crate_metrics.ambient_authority > max_ambient {
            hard_errors.push(format!(
                "crate '{crate_name}' ambient_authority {} exceeds baseline {max_ambient}",
                crate_metrics.ambient_authority
            ));
        }

        total_unwrap += crate_metrics.unwrap_expect;
        total_unsafe += crate_metrics.undocumented_unsafe;
        total_ambient += crate_metrics.ambient_authority;
        per_crate.insert(crate_name.clone(), crate_metrics);
    }

    if !hard_errors.is_empty() {
        return Err(hard_errors.join("; "));
    }
    Ok(GlassBoxWorkspaceReport {
        crate_count: per_crate.len(),
        total_unwrap_expect: total_unwrap,
        total_undocumented_unsafe: total_unsafe,
        total_ambient_authority: total_ambient,
        per_crate,
    })
}

fn run_all(root: &Path) -> Result<(), String> {
    let packs = verify_packs(root)?;
    let ws = verify_board(root)?;
    let ffi = verify_ffi_abi(root)?;
    let cases = verify_scorecard(root)?;
    let gb = verify_glassbox_baseline(root)?;
    let docs = doc_ratchet::verify(root)?;
    println!(
        "xtask check: PASS (undocumented_pub_types={}, missing_module_header={}, packs={packs}, workstreams={ws}, ffi_imports={ffi}, scorecard_cases={cases}, glassbox_crates={}, unwrap_expect={}, undocumented_unsafe={}, ambient={})",
        docs[0],
        docs[1],
        gb.crate_count,
        gb.total_unwrap_expect,
        gb.total_undocumented_unsafe,
        gb.total_ambient_authority
    );
    Ok(())
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let sub = args.get(1).map(String::as_str).unwrap_or("check");
    let res = repo_root().and_then(|root| match sub {
        "check" => run_all(&root),
        "verify-packs" => verify_packs(&root).map(|n| println!("verify-packs: PASS ({n} packs)")),
        "verify-board" => {
            verify_board(&root).map(|n| println!("verify-board: PASS ({n} workstreams)"))
        }
        "verify-ffi-abi" => {
            verify_ffi_abi(&root).map(|n| println!("verify-ffi-abi: PASS ({n} imports)"))
        }
        "verify-docs" => doc_ratchet::verify(&root).map(|n| {
            println!("verify-docs: PASS (undocumented_pub_types={}, missing_module_header={})", n[0], n[1])
        }),
        "update-doc-baseline" => {
            let target = args.get(2).map_or_else(|| root.clone(), PathBuf::from);
            doc_ratchet::update_baseline(&target)
        }
        "scorecard" => verify_scorecard(&root).map(|n| println!("scorecard: PASS ({n} cases)")),
        "verify-glassbox" => verify_glassbox_baseline(&root).map(|gb| {
            println!(
                "verify-glassbox: PASS ({} crates, unwrap_expect={}, undocumented_unsafe={}, ambient={})",
                gb.crate_count,
                gb.total_unwrap_expect,
                gb.total_undocumented_unsafe,
                gb.total_ambient_authority
            )
        }),
        other => Err(format!(
            "unknown xtask subcommand '{other}' (expected: check | verify-packs | verify-board | verify-ffi-abi | scorecard | verify-glassbox | verify-docs | update-doc-baseline)"
        )),
    });
    if let Err(err) = res {
        eprintln!("xtask error: {err}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xtask_all_offline_governance_checks_pass_on_repo() {
        let root = repo_root().expect("repo root");
        assert!(verify_packs(&root).expect("packs") >= 3);
        assert!(verify_board(&root).expect("board") >= 20);
        assert!(verify_ffi_abi(&root).expect("ffi") >= 50);
        assert!(verify_scorecard(&root).expect("scorecard") >= 20);
        let gb = verify_glassbox_baseline(&root).expect("glassbox");
        assert_eq!(gb.crate_count, 9);
        assert_eq!(gb.total_unwrap_expect, 0);
        assert_eq!(gb.total_undocumented_unsafe, 0);
        assert!(gb.total_ambient_authority <= 10);
    }

    #[test]
    fn xtask_glassbox_scanner_catches_injected_failures_and_respects_exemptions() {
        // Injected stub, bare unwrap, undocumented unsafe, and ambient env::var must all be flagged.
        let bad = r#"
fn leaky() {
    let _ = Some(1).unwrap();
    let _ = std::env::var("HOME");
    unsafe { core::hint::black_box(1); }
    todo!();
}
"#;
        let (m, errs) = scan_rust_source_glassbox("crates/fake/src/lib.rs", bad, false);
        assert_eq!(m.unwrap_expect, 1);
        assert_eq!(m.undocumented_unsafe, 1);
        assert_eq!(m.ambient_authority, 1);
        assert_eq!(errs.len(), 1);
        assert!(errs[0].contains("todo!"));

        // Exempted markers, comments, strings, and #[cfg(test)] blocks must produce zero violations.
        let clean = r##"
// todo!() and .unwrap() inside a comment do not count.
fn clean_fn() {
    let _s = "todo!() unsafe SystemTime::now() .unwrap()";
    let _r = r#"unimplemented!() .expect("x")"#;
    // INFALLIBLE: constant Some
    let _ = Some(1).unwrap();
    // ALLOWED_AMBIENT: explicit test marker
    let _ = std::time::SystemTime::now();
    // SAFETY: pure no-op
    unsafe { core::hint::black_box(1); }
}

#[cfg(test)]
mod tests {
    #[test]
    fn test_only() {
        let _ = Some(1).unwrap();
        todo!();
    }
}
"##;
        let (cm, cerrs) = scan_rust_source_glassbox("crates/fake/src/lib.rs", clean, false);
        assert_eq!(cm.unwrap_expect, 0);
        assert_eq!(cm.undocumented_unsafe, 0);
        assert_eq!(cm.ambient_authority, 0);
        assert!(cerrs.is_empty(), "unexpected errors: {cerrs:?}");
    }

    #[test]
    fn xtask_board_and_ffi_and_packs_fail_closed_on_injected_defects() {
        let base = std::env::temp_dir().join(format!("xtask-neg-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(base.join("docs/coordination")).expect("mkdir board");
        fs::create_dir_all(base.join("games/bad")).expect("mkdir games");
        fs::create_dir_all(base.join("crates/maelstrom-ffi/src")).expect("mkdir ffi");
        fs::create_dir_all(base.join("ProjectMaelstrom/ProjectMaelstrom/Utilities"))
            .expect("mkdir cs");

        // 1. Dangling claim workstream_id fails verify_board.
        fs::write(
            base.join("docs/coordination/workstreams.json"),
            r#"{"status_vocabulary":["active"],"workstreams":[{"id":"WS-1","status":"active"}]}"#,
        )
        .expect("write ws");
        fs::write(
            base.join("docs/coordination/claims.json"),
            r#"{"claims":[{"task_id":"T-1","workstream_id":"WS-MISSING","state":"active"}]}"#,
        )
        .expect("write claims");
        assert!(verify_board(&base).is_err());

        // 2. Released claim without release_note fails verify_board.
        fs::write(
            base.join("docs/coordination/claims.json"),
            r#"{"claims":[{"task_id":"T-1","workstream_id":"WS-1","state":"released","release_note":""}]}"#,
        )
        .expect("write claims 2");
        assert!(verify_board(&base).is_err());

        // 3. Missing FFI symbol in lib.rs fails verify_ffi_abi.
        fs::write(
            base.join("crates/maelstrom-ffi/src/lib.rs"),
            "pub extern \"C\" fn maelstrom_ok() {}\n",
        )
        .expect("write ffi");
        fs::write(
            base.join("ProjectMaelstrom/ProjectMaelstrom/Utilities/MaelstromRustBridge.cs"),
            "[DllImport(\"maelstrom_ffi\")]\nprivate static extern void maelstrom_missing();\n",
        )
        .expect("write cs");
        assert!(verify_ffi_abi(&base).is_err());

        // 4. Empty hud-calib.json fails verify_packs.
        fs::write(
            base.join("games/bad/manifest.json"),
            r#"{"schema_version":1,"game_id":"bad","pack_revision":"0.1.0"}"#,
        )
        .expect("write manifest");
        fs::write(base.join("games/bad/hud-calib.json"), r#"{"hud":{}}"#).expect("write calib");
        assert!(verify_packs(&base).is_err());

        let _ = fs::remove_dir_all(&base);
    }
}
