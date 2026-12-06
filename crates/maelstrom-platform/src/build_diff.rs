//! `build_diff`: Pure-Rust structural decompile diff and update-hash review report generator
//! (`PROP-W101-BUILD-REALIGN-01`, Slice S2 — porting `tools/w101_build_diff.py` and
//! `tools/w101_update_hash_pipeline.py`).
//!
//! Compares two decompile exports (`// --- Class::Method @ ADDR` sections), normalizes
//! address-length hex literals (`>= 6` hex digits) while preserving small field offsets
//! (`0x1A4`, `252`, etc.), and classifies each symbol as `matched`, `candidate`, `removed`,
//! or `added`.
//!
//! ## Safety & Authority Boundaries
//! - Owns pure offline text parsing, diff classification, and review report assembly only.
//! - Never reads live game memory, never modifies installed game files, and never writes any
//!   build allowlist or promotes a build hash automatically.
//! - Fails closed on empty/unrecognized decompile inputs (`safe_to_review == false` when both
//!   `pending` and `carries_over` are empty, matching `tools/w101_update_hash_pipeline.py`).

use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "platform.patch.build-diff",
        inputs: &["decompile-dumps"],
        outputs: &["diff-findings", "update-report"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use maelstrom_core::hypothesis_ledger::DiffFindingInput;
use serde::{Deserialize, Serialize};

/// Wire version matching `tools/w101_build_diff.py`.
pub const BUILD_DIFF_VERSION: &str = "w101-build-diff-v1";

/// Wire version matching `tools/w101_update_hash_pipeline.py`.
pub const UPDATE_HASH_PIPELINE_VERSION: &str = "w101-update-hash-pipeline-v1";

/// Minimum hex-digit run stripped as an address literal (`\b(?:0x)?[0-9a-fA-F]{6,}\b`).
/// Shorter literals (`0x1A4`, `252`, etc.) represent struct field offsets and are preserved verbatim.
pub const MIN_ADDRESS_HEX_DIGITS: usize = 6;

/// Hard size cap on decompile text files loaded via [`read_decompile_file`] (128 MiB).
pub const MAX_DECOMPILE_FILE_BYTES: u64 = 128 * 1024 * 1024;

/// Parsed function body extracted from one `// --- Class::Method @ ADDR` decompile section.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FunctionBody {
    pub address: String,
    pub raw: String,
    pub normalized: String,
}

/// One structural diff finding between a reviewed build and a candidate build.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiffFinding {
    /// `"matched" | "candidate" | "removed" | "added"`
    pub classification: String,
    pub class_name: String,
    pub method_name: String,
    pub old_address: Option<String>,
    pub new_address: Option<String>,
    pub detail: String,
}

impl DiffFinding {
    /// Converts this diff finding into the kernel [`DiffFindingInput`] consumed by
    /// [`maelstrom_core::hypothesis_ledger::HypothesisLedger::add_findings`].
    pub fn to_hypothesis_input(&self) -> DiffFindingInput {
        DiffFindingInput {
            classification: self.classification.clone(),
            class_name: self.class_name.clone(),
            method_name: self.method_name.clone(),
            detail: self.detail.clone(),
        }
    }
}

/// Structured review report produced by [`build_update_hash_report`], matching
/// `tools/w101_update_hash_pipeline.py::UpdateHashReport`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateHashReport {
    pub new_hash: String,
    pub reviewed_reference_hash: String,
    pub summary: BTreeMap<String, usize>,
    pub pending: Vec<DiffFinding>,
    pub carries_over: BTreeSet<(String, String)>,
    pub recommendation: String,
    /// `true` only means "nothing here blocks a human/coordinator Gate-1 review pass";
    /// it NEVER means "this build is reviewed or promoted".
    pub safe_to_review: bool,
}

/// Python's `\b` is Unicode-aware, so a non-ASCII letter beside a hex run is part of the word.
fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn is_class_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b':'
}

fn is_method_start_char(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_' || b == b'~'
}

fn is_method_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'~'
}

