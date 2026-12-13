#![forbid(unsafe_code)]
//! `layout_candidate`: Offline candidate memory-layout patch generator for Wizard101 build
//! re-alignment (`PROP-W101-BUILD-REALIGN-01`, Slice S3).
//!
//! Consumes an offline `wiztype`-style JSON type dump and a reviewed layout JSON document,
//! computes per-field offset deltas with source-digest provenance, and stages a digest-bound
//! [`CandidatePatchSet`] (from `maelstrom-core::virtual_patch`).
//!
//! ## Safety & Authority Boundaries
//! - Performs **zero** live process reads, game-file writes, or allowlist promotions.
//! - Uses zero external JSON runtime dependencies inside `maelstrom-w101` (bounded recursive
//!   RFC-8259 parser capped at [`MAX_JSON_DEPTH`] to prevent stack exhaustion on adversarial inputs).
//! - Every proposed offset delta remains an unapplied in-memory `Candidate` until an explicit
//!   human [`ReviewSelection`] approving its exact `hunk_digest` is passed to
//!   [`apply_approved_layout_patch`] (which delegates to
//!   [`ReviewSelection::apply_approved_to_content`] and refuses a partial move to a new build).
//! - Any shifted or missing reviewed field emits [`CardRecheckVerdict::DowngradeToNeedsRecheck`]
//!   so downstream decoders/cards stay degraded until reviewed AND backed by paired live evidence.
//! - A reviewed field whose type name differs in the dump also downgrades, even at the same offset.
//!   The verdict is advisory: no decoder or card reads it yet.
//! - A field the dump reports twice with different values is treated as missing.
//! - Missing fields in the type dump are reported explicitly in `missing_fields` and NEVER
//!   fabricated as offset `0`.

use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "w101.memory.layout-candidate",
        inputs: &["type-dump", "reviewed-layout"],
        outputs: &["layout-patch-proposal"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

use alloc::collections::{BTreeMap, BTreeSet};
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use maelstrom_core::conformal_drift::CardRecheckVerdict;
use maelstrom_core::virtual_patch::{
    sha256_hex, CandidateHunkSpec, CandidatePatchSet, PatchProvenance, ReviewSelection,
    VirtualPatchError,
};
use serde::{Deserialize, Serialize};

/// Generator identifier embedded in [`PatchProvenance::generator_id`].
pub const LAYOUT_CANDIDATE_GENERATOR_ID: &str = "w101_layout_candidate_v1";

/// Target workspace slug bound in [`PatchProvenance::target_workspace_slug`].
pub const W101_WORKSPACE_SLUG: &str = "w101";

/// Hard nesting limit for the minimal JSON parser so deeply nested inputs fail closed.
pub const MAX_JSON_DEPTH: usize = 32;

/// Reviewed offset record for one tracked struct field inside a canonical layout document.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewedFieldOffset {
    pub offset: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub type_name: Option<String>,
}

/// Reviewed baseline layout document keyed by `"ClassName::field_name"`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewedLayoutDocument {
    pub build_hash: String,
    pub fields: BTreeMap<String, ReviewedFieldOffset>,
}

/// Observed field entry extracted from an offline `wiztype` JSON dump.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WiztypeFieldEntry {
    pub offset: u64,
    pub type_name: Option<String>,
}

/// Per-field delta and provenance emitted when comparing a reviewed layout against a type dump.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FieldOffsetDelta {
    pub field_key: String,
    pub old_offset: u64,
    pub new_offset: u64,
    pub delta_bytes: i64,
    pub dump_type_name: Option<String>,
    pub source_dump_digest: String,
    pub provenance_note: String,
}

/// Complete offline candidate layout proposal bound by SHA-256 digests.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LayoutCandidateProposal {
    pub reviewed_build_hash: String,
    pub candidate_build_hash: String,
    pub layout_file_path: String,
    pub source_dump_digest: String,
    pub deltas: Vec<FieldOffsetDelta>,
    pub missing_fields: Vec<String>,
    pub unchanged_fields: Vec<String>,
    /// Reviewed fields whose dump type name differs from the reviewed one (offset moved or not).
    pub retyped_fields: Vec<String>,
    /// Index in `patch_set.hunks` of the candidate `build_hash` update hunk, if emitted.
    /// Emitted only when `candidate_build_hash != reviewed_build_hash`, at least one field shifted,
    /// and zero tracked fields are missing or retyped. It and every shifted field hunk must be
    /// approved together.
    pub build_hash_hunk_index: Option<usize>,
    pub recheck_verdict: CardRecheckVerdict,
    pub patch_set: CandidatePatchSet,
}

#[derive(Debug, Clone, PartialEq)]
enum JsonVal {
    Null,
    Bool(bool),
    UInt(u64),
    OtherNumber,
    Str(String),
    Array(Vec<JsonVal>),
    Object(BTreeMap<String, JsonVal>),
}

impl JsonVal {
    fn as_object(&self) -> Option<&BTreeMap<String, JsonVal>> {
        match self {
            Self::Object(m) => Some(m),
            _ => None,
        }
    }

