//! `hypothesis_ledger`: Pure-Rust kernel state machine for patched-client hypothesis tracking
//! (`PROP-W101-BUILD-REALIGN-01`, Slice S2 — porting `tools/w101_hypothesis_ledger.py`).
//!
//! Tracks every changed, removed, or added symbol discovered between a reviewed client build and
//! a candidate build as a falsifiable hypothesis (`<Class::method>` in build `X` still behaves
//! as it did in the reviewed build).
//!
//! ## Safety & Authority Boundaries
//! - Owns pure in-memory ledger state, validation, transitions, and blocker reporting only.
//! - Performs **zero** ambient I/O, game-process reads, or allowlist writes.
//! - Never decides whether an investigation is permitted: [`HypothesisLedger::next_investigations`]
//!   returns an empty list unless the caller explicitly passes `permitted = true`.
//! - Never promotes a build: [`HypothesisLedger::promotion_blockers`] reports what blocks a human
//!   or coordinator promotion decision; an empty list means zero ledger blockers, not "promoted".
//! - **Adversarial falsification rule (fail-closed):** a hypothesis cannot transition to
//!   [`HypothesisStatus::Holds`] unless at least one [`FalsificationAttempt`] naming what would
//!   have disproved it and recorded evidence are present. Hand-edited JSON that violates any
//!   transition invariant or content-addressed ID is rejected on [`HypothesisLedger::from_json`].

use crate::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[crate::data_service::CallSpec {
        capability: "core.patch.hypothesis-ledger",
        inputs: &["diff-findings"],
        outputs: &["hypothesis-status"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

use crate::virtual_patch::sha256_hex;

/// Wire schema version matching `tools/w101_hypothesis_ledger.py`.
pub const LEDGER_VERSION: &str = "w101-hypothesis-ledger-v1";

/// Maximum Unicode scalar characters retained for free-text ledger fields (matches Python `MAX_TEXT`).
pub const MAX_TEXT: usize = 2000;

/// Hard upper bound on hypotheses held in a single ledger (matches Python `MAX_HYPOTHESES`).
pub const MAX_HYPOTHESES: usize = 5000;

/// Errors returned whenever a transition, input, or serialized ledger violates a fail-closed rule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LedgerError(pub String);

impl core::fmt::Display for LedgerError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(&self.0)
    }
}

#[cfg(feature = "std")]
impl std::error::Error for LedgerError {}

/// Lifecycle state of a single patched-build hypothesis.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HypothesisStatus {
    Open,
    Investigating,
    Holds,
    Broken,
}

impl HypothesisStatus {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Investigating => "investigating",
            Self::Holds => "holds",
            Self::Broken => "broken",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, LedgerError> {
        match raw {
            "open" => Ok(Self::Open),
            "investigating" => Ok(Self::Investigating),
            "holds" => Ok(Self::Holds),
            "broken" => Ok(Self::Broken),
            other => Err(LedgerError(format!("unknown hypothesis status {other}"))),
        }
    }
}

/// Differential change category that originated a hypothesis.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HypothesisKind {
    Changed,
    Removed,
    Added,
}

impl HypothesisKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Changed => "changed",
            Self::Removed => "removed",
            Self::Added => "added",
        }
    }

    pub fn from_diff_classification(classification: &str) -> Option<Self> {
        match classification {
            // A "matched" function carries its review over and never becomes a hypothesis.
            "candidate" => Some(Self::Changed),
            "removed" => Some(Self::Removed),
            "added" => Some(Self::Added),
            _ => None,
        }
    }

    pub fn parse(raw: &str) -> Result<Self, LedgerError> {
        match raw {
            "changed" => Ok(Self::Changed),
            "removed" => Ok(Self::Removed),
            "added" => Ok(Self::Added),
            other => Err(LedgerError(format!("unknown hypothesis kind {other}"))),
        }
    }
}

/// Minimal neutral diff finding consumed by [`HypothesisLedger::add_findings`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiffFindingInput {
    pub classification: String,
    pub class_name: String,
    pub method_name: String,
    pub detail: String,
}