/// Validates either a standard C++ identifier (`[A-Za-z_~][A-Za-z0-9_~]*`) or a backtick-quoted
/// MSVC special method name such as `` `scalar_deleting_destructor' `` so those sections are
/// parsed as their own symbol rather than folded into the preceding function's body.
fn is_valid_method_name(method_name: &str) -> bool {
    let bytes = method_name.as_bytes();
    if bytes.is_empty() {
        return false;
    }
    if bytes.len() >= 3 && bytes[0] == b'`' && bytes[bytes.len() - 1] == b'\'' {
        let inner = &bytes[1..bytes.len() - 1];
        return inner
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || matches!(*b, b'_' | b' ' | b'~' | b'-'));
    }
    is_method_start_char(bytes[0]) && bytes.iter().copied().all(is_method_char)
}

/// Normalizes address-length hex literals (`\b(?:0x)?[0-9a-fA-F]{6,}\b`) to `"<ADDR>"`,
/// leaving short struct offsets untouched.
pub fn normalize_decompile_body(body: &str) -> String {
    let bytes = body.as_bytes();
    let len = bytes.len();
    let mut out = String::with_capacity(len);
    let mut i = 0usize;

    while i < len {
        let prev_is_word = body[..i].chars().next_back().is_some_and(is_word_char);
        if !prev_is_word {
            let hex_start = if i + 2 <= len && bytes[i] == b'0' && bytes[i + 1] == b'x' {
                i + 2
            } else {
                i
            };
            let mut j = hex_start;
            while j < len && bytes[j].is_ascii_hexdigit() {
                j += 1;
            }
            let hex_digits = j.saturating_sub(hex_start);
            let next_is_word = body[j..].chars().next().is_some_and(is_word_char);
            if hex_digits >= MIN_ADDRESS_HEX_DIGITS && !next_is_word {
                out.push_str("<ADDR>");
                i = j;
                continue;
            }
        }
        // Advance one UTF-8 scalar cleanly.
        if let Some(ch) = body[i..].chars().next() {
            out.push(ch);
            i += ch.len_utf8();
        } else {
            break;
        }
    }
    out
}

struct HeaderMatch {
    line_start: usize,
    match_end: usize,
    class_name: String,
    method_name: String,
    address: String,
}

fn try_parse_header_at(text: &str, line_start: usize) -> Option<HeaderMatch> {
    let rest = &text[line_start..];
    let prefix = "// --- ";
    if !rest.starts_with(prefix) {
        return None;
    }
    let line_end = rest.find('\n').unwrap_or(rest.len());
    let line = &rest[..line_end];
    let after_prefix = &line[prefix.len()..];
    let at_pos = after_prefix.find(" @ ")?;
    let symbol_part = &after_prefix[..at_pos];
    let addr_part = &after_prefix[at_pos + 3..];

    let sep_pos = symbol_part.rfind("::")?;
    let class_name = &symbol_part[..sep_pos];
    let method_name = &symbol_part[sep_pos + 2..];
    if class_name.is_empty() || !class_name.bytes().all(is_class_char) {
        return None;
    }
    if !is_valid_method_name(method_name) {
        return None;
    }

    let addr_len = addr_part
        .bytes()
        .take_while(|b| b.is_ascii_hexdigit())
        .count();
    if addr_len == 0 {
        return None;
    }
    let address = &addr_part[..addr_len];
    let match_end = line_start + prefix.len() + at_pos + 3 + addr_len;

    Some(HeaderMatch {
        line_start,
        match_end,
        class_name: class_name.to_string(),
        method_name: method_name.to_string(),
        address: address.to_string(),
    })
}

/// Parses every `// --- Class::Method @ ADDR` header in `text`, preserving first-seen order.
/// A repeated `(class, method)` (overloads, or one function exported twice) keeps the first
/// address and raw text, while `normalized` covers every copy so a change in any of them shows
/// (matching Python `parse_decompile`).
pub fn parse_decompile_ordered(text: &str) -> Vec<((String, String), FunctionBody)> {
    let mut headers = Vec::new();
    let mut offset = 0usize;
    let bytes = text.as_bytes();
    while offset <= bytes.len() {
        if let Some(m) = try_parse_header_at(text, offset) {
            headers.push(m);
        }
        match text[offset..].find('\n') {
            Some(rel) => offset += rel + 1,
            None => break,
        }
    }

    let mut copies: BTreeMap<(String, String), Vec<String>> = BTreeMap::new();
    let mut out: Vec<((String, String), FunctionBody)> = Vec::with_capacity(headers.len());
    for idx in 0..headers.len() {
        let start = headers[idx].match_end;
        let end = if idx + 1 < headers.len() {
            headers[idx + 1].line_start
        } else {
            text.len()
        };
        let key = (
            headers[idx].class_name.clone(),
            headers[idx].method_name.clone(),
        );
        let raw = text[start..end].to_string();
        let normalized = normalize_decompile_body(&raw);
        let seen = copies.entry(key.clone()).or_default();
        seen.push(normalized.clone());
        if seen.len() > 1 {
            continue;
        }
        out.push((
            key,
            FunctionBody {
                address: headers[idx].address.clone(),
                raw,
                normalized,
            },
        ));
    }
    for (key, body) in &mut out {
        if let Some(all) = copies.get_mut(key).filter(|all| all.len() > 1) {
            all.sort();
            body.normalized = all.join("\0");
        }
    }
    out
}