    fn as_array(&self) -> Option<&[JsonVal]> {
        match self {
            Self::Array(a) => Some(a),
            _ => None,
        }
    }

    fn as_str(&self) -> Option<&str> {
        match self {
            Self::Str(s) => Some(s.as_str()),
            _ => None,
        }
    }

    fn as_u64(&self) -> Option<u64> {
        match self {
            Self::UInt(n) => Some(*n),
            _ => None,
        }
    }
}

struct JsonParser<'a> {
    text: &'a str,
    src: &'a [u8],
    pos: usize,
}

impl<'a> JsonParser<'a> {
    fn new(text: &'a str) -> Self {
        Self {
            text,
            src: text.as_bytes(),
            pos: 0,
        }
    }

    fn skip_ws(&mut self) {
        while self.pos < self.src.len()
            && matches!(self.src[self.pos], b' ' | b'\t' | b'\r' | b'\n')
        {
            self.pos += 1;
        }
    }

    fn peek(&self) -> Option<u8> {
        self.src.get(self.pos).copied()
    }

    fn parse_root(text: &'a str) -> Result<JsonVal, String> {
        let mut p = Self::new(text);
        let val = p.parse_value(0)?;
        p.skip_ws();
        if p.pos != p.src.len() {
            return Err(format!("unexpected trailing content at byte {}", p.pos));
        }
        Ok(val)
    }

    fn parse_value(&mut self, depth: usize) -> Result<JsonVal, String> {
        if depth > MAX_JSON_DEPTH {
            return Err("json nesting exceeds MAX_JSON_DEPTH".to_string());
        }
        self.skip_ws();
        match self.peek() {
            Some(b'{') => self.parse_object(depth + 1),
            Some(b'[') => self.parse_array(depth + 1),
            Some(b'"') => self.parse_string().map(JsonVal::Str),
            Some(b't') => self.consume_literal(b"true", JsonVal::Bool(true)),
            Some(b'f') => self.consume_literal(b"false", JsonVal::Bool(false)),
            Some(b'n') => self.consume_literal(b"null", JsonVal::Null),
            Some(b'-' | b'0'..=b'9') => self.parse_number(),
            Some(c) => Err(format!("unexpected byte 0x{c:02X} at {}", self.pos)),
            None => Err("unexpected end of json input".to_string()),
        }
    }

    fn consume_literal(&mut self, lit: &[u8], out: JsonVal) -> Result<JsonVal, String> {
        if self.src.get(self.pos..self.pos + lit.len()) == Some(lit) {
            self.pos += lit.len();
            Ok(out)
        } else {
            Err(format!("invalid literal at byte {}", self.pos))
        }
    }

    fn parse_string(&mut self) -> Result<String, String> {
        if self.peek() != Some(b'"') {
            return Err(format!("expected '\"' at byte {}", self.pos));
        }
        self.pos += 1;
        let mut out = String::new();
        while self.pos < self.src.len() {
            let b = self.src[self.pos];
            self.pos += 1;
            if b == b'"' {
                return Ok(out);
            }
            if b == b'\\' {
                let esc = *self
                    .src
                    .get(self.pos)
                    .ok_or_else(|| "unterminated escape sequence".to_string())?;
                self.pos += 1;
                match esc {
                    b'"' => out.push('"'),
                    b'\\' => out.push('\\'),
                    b'/' => out.push('/'),
                    b'b' => out.push('\u{0008}'),
                    b'f' => out.push('\u{000C}'),
                    b'n' => out.push('\n'),
                    b'r' => out.push('\r'),
                    b't' => out.push('\t'),
                    b'u' => {
                        let hex_slice = self
                            .src
                            .get(self.pos..self.pos + 4)
                            .ok_or_else(|| "truncated \\u escape".to_string())?;
                        let hex_str = core::str::from_utf8(hex_slice)
                            .map_err(|_| "invalid utf8 in \\u escape".to_string())?;
                        let code = u32::from_str_radix(hex_str, 16)
                            .map_err(|_| "invalid hex in \\u escape".to_string())?;
                        let ch = char::from_u32(code)
                            .ok_or_else(|| "invalid unicode scalar in \\u escape".to_string())?;
                        out.push(ch);
                        self.pos += 4;
                    }
                    other => return Err(format!("invalid escape \\0x{other:02X}")),
                }
            } else if b < 0x20 {
                return Err(format!("unescaped control byte 0x{b:02X} in string"));
            } else {
                // Rewind 1 byte and decode one scalar; the input is already valid UTF-8.
                let start = self.pos - 1;
                let ch = self
                    .text
                    .get(start..)
                    .and_then(|rest| rest.chars().next())
                    .ok_or_else(|| "invalid utf8 in json string".to_string())?;
                out.push(ch);
                self.pos = start + ch.len_utf8();
            }
        }
        Err("unterminated json string".to_string())
    }