/// One recorded attempt to disprove a hypothesis before it can ever be marked [`HypothesisStatus::Holds`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FalsificationAttempt {
    pub would_disprove: String,
    pub result: String,
}

/// One falsifiable patched-build hypothesis entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hypothesis {
    pub id: String,
    pub build_hash: String,
    pub kind: HypothesisKind,
    pub subject: String,
    pub statement: String,
    pub status: HypothesisStatus,
    pub permission: String,
    pub falsification_attempts: Vec<FalsificationAttempt>,
    pub evidence: Vec<String>,
    pub history: Vec<String>,
}

/// Deterministic 12-hex content-addressed ID (`SHA-256("{build_hash}|{kind}|{subject}")[..12]`).
pub fn hypothesis_id(build_hash: &str, kind: HypothesisKind, subject: &str) -> String {
    let preimage = format!("{build_hash}|{}|{subject}", kind.as_str());
    let digest = sha256_hex(preimage.as_bytes());
    digest.chars().take(12).collect()
}

fn default_statement(kind: HypothesisKind, subject: &str, build_hash: &str) -> String {
    let short_hash: String = build_hash.chars().take(12).collect();
    match kind {
        HypothesisKind::Changed => format!(
            "{subject} has a different body in build {short_hash} and still behaves as it did in the reviewed build."
        ),
        HypothesisKind::Removed => format!(
            "{subject} is absent from build {short_hash} (renamed, inlined or removed) and nothing the reviewed build relied on from it has been lost."
        ),
        HypothesisKind::Added => format!(
            "{subject} is new in build {short_hash} and does not change the behaviour of anything the reviewed build relied on."
        ),
    }
}

fn truncate_chars(text: &str, max_chars: usize) -> String {
    text.chars().take(max_chars).collect()
}

fn clean_text(value: &str) -> String {
    truncate_chars(value.trim(), MAX_TEXT)
}

/// Pure-Rust in-memory hypothesis ledger with exact parity to `tools/w101_hypothesis_ledger.py`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HypothesisLedger {
    items: BTreeMap<String, Hypothesis>,
}

impl HypothesisLedger {
    pub fn new() -> Self {
        Self::default()
    }

