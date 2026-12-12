#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! `knowledge_tables`: a pack's static fact files (zones and links, abilities, recipes,
//! affinities, modifiers) mounted under `/knowledge/...` as game-neutral records.
//!
//! A [`KnowledgeMountSpec`] in `lexicon.json` `knowledge_mounts` says which JSON array in which
//! pack file holds the records, which fields form each record's id, and which fields land under
//! which frozen `knowledge.*` label. [`decode_knowledge_table`] turns a parsed file into
//! [`KnowledgeRecord`]s at `<path>/<id>`; [`KnowledgeStore`] holds them for lookup.
//!
//! Why a store and not skeleton nodes: these facts are static and number in the hundreds per
//! pack (W101's topology alone has about 330), while the live skeleton is capped at
//! [`crate::native_lexicon::MAX_ECS_ENTITIES`] and is projected into tags every tick. Facts are
//! looked up, not ticked.
//!
//! The game knowledge is the data: this module only knows JSON shapes. Field expressions:
//! - `name`: a field (`a.b` follows nested objects);
//! - `list[].name`: the `name` of every object in an array, joined with `|`;
//! - `x,y,z`: three numeric fields as one vec3.
//! - `a+b`: every present scalar among the fields, joined with `|` (two columns that hold the
//!   same relation, such as a boss's two dropped spells).
//!
//! Two expressions may not share a label: the second would silently overwrite the first.
//!
//! Strings become text, integers int, other numbers float, booleans bool, and arrays of
//! scalars text joined with `|` (the archetype convention, e.g. `knowledge.rel.targets`).
//! Missing or null fields are skipped. Fails closed: a missing records array, a record without
//! its id fields, a duplicate id, or more than [`MAX_KNOWLEDGE_RECORDS`] records is an error.

use alloc::collections::{BTreeMap, BTreeSet};
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::data_service::{CallSpec, DataTopic, ModuleRegistry};
use crate::logical_contract::LogicalValue;
use crate::mimicry::BindingStatus;
use crate::native_lexicon::{NativeLabel, NativeNamespace};

/// Module registry entry stacked into [`crate::module_registries::STACK`].
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[CallSpec {
        capability: "core.lexicon.knowledge-tables",
        inputs: &["knowledge-mounts", "pack-fact-files"],
        outputs: &["knowledge-records"],
        subscribes: &[DataTopic::Knowledge],
        publishes: &[DataTopic::Knowledge],
    }],
    calls: &["core.lexicon.shadow-ecs"],
};

/// Root every knowledge mount path sits under.
pub const KNOWLEDGE_ROOT: &str = "/knowledge/";
/// Records one store holds across all of a pack's mounts. W101 mounts about 480 today; the
/// bound keeps a malformed file from growing the store without limit.
pub const MAX_KNOWLEDGE_RECORDS: usize = 4_096;
/// Separator joining array values and multi-field ids (`|` inside values, `-` inside ids).
const LIST_SEP: &str = "|";
const ID_SEP: &str = "-";

/// One pack fact table mounted under `/knowledge/...`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KnowledgeMountSpec {
    /// Game-local mount identifier.
    pub mount_id: String,
    /// Pack file name (`world_topology.json`), read from the pack's own directory.
    pub source: String,
    /// JSON pointer to the records array (`/zones`).
    pub records: String,
    /// Fields joined with `-` to form each record's id; empty means the record's index.
    #[serde(default)]
    pub id_fields: Vec<String>,
    /// Mount path under `/knowledge/` (`/knowledge/topology/regions`).
    pub path: String,
    /// Field expression to the `knowledge.*` label it is stored under.
    pub fields: BTreeMap<String, NativeLabel>,
    /// Qualification trust status of the mapping.
    pub status: BindingStatus,
}