    fn parse_number(&mut self) -> Result<JsonVal, String> {
        let start = self.pos;
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        let digits_start = self.pos;
        while self.pos < self.src.len() && self.src[self.pos].is_ascii_digit() {
            self.pos += 1;
        }
        if self.pos == digits_start {
            return Err(format!("invalid number at byte {start}"));
        }
        let mut is_float = false;
        if self.peek() == Some(b'.') {
            is_float = true;
            self.pos += 1;
            let frac_start = self.pos;
            while self.pos < self.src.len() && self.src[self.pos].is_ascii_digit() {
                self.pos += 1;
            }
            if self.pos == frac_start {
                return Err(format!("invalid fractional number at byte {start}"));
            }
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            is_float = true;
            self.pos += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.pos += 1;
            }
            let exp_start = self.pos;
            while self.pos < self.src.len() && self.src[self.pos].is_ascii_digit() {
                self.pos += 1;
            }
            if self.pos == exp_start {
                return Err(format!("invalid exponent at byte {start}"));
            }
        }
        let slice = core::str::from_utf8(&self.src[start..self.pos])
            .map_err(|_| "invalid utf8 in number".to_string())?;
        if !is_float && !slice.starts_with('-') {
            if let Ok(u) = slice.parse::<u64>() {
                return Ok(JsonVal::UInt(u));
            }
        }
        Ok(JsonVal::OtherNumber)
    }

    fn parse_array(&mut self, depth: usize) -> Result<JsonVal, String> {
        self.pos += 1; // '['
        let mut items = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b']') {
            self.pos += 1;
            return Ok(JsonVal::Array(items));
        }
        loop {
            items.push(self.parse_value(depth)?);
            self.skip_ws();
            match self.peek() {
                Some(b',') => {
                    self.pos += 1;
                }
                Some(b']') => {
                    self.pos += 1;
                    return Ok(JsonVal::Array(items));
                }
                _ => return Err(format!("expected ',' or ']' at byte {}", self.pos)),
            }
        }
    }

    fn parse_object(&mut self, depth: usize) -> Result<JsonVal, String> {
        self.pos += 1; // '{'
        let mut map = BTreeMap::new();
        self.skip_ws();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return Ok(JsonVal::Object(map));
        }
        loop {
            self.skip_ws();
            let key = self.parse_string()?;
            self.skip_ws();
            if self.peek() != Some(b':') {
                return Err(format!("expected ':' at byte {}", self.pos));
            }
            self.pos += 1;
            let val = self.parse_value(depth)?;
            if map.insert(key, val).is_some() {
                return Err(format!("duplicate object key before byte {}", self.pos));
            }
            self.skip_ws();
            match self.peek() {
                Some(b',') => {
                    self.pos += 1;
                }
                Some(b'}') => {
                    self.pos += 1;
                    return Ok(JsonVal::Object(map));
                }
                _ => return Err(format!("expected ',' or '}}' at byte {}", self.pos)),
            }
        }
    }
}

fn json_escape_str(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len() + 2);
    out.push('"');
    for ch in raw.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn serialize_field_offset_compact(entry: &ReviewedFieldOffset) -> String {
    let mut parts = Vec::new();
    parts.push(format!("\"offset\":{}", entry.offset));
    if let Some(sz) = entry.size {
        parts.push(format!("\"size\":{sz}"));
    }
    if let Some(tn) = entry.type_name.as_deref() {
        parts.push(format!("\"type_name\":{}", json_escape_str(tn)));
    }
    format!("{{{}}}", parts.join(","))
}

/// Parses a reviewed layout JSON document (`{"build_hash": "...", "fields": {...}}`).
pub fn parse_reviewed_layout_json(raw_json: &str) -> Result<ReviewedLayoutDocument, String> {
    let val = JsonParser::parse_root(raw_json)
        .map_err(|e| format!("invalid reviewed layout json: {e}"))?;
    let Some(root) = val.as_object() else {
        return Err("reviewed layout root must be a JSON object".to_string());
    };
    let build_hash = root
        .get("build_hash")
        .and_then(JsonVal::as_str)
        .ok_or_else(|| "reviewed layout missing string build_hash".to_string())?
        .to_string();
    let fields_obj = root
        .get("fields")
        .and_then(JsonVal::as_object)
        .ok_or_else(|| "reviewed layout missing object fields".to_string())?;

    let mut fields = BTreeMap::new();
    for (k, v) in fields_obj {
        let Some(fobj) = v.as_object() else {
            return Err(format!("reviewed layout field '{k}' must be an object"));
        };
        let offset = fobj
            .get("offset")
            .and_then(JsonVal::as_u64)
            .ok_or_else(|| format!("reviewed layout field '{k}' missing integer offset"))?;
        let size = fobj.get("size").and_then(JsonVal::as_u64);
        let type_name = fobj
            .get("type_name")
            .and_then(JsonVal::as_str)
            .map(ToString::to_string);
        fields.insert(
            k.clone(),
            ReviewedFieldOffset {
                offset,
                size,
                type_name,
            },
        );
    }
    Ok(ReviewedLayoutDocument { build_hash, fields })
}