    /// Builds a ledger from existing entries. Every entry must pass `check_invariants`, so a
    /// hand-constructed or serde-deserialized [`Hypothesis`] cannot enter with an unearned status.
    /// (The Python constructor checks only duplicates and the size limit; this is stricter.)
    pub fn from_hypotheses<I>(hypotheses: I) -> Result<Self, LedgerError>
    where
        I: IntoIterator<Item = Hypothesis>,
    {
        let mut items = BTreeMap::new();
        for item in hypotheses {
            check_invariants(&item)?;
            if items.contains_key(&item.id) {
                return Err(LedgerError(format!("duplicate hypothesis id {}", item.id)));
            }
            items.insert(item.id.clone(), item);
            if items.len() > MAX_HYPOTHESES {
                return Err(LedgerError(
                    "ledger exceeds the hypothesis limit".to_string(),
                ));
            }
        }
        Ok(Self { items })
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn get(&self, id: &str) -> Result<&Hypothesis, LedgerError> {
        self.items
            .get(id)
            .ok_or_else(|| LedgerError(format!("unknown hypothesis {id}")))
    }

    fn get_mut(&mut self, id: &str) -> Result<&mut Hypothesis, LedgerError> {
        self.items
            .get_mut(id)
            .ok_or_else(|| LedgerError(format!("unknown hypothesis {id}")))
    }

    /// Returns all hypotheses sorted canonically by `(build_hash, subject, kind)` to match Python.
    pub fn all(&self) -> Vec<&Hypothesis> {
        let mut out: Vec<&Hypothesis> = self.items.values().collect();
        out.sort_by(|a, b| {
            a.build_hash
                .cmp(&b.build_hash)
                .then_with(|| a.subject.cmp(&b.subject))
                .then_with(|| a.kind.as_str().cmp(b.kind.as_str()))
        });
        out
    }

    /// Records one hypothesis per `candidate`/`removed`/`added` finding. Re-adding an existing
    /// finding is a no-op and never resets progress.
    pub fn add_findings(
        &mut self,
        build_hash: &str,
        findings: &[DiffFindingInput],
    ) -> Result<Vec<Hypothesis>, LedgerError> {
        if build_hash.is_empty() {
            return Err(LedgerError("build_hash is required".to_string()));
        }
        let mut created = Vec::new();
        for finding in findings {
            let Some(kind) = HypothesisKind::from_diff_classification(&finding.classification)
            else {
                continue;
            };
            let subject = format!("{}::{}", finding.class_name, finding.method_name);
            let id = hypothesis_id(build_hash, kind, &subject);
            if self.items.contains_key(&id) {
                continue;
            }
            if self.items.len() >= MAX_HYPOTHESES {
                return Err(LedgerError(
                    "ledger exceeds the hypothesis limit".to_string(),
                ));
            }
            let opened_entry = truncate_chars(&format!("opened: {}", finding.detail), MAX_TEXT);
            let item = Hypothesis {
                id: id.clone(),
                build_hash: build_hash.to_string(),
                kind,
                subject: subject.clone(),
                statement: default_statement(kind, &subject, build_hash),
                status: HypothesisStatus::Open,
                permission: String::new(),
                falsification_attempts: Vec::new(),
                evidence: Vec::new(),
                history: alloc::vec![opened_entry],
            };
            self.items.insert(id, item.clone());
            created.push(item);
        }
        Ok(created)
    }

    /// Returns open hypotheses eligible for investigation. Always returns empty unless
    /// `permitted == true` so the ledger never grants itself investigation authority.
    pub fn next_investigations(
        &self,
        permitted: bool,
        build_hash: Option<&str>,
    ) -> Vec<&Hypothesis> {
        if !permitted {
            return Vec::new();
        }
        self.all()
            .into_iter()
            .filter(|h| {
                h.status == HypothesisStatus::Open
                    && build_hash.map(|b| h.build_hash == b).unwrap_or(true)
            })
            .collect()
    }

    /// Transitions `open -> investigating`, recording the non-blank permission string.
    pub fn start_investigation(
        &mut self,
        id: &str,
        permission: &str,
    ) -> Result<&Hypothesis, LedgerError> {
        let clean_perm = clean_text(permission);
        if clean_perm.is_empty() {
            return Err(LedgerError(
                "an investigation needs a recorded permission".to_string(),
            ));
        }
        let item = self.get_mut(id)?;
        if item.status != HypothesisStatus::Open {
            return Err(LedgerError(format!(
                "cannot start an investigation from status {}",
                item.status.as_str()
            )));
        }
        item.status = HypothesisStatus::Investigating;
        item.permission = clean_perm.clone();
        item.history
            .push(format!("investigating under: {clean_perm}"));
        Ok(item)
    }

    /// Records one falsification attempt while a hypothesis is [`HypothesisStatus::Investigating`].
    pub fn record_falsification_attempt(
        &mut self,
        id: &str,
        would_disprove: &str,
        result: &str,
    ) -> Result<&Hypothesis, LedgerError> {
        let clean_disprove = clean_text(would_disprove);
        let clean_result = clean_text(result);
        let item = self.get_mut(id)?;
        if item.status != HypothesisStatus::Investigating {
            return Err(LedgerError(
                "falsification attempts are only recorded while investigating".to_string(),
            ));
        }
        if clean_disprove.is_empty() || clean_result.is_empty() {
            return Err(LedgerError(
                "a falsification attempt needs both what would disprove it and the result"
                    .to_string(),
            ));
        }
        item.falsification_attempts.push(FalsificationAttempt {
            would_disprove: clean_disprove,
            result: clean_result,
        });
        Ok(item)
    }

    /// Transitions `investigating -> holds`. Refused unless at least one falsification attempt
    /// and non-blank evidence are recorded.
    pub fn resolve_holds(&mut self, id: &str, evidence: &str) -> Result<&Hypothesis, LedgerError> {
        let clean_ev = clean_text(evidence);
        let item = self.get_mut(id)?;
        if item.status != HypothesisStatus::Investigating {
            return Err(LedgerError(format!(
                "cannot resolve from status {}",
                item.status.as_str()
            )));
        }
        if item.falsification_attempts.is_empty() {
            return Err(LedgerError(
                "cannot confirm a hypothesis that was never tested for falsification".to_string(),
            ));
        }
        if clean_ev.is_empty() {
            return Err(LedgerError(
                "confirming a hypothesis needs recorded evidence".to_string(),
            ));
        }
        item.evidence.push(clean_ev.clone());
        item.status = HypothesisStatus::Holds;
        item.history.push(format!("holds: {clean_ev}"));
        Ok(item)
    }

    /// Transitions `investigating -> broken`, requiring non-blank evidence.
    pub fn resolve_broken(&mut self, id: &str, evidence: &str) -> Result<&Hypothesis, LedgerError> {
        let clean_ev = clean_text(evidence);
        let item = self.get_mut(id)?;
        if item.status != HypothesisStatus::Investigating {
            return Err(LedgerError(format!(
                "cannot resolve from status {}",
                item.status.as_str()
            )));
        }
        if clean_ev.is_empty() {
            return Err(LedgerError(
                "a broken hypothesis needs recorded evidence".to_string(),
            ));
        }
        item.evidence.push(clean_ev.clone());
        item.status = HypothesisStatus::Broken;
        item.history.push(format!("broken: {clean_ev}"));
        Ok(item)
    }

    /// Transitions `holds|broken -> open`, clearing `permission` and `falsification_attempts`.
    pub fn reopen(&mut self, id: &str, reason: &str) -> Result<&Hypothesis, LedgerError> {
        let clean_reason = clean_text(reason);
        let item = self.get_mut(id)?;
        if !matches!(
            item.status,
            HypothesisStatus::Holds | HypothesisStatus::Broken
        ) {
            return Err(LedgerError(format!(
                "cannot reopen from status {}",
                item.status.as_str()
            )));
        }
        if clean_reason.is_empty() {
            return Err(LedgerError("reopening needs a reason".to_string()));
        }
        item.history.push(format!("reopened: {clean_reason}"));
        item.status = HypothesisStatus::Open;
        item.permission.clear();
        item.falsification_attempts.clear();
        Ok(item)
    }

    /// Lists every blocker preventing `build_hash` from being considered for promotion.
    ///
    /// Fails closed when no hypotheses exist for `build_hash` (an absent diff is never "clear").
    pub fn promotion_blockers(&self, build_hash: &str) -> Vec<String> {
        let matching: Vec<&Hypothesis> = self
            .all()
            .into_iter()
            .filter(|h| h.build_hash == build_hash)
            .collect();
        if matching.is_empty() {
            return alloc::vec![
                "no hypotheses recorded for this build (diff not recorded, or nothing to compare)"
                    .to_string(),
            ];
        }
        matching
            .into_iter()
            .filter(|h| h.status != HypothesisStatus::Holds)
            .map(|h| {
                format!(
                    "{} [{}] is {}",
                    h.subject,
                    h.kind.as_str(),
                    h.status.as_str()
                )
            })
            .collect()
    }

    /// Serializes the ledger to canonical pretty JSON matching `tools/w101_hypothesis_ledger.py`.
    pub fn to_json(&self) -> Result<String, LedgerError> {
        let hypotheses: Vec<serde_json::Value> = self
            .all()
            .into_iter()
            .map(|h| {
                let mut map = serde_json::Map::new();
                map.insert("build_hash".to_string(), serde_json::json!(h.build_hash));
                map.insert("evidence".to_string(), serde_json::json!(h.evidence));
                let attempts: Vec<serde_json::Value> = h
                    .falsification_attempts
                    .iter()
                    .map(|a| {
                        let mut amap = serde_json::Map::new();
                        amap.insert("result".to_string(), serde_json::json!(a.result));
                        amap.insert(
                            "would_disprove".to_string(),
                            serde_json::json!(a.would_disprove),
                        );
                        serde_json::Value::Object(amap)
                    })
                    .collect();
                map.insert(
                    "falsification_attempts".to_string(),
                    serde_json::Value::Array(attempts),
                );
                map.insert("history".to_string(), serde_json::json!(h.history));
                map.insert("id".to_string(), serde_json::json!(h.id));
                map.insert("kind".to_string(), serde_json::json!(h.kind.as_str()));
                map.insert("permission".to_string(), serde_json::json!(h.permission));
                map.insert("statement".to_string(), serde_json::json!(h.statement));
                map.insert("status".to_string(), serde_json::json!(h.status.as_str()));
                map.insert("subject".to_string(), serde_json::json!(h.subject));
                serde_json::Value::Object(map)
            })
            .collect();

        let mut root = serde_json::Map::new();
        root.insert(
            "hypotheses".to_string(),
            serde_json::Value::Array(hypotheses),
        );
        root.insert("version".to_string(), serde_json::json!(LEDGER_VERSION));
        let pretty = serde_json::to_string_pretty(&serde_json::Value::Object(root))
            .map_err(|e| LedgerError(format!("serialize ledger: {e}")))?;
        let mut rendered = escape_non_ascii(&pretty);
        rendered.push('\n');
        Ok(rendered)
    }

    /// Parses and strictly validates a serialized `w101-hypothesis-ledger-v1` JSON document.
    ///
    /// Rejects malformed JSON, unsupported versions, content-ID mismatches, malformed falsification
    /// attempts, and any status whose required evidence/falsification/permission invariants are missing.
    pub fn from_json(text: &str) -> Result<Self, LedgerError> {
        let payload: serde_json::Value = serde_json::from_str(text)
            .map_err(|e| LedgerError(format!("ledger is not valid JSON: {e}")))?;
        let Some(obj) = payload.as_object() else {
            return Err(LedgerError(
                "ledger version is missing or unsupported".to_string(),
            ));
        };
        if obj.get("version").and_then(|v| v.as_str()) != Some(LEDGER_VERSION) {
            return Err(LedgerError(
                "ledger version is missing or unsupported".to_string(),
            ));
        }
        let Some(entries) = obj.get("hypotheses").and_then(|v| v.as_array()) else {
            return Err(LedgerError("ledger hypotheses must be a list".to_string()));
        };

        let mut parsed = Vec::with_capacity(entries.len());
        for entry in entries {
            parsed.push(parse_hypothesis_value(entry)?);
        }
        Self::from_hypotheses(parsed)
    }
}

/// Rejects an entry whose ID does not match its content, or whose status lacks what the
/// transition rules require to reach it.
fn check_invariants(item: &Hypothesis) -> Result<(), LedgerError> {
    let refuse = |message: &str| Err(LedgerError(message.to_string()));
    if item.id != hypothesis_id(&item.build_hash, item.kind, &item.subject) {
        return Err(LedgerError(format!(
            "hypothesis id {} does not match its content",
            item.id
        )));
    }
    if item
        .falsification_attempts
        .iter()
        .any(|a| a.would_disprove.trim().is_empty() || a.result.trim().is_empty())
    {
        return refuse("falsification_attempts must be a list of {would_disprove, result}");
    }
    match item.status {
        HypothesisStatus::Holds
            if item.falsification_attempts.is_empty() || item.evidence.is_empty() =>
        {
            refuse("a holds hypothesis needs a falsification attempt and evidence")
        }
        HypothesisStatus::Broken if item.evidence.is_empty() => {
            refuse("a broken hypothesis needs evidence")
        }
        HypothesisStatus::Investigating if item.permission.trim().is_empty() => {
            refuse("an investigating hypothesis needs a recorded permission")
        }
        _ => Ok(()),
    }
}

/// Python's `json.dumps` default (`ensure_ascii`) writes everything outside `' '..='~'` as
/// UTF-16 `\uXXXX` escapes. `serde_json` already escapes C0 controls the same way, so only DEL
/// and non-ASCII are left; in rendered JSON those occur only inside strings.
fn escape_non_ascii(json: &str) -> String {
    let mut out = String::with_capacity(json.len());
    for c in json.chars() {
        if c < '\u{7f}' {
            out.push(c);
        } else {
            let mut units = [0u16; 2];
            for unit in c.encode_utf16(&mut units) {
                out.push_str(&format!("\\u{unit:04x}"));
            }
        }
    }
    out
}

fn require_string(
    obj: &serde_json::Map<String, serde_json::Value>,
    key: &str,
) -> Result<String, LedgerError> {
    obj.get(key)
        .and_then(|v| v.as_str())
        .map(ToString::to_string)
        .ok_or_else(|| LedgerError(format!("hypothesis field {key} must be a string")))
}

fn require_string_list(
    obj: &serde_json::Map<String, serde_json::Value>,
    key: &str,
) -> Result<Vec<String>, LedgerError> {
    let Some(arr) = obj.get(key).and_then(|v| v.as_array()) else {
        return Err(LedgerError(format!(
            "hypothesis field {key} must be a list of strings"
        )));
    };
    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        let Some(s) = item.as_str() else {
            return Err(LedgerError(format!(
                "hypothesis field {key} must be a list of strings"
            )));
        };
        out.push(s.to_string());
    }
    Ok(out)
}