/// Diffs two decompile exports and returns findings in deterministic first-seen order matching
/// `tools/w101_build_diff.py::diff_builds`.
pub fn diff_builds(old_decompile: &str, new_decompile: &str) -> Vec<DiffFinding> {
    let old_ordered = parse_decompile_ordered(old_decompile);
    let new_ordered = parse_decompile_ordered(new_decompile);

    let old_map: BTreeMap<&(String, String), &FunctionBody> =
        old_ordered.iter().map(|(k, v)| (k, v)).collect();
    let new_map: BTreeMap<&(String, String), &FunctionBody> =
        new_ordered.iter().map(|(k, v)| (k, v)).collect();

    let mut findings = Vec::new();
    for (key, old_body) in &old_ordered {
        let (cls, method) = key;
        match new_map.get(key) {
            None => findings.push(DiffFinding {
                classification: "removed".to_string(),
                class_name: cls.clone(),
                method_name: method.clone(),
                old_address: Some(old_body.address.clone()),
                new_address: None,
                detail: format!(
                    "{cls}::{method} is no longer present in the new build's decompile \
                     (renamed, inlined, or removed -- needs a look either way)."
                ),
            }),
            Some(new_body) if old_body.normalized == new_body.normalized => {
                findings.push(DiffFinding {
                    classification: "matched".to_string(),
                    class_name: cls.clone(),
                    method_name: method.clone(),
                    old_address: Some(old_body.address.clone()),
                    new_address: Some(new_body.address.clone()),
                    detail: "Body unchanged after address normalization; the existing review \
                             carries over for this function."
                        .to_string(),
                })
            }
            Some(new_body) => findings.push(DiffFinding {
                classification: "candidate".to_string(),
                class_name: cls.clone(),
                method_name: method.clone(),
                old_address: Some(old_body.address.clone()),
                new_address: Some(new_body.address.clone()),
                detail: "Body differs from the reviewed build; a candidate for \
                         re-qualification, not yet trusted."
                    .to_string(),
            }),
        }
    }

    for (key, new_body) in &new_ordered {
        if !old_map.contains_key(key) {
            let (cls, method) = key;
            findings.push(DiffFinding {
                classification: "added".to_string(),
                class_name: cls.clone(),
                method_name: method.clone(),
                old_address: None,
                new_address: Some(new_body.address.clone()),
                detail: format!("{cls}::{method} appears in the new build with no prior review."),
            });
        }
    }

    findings
}

/// Returns `(class, method)` pairs whose existing review carries over unchanged.
pub fn matched_keys(findings: &[DiffFinding]) -> BTreeSet<(String, String)> {
    findings
        .iter()
        .filter(|f| f.classification == "matched")
        .map(|f| (f.class_name.clone(), f.method_name.clone()))
        .collect()
}

/// Returns findings (`candidate` or `removed`) that require a fresh Gate-1 pass.
pub fn needs_investigation(findings: &[DiffFinding]) -> Vec<DiffFinding> {
    findings
        .iter()
        .filter(|f| f.classification == "candidate" || f.classification == "removed")
        .cloned()
        .collect()
}

/// Counts findings by classification (`matched`, `candidate`, `removed`, `added`).
pub fn summarize(findings: &[DiffFinding]) -> BTreeMap<String, usize> {
    let mut counts = BTreeMap::new();
    for finding in findings {
        *counts.entry(finding.classification.clone()).or_insert(0) += 1;
    }
    counts
}