/// Parses an offline `wiztype` JSON dump into a normalized `"ClassName::field" -> WiztypeFieldEntry` map.
///
/// Accepted shapes (the first two are what upstream `wiztype`'s `type_dump.py` writes):
/// 1. v2: `{"version": 2, "classes": {"<hash>": {"name": "ClassName", "properties": {...}}}}`
/// 2. v1: `{"ClassName": {"bases": [], "hash": 1, "properties": {"field": {"offset": 128, "type": "..."}}}}`
/// 3. `{"types": [{"name": "ClassName", "fields": [{"name": "field", "offset": 128, "type": "..."}]}]}`
/// 4. Flat `{"ClassName": {"field": 128}}` or `{"ClassName": {"field": {"offset": 128, "type": "..."}}}`
///
/// A key reported twice with different values is dropped, so it reads as missing.
/// Fails closed if the JSON is malformed or yields zero usable field entries.
pub fn parse_wiztype_dump(raw_json: &str) -> Result<BTreeMap<String, WiztypeFieldEntry>, String> {
    let val = JsonParser::parse_root(raw_json).map_err(|e| format!("invalid wiztype json: {e}"))?;
    let Some(root) = val.as_object() else {
        return Err("wiztype dump root must be a JSON object".to_string());
    };

    let mut out = DumpFields::default();

    if let Some(classes) = root.get("classes").and_then(JsonVal::as_object) {
        if root.get("version").is_some_and(|v| v.as_u64() != Some(2)) {
            return Err("only wiztype v1 and v2 dumps are supported".to_string());
        }
        for (key, class_val) in classes {
            let Some(class) = class_val.as_object() else {
                continue;
            };
            let class_name = class.get("name").and_then(JsonVal::as_str).unwrap_or(key);
            if let Some(props) = class
                .get("properties")
                .or_else(|| class.get("fields"))
                .and_then(JsonVal::as_object)
            {
                insert_field_map(class_name, props, &mut out);
            }
        }
    } else if let Some(types) = root.get("types").and_then(JsonVal::as_array) {
        for ty in types {
            let Some(ty_obj) = ty.as_object() else {
                continue;
            };
            let Some(class_name) = ty_obj.get("name").and_then(JsonVal::as_str) else {
                continue;
            };
            if let Some(fields) = ty_obj.get("fields").and_then(JsonVal::as_array) {
                for f in fields {
                    let Some(f_obj) = f.as_object() else {
                        continue;
                    };
                    let Some(fname) = f_obj.get("name").and_then(JsonVal::as_str) else {
                        continue;
                    };
                    if let Some(offset) = f_obj.get("offset").and_then(JsonVal::as_u64) {
                        out.insert(class_name, fname, offset, type_name_of(f_obj));
                    }
                }
            }
        }
    } else {
        for (class_name, class_val) in root {
            if let Some(class) = class_val.as_object() {
                // wiztype v1 nests fields under "properties" beside "bases" and "hash".
                let fields = class
                    .get("properties")
                    .and_then(JsonVal::as_object)
                    .filter(|props| !props.contains_key("offset"))
                    .unwrap_or(class);
                insert_field_map(class_name, fields, &mut out);
            }
        }
    }

    for key in &out.conflicting {
        out.fields.remove(key);
    }
    if out.fields.is_empty() {
        return Err("wiztype dump contained zero parseable field offsets".to_string());
    }
    Ok(out.fields)
}

#[derive(Default)]
struct DumpFields {
    fields: BTreeMap<String, WiztypeFieldEntry>,
    conflicting: BTreeSet<String>,
}

impl DumpFields {
    fn insert(&mut self, class_name: &str, field: &str, offset: u64, type_name: Option<String>) {
        let key = format!("{class_name}::{field}");
        let entry = WiztypeFieldEntry { offset, type_name };
        if self
            .fields
            .insert(key.clone(), entry.clone())
            .is_some_and(|previous| previous != entry)
        {
            self.conflicting.insert(key);
        }
    }
}

fn type_name_of(obj: &BTreeMap<String, JsonVal>) -> Option<String> {
    obj.get("type")
        .or_else(|| obj.get("type_name"))
        .and_then(JsonVal::as_str)
        .map(ToString::to_string)
}

fn insert_field_map(
    class_name: &str,
    fields_map: &BTreeMap<String, JsonVal>,
    out: &mut DumpFields,
) {
    for (field_name, field_val) in fields_map {
        if let Some(offset) = field_val.as_u64() {
            out.insert(class_name, field_name, offset, None);
        } else if let Some(obj) = field_val.as_object() {
            if let Some(offset) = obj.get("offset").and_then(JsonVal::as_u64) {
                out.insert(class_name, field_name, offset, type_name_of(obj));
            }
        }
    }
}

/// Renders a canonical pretty-printed layout JSON where each field entry has a deterministic
/// single-match block so per-field candidate hunks stay cleanly reviewable and independently
/// approvable via [`ReviewSelection`].
pub fn render_canonical_layout_json(doc: &ReviewedLayoutDocument) -> String {
    let mut lines = Vec::new();
    lines.push("{".to_string());
    lines.push(format!(
        "  \"build_hash\": {},",
        json_escape_str(&doc.build_hash)
    ));
    lines.push("  \"fields\": {".to_string());
    let total = doc.fields.len();
    for (idx, (key, entry)) in doc.fields.iter().enumerate() {
        let key_lit = json_escape_str(key);
        let val_lit = serialize_field_offset_compact(entry);
        let comma = if idx + 1 < total { "," } else { "" };
        lines.push(format!("    {key_lit}: {val_lit}{comma}"));
    }
    lines.push("  }".to_string());
    lines.push("}".to_string());
    format!("{}\n", lines.join("\n"))
}