fn parse_hypothesis_value(value: &serde_json::Value) -> Result<Hypothesis, LedgerError> {
    let Some(obj) = value.as_object() else {
        return Err(LedgerError("each hypothesis must be an object".to_string()));
    };
    let id = require_string(obj, "id")?;
    let build_hash = require_string(obj, "build_hash")?;
    let kind_raw = require_string(obj, "kind")?;
    let subject = require_string(obj, "subject")?;
    let statement = require_string(obj, "statement")?;
    let status_raw = require_string(obj, "status")?;
    let permission = require_string(obj, "permission")?;

    let status = HypothesisStatus::parse(&status_raw)?;
    let kind = HypothesisKind::parse(&kind_raw)?;
    let Some(attempts_arr) = obj.get("falsification_attempts").and_then(|v| v.as_array()) else {
        return Err(LedgerError(
            "falsification_attempts must be a list of {would_disprove, result}".to_string(),
        ));
    };
    let mut attempts = Vec::with_capacity(attempts_arr.len());
    for entry in attempts_arr {
        let Some(aobj) = entry.as_object() else {
            return Err(LedgerError(
                "falsification_attempts must be a list of {would_disprove, result}".to_string(),
            ));
        };
        if aobj.len() != 2 || !aobj.contains_key("would_disprove") || !aobj.contains_key("result") {
            return Err(LedgerError(
                "falsification_attempts must be a list of {would_disprove, result}".to_string(),
            ));
        }
        let Some(would_disprove) = aobj.get("would_disprove").and_then(|v| v.as_str()) else {
            return Err(LedgerError(
                "falsification_attempts must be a list of {would_disprove, result}".to_string(),
            ));
        };
        let Some(result) = aobj.get("result").and_then(|v| v.as_str()) else {
            return Err(LedgerError(
                "falsification_attempts must be a list of {would_disprove, result}".to_string(),
            ));
        };
        attempts.push(FalsificationAttempt {
            would_disprove: would_disprove.to_string(),
            result: result.to_string(),
        });
    }

    let evidence = require_string_list(obj, "evidence")?;
    let history = require_string_list(obj, "history")?;

    Ok(Hypothesis {
        id,
        build_hash,
        kind,
        subject,
        statement,
        status,
        permission,
        falsification_attempts: attempts,
        evidence,
        history,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adversarial_falsification_and_reopen_invariants_fail_closed() {
        let mut ledger = HypothesisLedger::new();
        let build = "12fe6958abcdef0123456789";

        // Empty build is never clear for promotion.
        assert_eq!(ledger.promotion_blockers(build).len(), 1);

        let created = ledger
            .add_findings(
                build,
                &[
                    DiffFindingInput {
                        classification: "matched".to_string(),
                        class_name: "Duel".to_string(),
                        method_name: "GetRound".to_string(),
                        detail: "unchanged".to_string(),
                    },
                    DiffFindingInput {
                        classification: "candidate".to_string(),
                        class_name: "Duel".to_string(),
                        method_name: "ReadCombatants".to_string(),
                        detail: "body hash changed".to_string(),
                    },
                ],
            )
            .expect("add_findings");
        assert_eq!(created.len(), 1);
        let id = created[0].id.clone();

        // Re-adding is idempotent.
        let dup = ledger
            .add_findings(
                build,
                &[DiffFindingInput {
                    classification: "candidate".to_string(),
                    class_name: "Duel".to_string(),
                    method_name: "ReadCombatants".to_string(),
                    detail: "body hash changed again".to_string(),
                }],
            )
            .expect("idempotent re-add");
        assert!(dup.is_empty());

        // Never returns work unless permitted == true.
        assert!(ledger.next_investigations(false, Some(build)).is_empty());
        assert_eq!(ledger.next_investigations(true, Some(build)).len(), 1);

        // Blank permission rejected.
        assert!(ledger.start_investigation(&id, "   ").is_err());
        ledger
            .start_investigation(&id, "owner-offline-review")
            .expect("start");

        // Cannot confirm Holds without falsification attempt.
        assert!(ledger.resolve_holds(&id, "looks good").is_err());

        ledger
            .record_falsification_attempt(
                &id,
                "combatant vector stride shifts by != +8",
                "decompile verified exact +8 shift across all 3 callers",
            )
            .expect("falsification");
        ledger
            .resolve_holds(&id, "paired offline fixture passed")
            .expect("holds");
        assert!(ledger.promotion_blockers(build).is_empty());

        // Reopen clears permission & falsification attempts and restores blocker.
        ledger
            .reopen(&id, "later trace disagreed on round 3")
            .expect("reopen");
        let h = ledger.get(&id).expect("get");
        assert_eq!(h.status, HypothesisStatus::Open);
        assert!(h.permission.is_empty());
        assert!(h.falsification_attempts.is_empty());
        assert_eq!(ledger.promotion_blockers(build).len(), 1);

        // JSON round-trip preserves exact state.
        let raw = ledger.to_json().expect("to_json");
        let reloaded = HypothesisLedger::from_json(&raw).expect("from_json");
        assert_eq!(reloaded, ledger);
    }

    #[test]
    fn from_json_rejects_tampered_id_and_unfalsified_holds() {
        let mut ledger = HypothesisLedger::new();
        let build = "deadbeef0000";
        let created = ledger
            .add_findings(
                build,
                &[DiffFindingInput {
                    classification: "removed".to_string(),
                    class_name: "Window".to_string(),
                    method_name: "LegacyRead".to_string(),
                    detail: "absent".to_string(),
                }],
            )
            .expect("add");
        let raw = ledger.to_json().expect("json");

        // Tamper status directly to "holds" without falsification attempt -> rejected.
        let tampered_holds = raw.replace("\"status\": \"open\"", "\"status\": \"holds\"");
        assert!(HypothesisLedger::from_json(&tampered_holds).is_err());

        // The in-memory constructor refuses the same states as the parser.
        let mut unearned = created[0].clone();
        unearned.status = HypothesisStatus::Holds;
        assert!(HypothesisLedger::from_hypotheses([unearned]).is_err());
        let mut renamed = created[0].clone();
        renamed.subject.push('x');
        assert!(HypothesisLedger::from_hypotheses([renamed]).is_err());
        assert!(HypothesisLedger::from_hypotheses([created[0].clone()]).is_ok());

        // Tamper ID -> rejected.
        let tampered_id = raw.replace(&created[0].id, "000000000000");
        assert!(HypothesisLedger::from_json(&tampered_id).is_err());
    }
}