/// Produces a Gate-1 review report matching `tools/w101_update_hash_pipeline.py::build_update_hash_report`.
pub fn build_update_hash_report(
    new_hash: &str,
    reviewed_reference_hash: &str,
    old_decompile: &str,
    new_decompile: &str,
) -> UpdateHashReport {
    let findings = diff_builds(old_decompile, new_decompile);
    let summary = summarize(&findings);
    let pending = needs_investigation(&findings);
    let carries_over = matched_keys(&findings);

    let (recommendation, safe_to_review) = if !pending.is_empty() {
        let changed = summary.get("candidate").copied().unwrap_or(0);
        let removed = summary.get("removed").copied().unwrap_or(0);
        (
            format!(
                "{} function(s) ({changed} changed, {removed} removed) need a fresh Gate-1 pass \
                 before {new_hash} goes anywhere near a trusted allowlist. {} function(s) matched \
                 the reviewed build exactly and carry their existing review forward without \
                 needing another look. Do not add this hash as reviewed until the pending list is \
                 empty.",
                pending.len(),
                carries_over.len()
            ),
            true,
        )
    } else if carries_over.is_empty() {
        (
            "No tracked functions were found in either decompile -- this almost certainly means \
             the decompile input is empty, wrong, or uses an unrecognized export format, not that \
             the build is clean. Re-run the decompile before trusting this result."
                .to_string(),
            false,
        )
    } else {
        (
            format!(
                "All {} tracked function(s) matched the reviewed build \
                 ({reviewed_reference_hash}) exactly. {new_hash} is a strong candidate for a \
                 human/Claude review to promote -- promotion itself is still a deliberate, \
                 separate step, never automatic.",
                carries_over.len()
            ),
            true,
        )
    };

    UpdateHashReport {
        new_hash: new_hash.to_string(),
        reviewed_reference_hash: reviewed_reference_hash.to_string(),
        summary,
        pending,
        carries_over,
        recommendation,
        safe_to_review,
    }
}

/// Normalizes CRLF (`\r\n`) and bare CR (`\r`) to LF (`\n`), matching Python's universal-newline
/// text mode so Windows CRLF exports compare identically against LF exports.
pub fn normalize_line_endings(text: &str) -> String {
    if !text.contains('\r') {
        return text.to_string();
    }
    text.replace("\r\n", "\n").replace('\r', "\n")
}

/// Reads a bounded decompile export file (`<= MAX_DECOMPILE_FILE_BYTES`) with lossy UTF-8
/// decoding and CRLF→LF normalization (matching Python `open(..., encoding="utf-8", errors="replace")`).
pub fn read_decompile_file(path: &Path) -> Result<String, String> {
    let meta = fs::metadata(path)
        .map_err(|e| format!("decompile file unavailable '{}': {e}", path.display()))?;
    if !meta.is_file() {
        return Err(format!("decompile path is not a file: {}", path.display()));
    }
    if meta.len() > MAX_DECOMPILE_FILE_BYTES {
        return Err(format!(
            "decompile file '{}' exceeds {} byte budget",
            path.display(),
            MAX_DECOMPILE_FILE_BYTES
        ));
    }
    let bytes = fs::read(path)
        .map_err(|e| format!("failed to read decompile '{}': {e}", path.display()))?;
    let text = String::from_utf8_lossy(&bytes);
    Ok(normalize_line_endings(&text))
}

/// Loads two decompile files with CRLF→LF normalization and runs [`diff_builds`].
pub fn diff_build_files(old_path: &Path, new_path: &Path) -> Result<Vec<DiffFinding>, String> {
    let old_text = read_decompile_file(old_path)?;
    let new_text = read_decompile_file(new_path)?;
    Ok(diff_builds(&old_text, &new_text))
}