/// Generates a digest-bound [`LayoutCandidateProposal`] comparing `reviewed_layout_raw` against
/// an offline `wiztype_dump_raw` JSON dump.
///
/// Fails closed if `candidate_build_hash` is blank, either JSON input is invalid, or the dump
/// contains zero parseable field offsets. Never mutates any file or allowlist.
pub fn propose_layout_candidate(
    layout_file_path: &str,
    candidate_build_hash: &str,
    reviewed_layout_raw: &str,
    wiztype_dump_raw: &str,
) -> Result<LayoutCandidateProposal, String> {
    if candidate_build_hash.trim().is_empty() {
        return Err("candidate_build_hash must not be empty".to_string());
    }
    let reviewed = parse_reviewed_layout_json(reviewed_layout_raw)?;
    if reviewed.fields.is_empty() {
        return Err("reviewed layout contains zero tracked fields".to_string());
    }

    let dump_fields = parse_wiztype_dump(wiztype_dump_raw)?;
    let source_dump_digest = sha256_hex(wiztype_dump_raw.as_bytes());
    let base_layout_digest = sha256_hex(reviewed_layout_raw.as_bytes());

    let mut deltas = Vec::new();
    let mut missing_fields = Vec::new();
    let mut unchanged_fields = Vec::new();
    let mut retyped_fields = Vec::new();
    let mut specs = Vec::new();

    for (field_key, old_entry) in &reviewed.fields {
        let Some(observed) = dump_fields.get(field_key) else {
            missing_fields.push(field_key.clone());
            continue;
        };
        let retyped = matches!(
            (&old_entry.type_name, &observed.type_name),
            (Some(reviewed), Some(seen)) if reviewed != seen
        );
        if retyped {
            retyped_fields.push(field_key.clone());
        }
        if observed.offset == old_entry.offset {
            if !retyped {
                unchanged_fields.push(field_key.clone());
            }
            continue;
        }
        let delta_bytes = (observed.offset as i128 - old_entry.offset as i128)
            .clamp(i64::MIN as i128, i64::MAX as i128) as i64;
        let sign = if delta_bytes >= 0 { "+" } else { "" };
        let provenance_note = format!(
            "wiztype dump {} shifted {} from 0x{:X} ({}) to 0x{:X} ({}) [{}{} bytes] for candidate build {}",
            &source_dump_digest[..12],
            field_key,
            old_entry.offset,
            old_entry.offset,
            observed.offset,
            observed.offset,
            sign,
            delta_bytes,
            candidate_build_hash.trim(),
        );

        let key_lit = json_escape_str(field_key);
        let old_val_lit = serialize_field_offset_compact(old_entry);
        let mut next_entry = old_entry.clone();
        next_entry.offset = observed.offset;
        let new_val_lit = serialize_field_offset_compact(&next_entry);

        let search_block = format!("{key_lit}: {old_val_lit}");
        let replace_block = format!("{key_lit}: {new_val_lit}");

        specs.push(CandidateHunkSpec {
            file_path: layout_file_path.to_string(),
            base_digest: Some(base_layout_digest.clone()),
            search_block,
            replace_block,
            rationale: provenance_note.clone(),
        });

        deltas.push(FieldOffsetDelta {
            field_key: field_key.clone(),
            old_offset: old_entry.offset,
            new_offset: observed.offset,
            delta_bytes,
            dump_type_name: observed.type_name.clone(),
            source_dump_digest: source_dump_digest.clone(),
            provenance_note,
        });
    }

    let candidate_hash = candidate_build_hash.trim();
    let mut build_hash_hunk_index = None;
    if !deltas.is_empty()
        && missing_fields.is_empty()
        && retyped_fields.is_empty()
        && candidate_hash != reviewed.build_hash
    {
        let old_hash_block = format!("\"build_hash\": {}", json_escape_str(&reviewed.build_hash));
        let new_hash_block = format!("\"build_hash\": {}", json_escape_str(candidate_hash));
        build_hash_hunk_index = Some(specs.len());
        specs.push(CandidateHunkSpec {
            file_path: layout_file_path.to_string(),
            base_digest: Some(base_layout_digest.clone()),
            search_block: old_hash_block,
            replace_block: new_hash_block,
            rationale: format!(
                "update layout build_hash metadata from {} to {} once all {} shifted field hunk(s) are explicitly approved (writes no build allowlist)",
                reviewed.build_hash,
                candidate_hash,
                deltas.len()
            ),
        });
    }

    let recheck_verdict =
        if deltas.is_empty() && missing_fields.is_empty() && retyped_fields.is_empty() {
            CardRecheckVerdict::Stable
        } else {
            CardRecheckVerdict::DowngradeToNeedsRecheck
        };

    let provenance = PatchProvenance {
        generator_id: LAYOUT_CANDIDATE_GENERATOR_ID.to_string(),
        source_trace_digest: source_dump_digest.clone(),
        target_workspace_slug: W101_WORKSPACE_SLUG.to_string(),
    };
    let patch_set = CandidatePatchSet::build(provenance, specs)
        .map_err(|e| format!("build layout CandidatePatchSet: {e:?}"))?;

    Ok(LayoutCandidateProposal {
        reviewed_build_hash: reviewed.build_hash,
        candidate_build_hash: candidate_hash.to_string(),
        layout_file_path: layout_file_path.to_string(),
        source_dump_digest,
        deltas,
        missing_fields,
        unchanged_fields,
        retyped_fields,
        build_hash_hunk_index,
        recheck_verdict,
        patch_set,
    })
}