impl KnowledgeMountSpec {
    /// Checks names, path and labels; the file itself is checked by [`decode_knowledge_table`].
    pub fn validate(&self) -> Result<(), String> {
        let id = &self.mount_id;
        if id.trim().is_empty() {
            return Err("knowledge mount needs a mount_id".into());
        }
        if !is_pack_file_name(&self.source) {
            return Err(format!(
                "knowledge mount '{id}' source '{}' must be a pack file name",
                self.source
            ));
        }
        if !self.records.starts_with('/') {
            return Err(format!(
                "knowledge mount '{id}' records must be a JSON pointer"
            ));
        }
        let rest = self.path.strip_prefix(KNOWLEDGE_ROOT).unwrap_or("");
        if rest.is_empty()
            || rest.ends_with('/')
            || rest
                .split('/')
                .any(|s| s.is_empty() || !s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'))
        {
            return Err(format!(
                "knowledge mount '{id}' path '{}' must be {KNOWLEDGE_ROOT}<segment>[/<segment>]",
                self.path
            ));
        }
        if self.fields.is_empty() {
            return Err(format!("knowledge mount '{id}' maps no fields"));
        }
        for (expr, label) in &self.fields {
            if label.namespace() != NativeNamespace::Knowledge {
                return Err(format!(
                    "knowledge mount '{id}' field '{expr}' must use a knowledge.* label"
                ));
            }
            if expr.contains(',') && expr.split(',').count() != 3 {
                return Err(format!(
                    "knowledge mount '{id}' field '{expr}': a vec3 names three fields"
                ));
            }
        }
        let mut labels = BTreeSet::new();
        if let Some((expr, label)) = self.fields.iter().find(|(_, l)| !labels.insert(**l)) {
            return Err(format!(
                "knowledge mount '{id}' field '{expr}' reuses label '{}'",
                label.as_str()
            ));
        }
        Ok(())
    }
}

/// One decoded fact: its path and its labelled values.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct KnowledgeRecord {
    /// `<mount path>/<id>`.
    pub path: String,
    /// Values by `knowledge.*` label.
    pub properties: BTreeMap<NativeLabel, LogicalValue>,
}

fn lookup<'a>(record: &'a Value, dotted: &str) -> Option<&'a Value> {
    dotted
        .split('.')
        .try_fold(record, |v, key| v.get(key))
        .filter(|v| !v.is_null())
}

fn scalar_text(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Bool(b) => Some(b.to_string()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

fn to_value(v: &Value) -> Option<LogicalValue> {
    match v {
        Value::String(s) => Some(LogicalValue::Text(s.clone())),
        Value::Bool(b) => Some(LogicalValue::Bool(*b)),
        Value::Number(n) => n
            .as_i64()
            .map(LogicalValue::Int)
            .or_else(|| n.as_f64().map(LogicalValue::Float)),
        Value::Array(items) => {
            let parts: Option<Vec<String>> = items.iter().map(scalar_text).collect();
            parts.map(|p| LogicalValue::Text(p.join(LIST_SEP)))
        }
        _ => None,
    }
}

fn field_value(record: &Value, expr: &str) -> Option<LogicalValue> {
    if let Some((list, inner)) = expr.split_once("[].") {
        let parts: Vec<String> = lookup(record, list)?
            .as_array()?
            .iter()
            .filter_map(|item| lookup(item, inner).and_then(scalar_text))
            .collect();
        return (!parts.is_empty()).then(|| LogicalValue::Text(parts.join(LIST_SEP)));
    }
    if expr.contains('+') {
        let parts: Vec<String> = expr
            .split('+')
            .filter_map(|f| lookup(record, f.trim()).and_then(scalar_text))
            .collect();
        return (!parts.is_empty()).then(|| LogicalValue::Text(parts.join(LIST_SEP)));
    }
    if expr.contains(',') {
        let mut xyz = [0.0f64; 3];
        for (slot, part) in xyz.iter_mut().zip(expr.split(',')) {
            *slot = lookup(record, part.trim())?.as_f64()?;
        }
        return Some(LogicalValue::Vec3(xyz));
    }
    to_value(lookup(record, expr)?)
}

/// Whether `name` is a plain `.json` file name inside a pack directory (no path, no leading dot).
pub(crate) fn is_pack_file_name(name: &str) -> bool {
    name.ends_with(".json")
        && !name.starts_with('.')
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
}

/// A record id as one skeleton path segment: characters other than `[A-Za-z0-9_:-]` become `_`.
pub(crate) fn id_segment(raw: &str) -> String {
    raw.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '_' | ':' | '-') {
                c
            } else {
                '_'
            }
        })
        .collect()
}