/// Loads two decompile files with CRLF→LF normalization and runs [`build_update_hash_report`].
pub fn build_update_hash_report_from_files(
    new_hash: &str,
    reviewed_reference_hash: &str,
    old_path: &Path,
    new_path: &Path,
) -> Result<UpdateHashReport, String> {
    let old_text = read_decompile_file(old_path)?;
    let new_text = read_decompile_file(new_path)?;
    Ok(build_update_hash_report(
        new_hash,
        reviewed_reference_hash,
        &old_text,
        &new_text,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use maelstrom_core::hypothesis_ledger::HypothesisLedger;

    #[test]
    fn normalizes_long_hex_addresses_while_preserving_short_field_offsets() {
        let body =
            "mov eax, [rcx + 0x1A4]; call 0x14002a3b0; lea rdx, [rip + 14099aabb]; cmp r8, 252";
        let norm = normalize_decompile_body(body);
        assert!(norm.contains("0x1A4"), "short offset stripped: {norm}");
        assert!(norm.contains("252"), "decimal offset stripped: {norm}");
        assert!(
            !norm.contains("14002a3b0"),
            "0x address not stripped: {norm}"
        );
        assert!(
            !norm.contains("14099aabb"),
            "bare address not stripped: {norm}"
        );
        assert_eq!(norm.matches("<ADDR>").count(), 2);
    }

    #[test]
    fn a_change_in_any_duplicate_copy_is_not_matched() {
        let first = "// --- A::Dup @ 1000000\n  return 1;\n";
        let second = "// --- A::Dup @ 2000000\n  return 2;\n";
        let changed = "// --- A::Dup @ 2000000\n  return 3;\n";
        let old = format!("{first}{second}");
        let classify = |new: &str| diff_builds(&old, new)[0].classification.clone();
        assert_eq!(classify(&format!("{second}{first}")), "matched");
        assert_eq!(classify(&format!("{first}{changed}")), "candidate");
        assert_eq!(classify(first), "candidate");
    }

    #[test]
    fn empty_decompile_fails_closed_with_safe_to_review_false() {
        let report = build_update_hash_report("new-hash", "old-hash", "", "");
        assert!(!report.safe_to_review);
        assert!(report.pending.is_empty());
        assert!(report.carries_over.is_empty());
    }

    #[test]
    fn diff_findings_feed_hypothesis_ledger_cleanly() {
        let old = "// --- Duel::GetRound @ 14001000\nreturn *(int*)(rcx + 0x48);\n\
                   // --- Duel::ReadCombatants @ 14002000\nreturn *(void**)(rcx + 0x120);\n";
        let new = "// --- Duel::GetRound @ 14009999\nreturn *(int*)(rcx + 0x48);\n\
                   // --- Duel::ReadCombatants @ 1400aaaa\nreturn *(void**)(rcx + 0x128);\n";
        let findings = diff_builds(old, new);
        assert_eq!(findings.len(), 2);
        assert_eq!(findings[0].classification, "matched");
        assert_eq!(findings[1].classification, "candidate");

        let inputs: Vec<DiffFindingInput> = findings
            .iter()
            .map(DiffFinding::to_hypothesis_input)
            .collect();
        let mut ledger = HypothesisLedger::new();
        let created = ledger
            .add_findings("12fe6958abcdef", &inputs)
            .expect("add_findings");
        assert_eq!(created.len(), 1);
        assert_eq!(created[0].subject, "Duel::ReadCombatants");
        assert_eq!(ledger.promotion_blockers("12fe6958abcdef").len(), 1);
    }

    #[test]
    fn parses_backtick_quoted_msvc_destructor_without_folding_into_previous_function() {
        let old = concat!(
            "// --- TMPCT::Init @ 14001000\n",
            "  return 1;\n",
            "// --- TMPCT::`scalar_deleting_destructor' @ 14002000\n",
            "  return free(rcx);\n",
        );
        let new = concat!(
            "// --- TMPCT::Init @ 14009000\n",
            "  return 1;\n",
            "// --- TMPCT::`scalar_deleting_destructor' @ 1400a000\n",
            "  return free_v2(rcx);\n",
        );
        let findings = diff_builds(old, new);
        assert_eq!(findings.len(), 2);
        assert_eq!(findings[0].method_name, "Init");
        assert_eq!(findings[0].classification, "matched");
        assert_eq!(findings[1].method_name, "`scalar_deleting_destructor'");
        assert_eq!(findings[1].classification, "candidate");
    }

    #[test]
    fn diff_build_files_normalizes_crlf_and_lf_line_endings() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let old_p = tmp.path().join("old.c");
        let new_p = tmp.path().join("new.c");
        fs::write(
            &old_p,
            "// --- Duel::GetRound @ 14001000\r\n  return *(int*)(rcx + 0x48);\r\n",
        )
        .expect("write crlf");
        fs::write(
            &new_p,
            "// --- Duel::GetRound @ 14009999\n  return *(int*)(rcx + 0x48);\n",
        )
        .expect("write lf");
        let report =
            build_update_hash_report_from_files("new123", "old456", &old_p, &new_p).expect("files");
        assert!(report.safe_to_review);
        assert!(report.pending.is_empty());
        assert_eq!(report.summary.get("matched").copied(), Some(1));
    }
}