/// Applies ONLY explicitly [`maelstrom_core::virtual_patch::ReviewDisposition::Approved`] hunks
/// from `proposal.patch_set` to `current_layout_raw` via
/// [`ReviewSelection::apply_approved_to_content`].
///
/// When the candidate build hash differs from the reviewed one, offsets and `build_hash` change
/// together or not at all: the result must carry the candidate hash and every shifted offset,
/// otherwise this fails closed. A proposal with missing or retyped fields emits no `build_hash`
/// hunk, so none of its hunks can be applied. A same-build correction keeps per-field approval.
/// Returns `Ok(None)` when no hunk is approved.
pub fn apply_approved_layout_patch(
    proposal: &LayoutCandidateProposal,
    current_layout_raw: &str,
    selection: &ReviewSelection,
) -> Result<Option<String>, VirtualPatchError> {
    let applied = selection.apply_approved_to_content(
        &proposal.patch_set,
        &proposal.layout_file_path,
        Some(current_layout_raw),
    )?;
    let Some(updated) = applied else {
        return Ok(None);
    };
    if proposal.candidate_build_hash == proposal.reviewed_build_hash {
        return Ok(Some(updated));
    }
    let complete = parse_reviewed_layout_json(&updated).is_ok_and(|doc| {
        doc.build_hash == proposal.candidate_build_hash
            && proposal.deltas.iter().all(|delta| {
                doc.fields
                    .get(&delta.field_key)
                    .is_some_and(|field| field.offset == delta.new_offset)
            })
    });
    if !complete {
        return Err(VirtualPatchError::InvalidHunkAnchor {
            patch_index: proposal.build_hash_hunk_index.unwrap_or(0),
            reason: "a new build's offsets and build_hash must be approved together, with no missing or retyped fields".to_string(),
        });
    }
    Ok(Some(updated))
}

#[cfg(test)]
mod tests {
    use super::*;
    use maelstrom_core::virtual_patch::{ReviewDecision, ReviewDisposition};

    fn sample_reviewed_layout() -> (ReviewedLayoutDocument, String) {
        let mut fields = BTreeMap::new();
        fields.insert(
            "Duel::round_number".to_string(),
            ReviewedFieldOffset {
                offset: 0x48,
                size: Some(4),
                type_name: Some("int".to_string()),
            },
        );
        fields.insert(
            "Duel::combatants_vec".to_string(),
            ReviewedFieldOffset {
                offset: 0x120,
                size: Some(24),
                type_name: Some("std::vector<CombatParticipant*>".to_string()),
            },
        );
        fields.insert(
            "ActorBody::position_x".to_string(),
            ReviewedFieldOffset {
                offset: 0x5C,
                size: Some(4),
                type_name: Some("float".to_string()),
            },
        );
        let doc = ReviewedLayoutDocument {
            build_hash: "7c889900reviewed".to_string(),
            fields,
        };
        let raw = render_canonical_layout_json(&doc);
        // Cross-check rendered layout against serde_json dev-dependency.
        let roundtrip: ReviewedLayoutDocument =
            serde_json::from_str(&raw).expect("serde_json parses rendered layout");
        assert_eq!(roundtrip, doc);
        (doc, raw)
    }

    #[test]
    fn uniform_plus_eight_combat_shift_requires_explicit_review_selection_before_apply() {
        let (_doc, layout_raw) = sample_reviewed_layout();
        let wiztype_dump = r#"{
            "classes": {
                "Duel": {
                    "properties": {
                        "round_number": { "offset": 80, "type": "int" },
                        "combatants_vec": { "offset": 296, "type": "std::vector<CombatParticipant*>" }
                    }
                },
                "ActorBody": {
                    "properties": {
                        "position_x": { "offset": 92, "type": "float" }
                    }
                }
            }
        }"#;

        let proposal = propose_layout_candidate(
            "games/w101/reviewed_layout.json",
            "12fe6958candidate",
            &layout_raw,
            wiztype_dump,
        )
        .expect("propose layout");

        assert_eq!(
            proposal.recheck_verdict,
            CardRecheckVerdict::DowngradeToNeedsRecheck
        );
        assert_eq!(proposal.deltas.len(), 2);
        assert!(proposal.deltas.iter().all(|d| d.delta_bytes == 8));
        assert_eq!(proposal.unchanged_fields, vec!["ActorBody::position_x"]);
        assert!(proposal.missing_fields.is_empty());
        assert_eq!(proposal.build_hash_hunk_index, Some(2));
        assert_eq!(proposal.patch_set.hunks.len(), 3);
        assert!(proposal.patch_set.verify_integrity().is_ok());