/// Decodes `spec`'s records from the parsed source file `doc`.
pub fn decode_knowledge_table(
    spec: &KnowledgeMountSpec,
    doc: &Value,
) -> Result<Vec<KnowledgeRecord>, String> {
    spec.validate()?;
    let id = &spec.mount_id;
    let rows = doc
        .pointer(&spec.records)
        .and_then(Value::as_array)
        .ok_or_else(|| {
            format!(
                "knowledge mount '{id}': {} has no array at '{}'",
                spec.source, spec.records
            )
        })?;
    if rows.len() > MAX_KNOWLEDGE_RECORDS {
        return Err(format!("knowledge mount '{id}': {} records", rows.len()));
    }
    let mut out = Vec::with_capacity(rows.len());
    let mut seen = BTreeMap::new();
    for (at, row) in rows.iter().enumerate() {
        let raw_id = if spec.id_fields.is_empty() {
            at.to_string()
        } else {
            let parts: Option<Vec<String>> = spec
                .id_fields
                .iter()
                .map(|f| lookup(row, f).and_then(scalar_text))
                .collect();
            parts
                .ok_or_else(|| format!("knowledge mount '{id}': record {at} lacks its id fields"))?
                .join(ID_SEP)
        };
        let segment = id_segment(&raw_id);
        if let Some(first) = seen.insert(segment.clone(), at) {
            return Err(format!(
                "knowledge mount '{id}': records {first} and {at} share id '{segment}'"
            ));
        }
        let properties = spec
            .fields
            .iter()
            .filter_map(|(expr, label)| field_value(row, expr).map(|v| (*label, v)))
            .collect();
        out.push(KnowledgeRecord {
            path: format!("{}/{segment}", spec.path),
            properties,
        });
    }
    Ok(out)
}

/// A pack's decoded facts, by path. Read-only once loaded.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct KnowledgeStore {
    records: BTreeMap<String, BTreeMap<NativeLabel, LogicalValue>>,
}

impl KnowledgeStore {
    /// Decodes and adds `spec`'s records. Errors on a path already loaded or the store cap.
    pub fn load(&mut self, spec: &KnowledgeMountSpec, doc: &Value) -> Result<usize, String> {
        let decoded = decode_knowledge_table(spec, doc)?;
        if self.records.len() + decoded.len() > MAX_KNOWLEDGE_RECORDS {
            return Err(format!(
                "knowledge store cap ({MAX_KNOWLEDGE_RECORDS}) exceeded by '{}'",
                spec.mount_id
            ));
        }
        if let Some(clash) = decoded.iter().find(|r| self.records.contains_key(&r.path)) {
            return Err(format!(
                "knowledge mount '{}': '{}' is already loaded",
                spec.mount_id, clash.path
            ));
        }
        let n = decoded.len();
        self.records
            .extend(decoded.into_iter().map(|r| (r.path, r.properties)));
        Ok(n)
    }

    /// Records loaded.
    #[must_use]
    pub fn len(&self) -> usize {
        self.records.len()
    }

    /// Whether nothing is loaded.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }

    /// One record's values.
    #[must_use]
    pub fn get(&self, path: &str) -> Option<&BTreeMap<NativeLabel, LogicalValue>> {
        self.records.get(path)
    }

    /// Records directly or indirectly under `prefix` (`/knowledge/topology/links`).
    pub fn under<'a>(
        &'a self,
        prefix: &'a str,
    ) -> impl Iterator<Item = (&'a str, &'a BTreeMap<NativeLabel, LogicalValue>)> + 'a {
        self.records
            .range::<str, _>((
                core::ops::Bound::Excluded(prefix),
                core::ops::Bound::Unbounded,
            ))
            .take_while(move |(p, _)| p.starts_with(prefix))
            .filter(move |(p, _)| p.as_bytes().get(prefix.len()) == Some(&b'/'))
            .map(|(p, v)| (p.as_str(), v))
    }
}