        // 1. Empty ReviewSelection changes nothing.
        let empty_sel = ReviewSelection::new();
        assert_eq!(
            apply_approved_layout_patch(&proposal, &layout_raw, &empty_sel).expect("empty sel"),
            None
        );

        // 2. Rejected hunk changes nothing.
        let mut rejected_sel = ReviewSelection::new();
        rejected_sel.record(ReviewDecision {
            patch_index: 0,
            disposition: ReviewDisposition::Rejected,
            expected_hunk_digest: proposal.patch_set.hunks[0].hunk_digest.clone(),
            reviewer_note: Some("awaiting live paired confirmation".to_string()),
        });
        assert_eq!(
            apply_approved_layout_patch(&proposal, &layout_raw, &rejected_sel)
                .expect("rejected sel"),
            None
        );

        // 3. Approving only hunk 0 would put a new offset under the old build hash.
        let mut partial_sel = ReviewSelection::new();
        partial_sel.record(ReviewDecision {
            patch_index: 0,
            disposition: ReviewDisposition::Approved,
            expected_hunk_digest: proposal.patch_set.hunks[0].hunk_digest.clone(),
            reviewer_note: Some("verified combatants_vec +8 shift".to_string()),
        });
        assert!(apply_approved_layout_patch(&proposal, &layout_raw, &partial_sel).is_err());

        // A correction under the reviewed build hash keeps per-field approval.
        let same_build = propose_layout_candidate(
            "games/w101/reviewed_layout.json",
            "7c889900reviewed",
            &layout_raw,
            wiztype_dump,
        )
        .expect("same build");
        assert_eq!(same_build.build_hash_hunk_index, None);
        let mut one_field = ReviewSelection::new();
        one_field.record(ReviewDecision {
            patch_index: 0,
            disposition: ReviewDisposition::Approved,
            expected_hunk_digest: same_build.patch_set.hunks[0].hunk_digest.clone(),
            reviewer_note: None,
        });
        let corrected = apply_approved_layout_patch(&same_build, &layout_raw, &one_field)
            .expect("apply correction")
            .expect("corrected content");
        let corrected: ReviewedLayoutDocument =
            serde_json::from_str(&corrected).expect("parse corrected layout");
        assert_eq!(corrected.fields["Duel::combatants_vec"].offset, 296);
        assert_eq!(corrected.fields["Duel::round_number"].offset, 0x48);
        assert_eq!(corrected.fields["ActorBody::position_x"].offset, 0x5C);

        // 4. Stale base content fails closed.
        let stale_raw = format!("{layout_raw}\n");
        let stale_err = apply_approved_layout_patch(&proposal, &stale_raw, &partial_sel)
            .expect_err("stale base must fail closed");
        assert!(matches!(
            stale_err,
            VirtualPatchError::StaleBaseDigest { .. }
        ));

        // 5. Wrong hunk digest fails closed.
        let mut wrong_digest_sel = ReviewSelection::new();
        wrong_digest_sel.record(ReviewDecision {
            patch_index: 0,
            disposition: ReviewDisposition::Approved,
            expected_hunk_digest: "0000000000000000".to_string(),
            reviewer_note: None,
        });
        let digest_err = apply_approved_layout_patch(&proposal, &layout_raw, &wrong_digest_sel)
            .expect_err("digest mismatch must fail closed");
        assert!(matches!(
            digest_err,
            VirtualPatchError::DigestMismatch { .. }
        ));

        // 6. Approving build_hash hunk without all shifted field hunks fails closed.
        let mut hash_only_sel = ReviewSelection::new();
        hash_only_sel.record(ReviewDecision {
            patch_index: 2,
            disposition: ReviewDisposition::Approved,
            expected_hunk_digest: proposal.patch_set.hunks[2].hunk_digest.clone(),
            reviewer_note: Some("premature hash bump".to_string()),
        });
        assert!(apply_approved_layout_patch(&proposal, &layout_raw, &hash_only_sel).is_err());

        // 7. Approving ALL shifted field hunks + build_hash hunk updates both offsets and build_hash.
        let mut full_sel = ReviewSelection::new();
        for h in &proposal.patch_set.hunks {
            full_sel.record(ReviewDecision {
                patch_index: h.patch_index,
                disposition: ReviewDisposition::Approved,
                expected_hunk_digest: h.hunk_digest.clone(),
                reviewer_note: Some("full verified review".to_string()),
            });
        }
        let full_raw = apply_approved_layout_patch(&proposal, &layout_raw, &full_sel)
            .expect("apply full")
            .expect("updated full");
        let full_doc: ReviewedLayoutDocument =
            serde_json::from_str(&full_raw).expect("parse full layout");
        assert_eq!(full_doc.build_hash, "12fe6958candidate");
        assert_eq!(full_doc.fields["Duel::combatants_vec"].offset, 296);
        assert_eq!(full_doc.fields["Duel::round_number"].offset, 80);
    }

    #[test]
    fn missing_field_downgrades_to_needs_recheck_without_fabricating_zero_offset() {
        let (_doc, layout_raw) = sample_reviewed_layout();
        let partial_dump = r#"{
            "types": [
                {
                    "name": "ActorBody",
                    "fields": [{ "name": "position_x", "offset": 92, "type": "float" }]
                }
            ]
        }"#;
        let proposal = propose_layout_candidate(
            "games/w101/reviewed_layout.json",
            "12fe6958partial",
            &layout_raw,
            partial_dump,
        )
        .expect("partial dump");

        assert_eq!(
            proposal.recheck_verdict,
            CardRecheckVerdict::DowngradeToNeedsRecheck
        );
        assert_eq!(proposal.missing_fields.len(), 2);
        assert!(proposal.deltas.is_empty());
        assert!(proposal.patch_set.hunks.is_empty());
    }

    #[test]
    fn shifted_offsets_cannot_apply_while_other_fields_are_missing() {
        let (_doc, layout_raw) = sample_reviewed_layout();
        let proposal = propose_layout_candidate(
            "games/w101/reviewed_layout.json",
            "12fe6958partial",
            &layout_raw,
            r#"{"ActorBody":{"position_x":100}}"#,
        )
        .expect("one shifted, two missing");
        assert_eq!(proposal.deltas.len(), 1);
        assert_eq!(proposal.build_hash_hunk_index, None);
        let mut selection = ReviewSelection::new();
        selection.record(ReviewDecision {
            patch_index: 0,
            disposition: ReviewDisposition::Approved,
            expected_hunk_digest: proposal.patch_set.hunks[0].hunk_digest.clone(),
            reviewer_note: None,
        });
        assert!(apply_approved_layout_patch(&proposal, &layout_raw, &selection).is_err());
    }

    #[test]
    fn upstream_wiztype_v1_and_v2_shapes_resolve_class_names() {
        let (_doc, layout_raw) = sample_reviewed_layout();
        let classes = |name: &str| {
            format!(
                r#"{{"name":"{name}","bases":[],"hash":7,"properties":{{"position_x":{{"type":"float","offset":92,"enum_options":{{"A":1}}}}}}}}"#
            )
        };
        let v2 = format!(
            r#"{{"version":2,"classes":{{"1234":{}}}}}"#,
            classes("ActorBody")
        );
        let v1 = format!(r#"{{"ActorBody":{}}}"#, classes("ActorBody"));
        for dump in [v2, v1] {
            let parsed = parse_wiztype_dump(&dump).expect("upstream shape");
            assert_eq!(parsed.keys().collect::<Vec<_>>(), ["ActorBody::position_x"]);
            let proposal =
                propose_layout_candidate("games/w101/layout.json", "build", &layout_raw, &dump)
                    .expect("propose");
            assert_eq!(proposal.unchanged_fields, ["ActorBody::position_x"]);
        }
        assert!(parse_wiztype_dump(r#"{"version":3,"classes":{}}"#).is_err());
    }

    #[test]
    fn retyped_conflicting_or_duplicated_fields_never_read_as_stable() {
        let (_doc, layout_raw) = sample_reviewed_layout();
        let retyped = r#"{
            "Duel": { "round_number": {"offset": 72, "type": "float"}, "combatants_vec": 288 },
            "ActorBody": { "position_x": 92 }
        }"#;
        let proposal =
            propose_layout_candidate("games/w101/layout.json", "build", &layout_raw, retyped)
                .expect("propose");
        assert_eq!(proposal.retyped_fields, ["Duel::round_number"]);
        assert_eq!(
            proposal.recheck_verdict,
            CardRecheckVerdict::DowngradeToNeedsRecheck
        );

        let conflicting = r#"{"types":[
            {"name":"ActorBody","fields":[{"name":"position_x","offset":92},{"name":"position_y","offset":96}]},
            {"name":"ActorBody","fields":[{"name":"position_x","offset":100}]}
        ]}"#;
        let parsed = parse_wiztype_dump(conflicting).expect("other fields remain");
        assert_eq!(parsed.keys().collect::<Vec<_>>(), ["ActorBody::position_y"]);

        let duplicated = r#"{"ActorBody":{"position_x":100,"position_x":92}}"#;
        assert!(parse_wiztype_dump(duplicated).is_err());
    }

    #[test]
    fn identical_layout_reports_stable_and_empty_dump_fails_closed() {
        let (_doc, layout_raw) = sample_reviewed_layout();
        let identical_dump = r#"{
            "Duel": { "round_number": 72, "combatants_vec": 288 },
            "ActorBody": { "position_x": 92 }
        }"#;
        let proposal = propose_layout_candidate(
            "games/w101/reviewed_layout.json",
            "12fe6958same",
            &layout_raw,
            identical_dump,
        )
        .expect("identical");
        assert_eq!(proposal.recheck_verdict, CardRecheckVerdict::Stable);
        assert!(proposal.deltas.is_empty());
        assert!(proposal.missing_fields.is_empty());
        assert!(proposal.patch_set.hunks.is_empty());

        assert!(propose_layout_candidate(
            "games/w101/reviewed_layout.json",
            "12fe6958empty",
            &layout_raw,
            "{}"
        )
        .is_err());
    }
}
