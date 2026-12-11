#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! `policy_tables`: the `/policy/<domain>` slot. A pack's thresholds (energy reserve, gold
//! cap, retry count) as soft-path tags that rungs compare readings against.
//!
//! A [`PolicyMountSpec`] in `lexicon.json` `policy_mounts` names a pack file, the JSON pointer
//! to one policy object, and a domain. [`policy_tags`] flattens the object's numeric and
//! boolean leaves (nested objects become dotted keys) into tags named
//! `/policy/<domain>#<key>`, the same `<path>#<label>` form as the skeleton's own tags, so a
//! rung reads `/policy/gardening#min_energy_reserve` with `LadderContact::CompareTags`
//! against a live reading instead of a number copied into Rust.
//!
//! Fails closed: an absent policy tag is a skeleton tag (`tag_db::is_vital_tag`), so a rung
//! that compares against a policy the pack does not declare never fires. Text leaves are not
//! thresholds and are skipped; a `keys` list restricts the mount to named leaves, which keeps
//! runtime counters stored beside a policy (`current_attempts`) out of it.

use alloc::collections::{BTreeMap, BTreeSet};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::data_service::{CallSpec, DataTopic, ModuleRegistry};
use crate::knowledge_tables::is_pack_file_name;
use crate::mimicry::BindingStatus;
use crate::native_lexicon::skeleton_tag_name;

/// Module registry entry stacked into [`crate::module_registries::STACK`].
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[CallSpec {
        capability: "core.lexicon.policy-tables",
        inputs: &["policy-mounts", "pack-policy-files"],
        outputs: &["policy-tags"],
        subscribes: &[DataTopic::Knowledge],
        publishes: &[DataTopic::Governance],
    }],
    calls: &["core.plc.tag-database"],
};

/// Root of the policy slot.
pub const POLICY_ROOT: &str = "/policy";
/// Leaves one policy mount may yield; a policy is a handful of thresholds, so more means a
/// mount points at a data table by mistake.
pub const MAX_POLICY_LEAVES: usize = 64;
/// Nesting followed inside a policy object.
const MAX_POLICY_DEPTH: usize = 4;

/// One pack policy object mounted at `/policy/<domain>`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PolicyMountSpec {
    /// Game-local mount identifier.
    pub mount_id: String,
    /// Pack file name, read from the pack's own directory.
    pub source: String,
    /// JSON pointer to the policy object.
    pub object: String,
    /// Domain segment (`gardening`), `[a-z0-9_]`.
    pub domain: String,
    /// When non-empty, only these (dotted) leaves are mounted, and each must exist.
    #[serde(default)]
    pub keys: Vec<String>,
    /// Pack key to the neutral key a library program reads (`min_energy_reserve` ->
    /// `min_reserve`). Unlisted keys keep their pack name.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub rename: BTreeMap<String, String>,
    /// Qualification trust status of the mapping.
    pub status: BindingStatus,
}

impl PolicyMountSpec {
    /// Checks the mount's names; the file is checked by [`policy_tags`].
    pub fn validate(&self) -> Result<(), String> {
        let m = &self.mount_id;
        if m.trim().is_empty() {
            return Err("policy mount needs a mount_id".into());
        }
        if !is_pack_file_name(&self.source) {
            return Err(format!(
                "policy mount '{m}' source '{}' must be a pack file name",
                self.source
            ));
        }
        if !self.object.starts_with('/') {
            return Err(format!("policy mount '{m}' object must be a JSON pointer"));
        }
        if let Some((from, to)) = self.rename.iter().find(|(_, to)| {
            to.is_empty()
                || !to
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        }) {
            return Err(format!(
                "policy mount '{m}' renames '{from}' to '{to}', not [a-z0-9_]"
            ));
        }
        if self.domain.is_empty()
            || !self
                .domain
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        {
            return Err(format!(
                "policy mount '{m}' domain '{}' must be [a-z0-9_]",
                self.domain
            ));
        }
        Ok(())
    }

    /// `/policy/<domain>`.
    #[must_use]
    pub fn path(&self) -> String {
        format!("{POLICY_ROOT}/{}", self.domain)
    }
}

fn flatten(prefix: &str, v: &Value, depth: usize, out: &mut Vec<(String, f64)>) {
    match v {
        Value::Number(n) => {
            if let Some(x) = n.as_f64().filter(|x| x.is_finite()) {
                out.push((String::from(prefix), x));
            }
        }
        Value::Bool(b) => out.push((String::from(prefix), if *b { 1.0 } else { 0.0 })),
        Value::Object(map) if depth < MAX_POLICY_DEPTH => {
            for (k, child) in map {
                let key = if prefix.is_empty() {
                    k.clone()
                } else {
                    format!("{prefix}.{k}")
                };
                flatten(&key, child, depth + 1, out);
            }
        }
        _ => {}
    }
}

/// The policy object's thresholds as `(/policy/<domain>#<key>, value)` tags.
pub fn policy_tags(spec: &PolicyMountSpec, doc: &Value) -> Result<Vec<(String, f64)>, String> {
    spec.validate()?;
    let m = &spec.mount_id;
    let object = doc
        .pointer(&spec.object)
        .filter(|v| v.is_object())
        .ok_or_else(|| {
            format!(
                "policy mount '{m}': {} has no object at '{}'",
                spec.source, spec.object
            )
        })?;
    let mut leaves = Vec::new();
    flatten("", object, 0, &mut leaves);
    if !spec.keys.is_empty() {
        let wanted: BTreeSet<&str> = spec.keys.iter().map(String::as_str).collect();
        let have: BTreeSet<String> = leaves.iter().map(|(k, _)| k.clone()).collect();
        if let Some(missing) = wanted.iter().find(|k| !have.contains(**k)) {
            return Err(format!(
                "policy mount '{m}': key '{missing}' is not a numeric or boolean leaf"
            ));
        }
        leaves.retain(|(k, _)| wanted.contains(k.as_str()));
    }
    if leaves.is_empty() {
        return Err(format!("policy mount '{m}' yields no thresholds"));
    }
    if leaves.len() > MAX_POLICY_LEAVES {
        return Err(format!("policy mount '{m}': {} leaves", leaves.len()));
    }
    if let Some(missing) = spec
        .rename
        .keys()
        .find(|k| !leaves.iter().any(|(l, _)| l == *k))
    {
        return Err(format!(
            "policy mount '{m}' renames '{missing}', which it does not mount"
        ));
    }
    let path = spec.path();
    let mut names = BTreeSet::new();
    let mut out = Vec::with_capacity(leaves.len());
    for (k, v) in leaves {
        let key = spec.rename.get(&k).cloned().unwrap_or(k);
        if !names.insert(key.clone()) {
            return Err(format!("policy mount '{m}' yields key '{key}' twice"));
        }
        out.push((skeleton_tag_name(&path, &key), v));
    }
    Ok(out)
}

/// [`policy_tags`] over one policy object in a raw pack file, for an adapter that embeds its
/// own pack file so the pack stays the single source of a threshold.
pub fn policy_tags_from_json(
    raw: &str,
    object: &str,
    domain: &str,
) -> Result<Vec<(String, f64)>, String> {
    let doc: Value = serde_json::from_str(raw).map_err(|e| format!("policy file: {e}"))?;
    let spec = PolicyMountSpec {
        mount_id: format!("embedded.{domain}"),
        source: String::from("policy.json"),
        object: String::from(object),
        domain: String::from(domain),
        keys: Vec::new(),
        rename: BTreeMap::new(),
        status: BindingStatus::Candidate,
    };
    policy_tags(&spec, &doc)
}

/// One policy object read straight from a pack file by the adapter that owns it, so an
/// adapter's defaults come from the pack instead of repeating its numbers.
#[derive(Debug, Clone, PartialEq)]
pub struct PackPolicy {
    values: BTreeMap<String, f64>,
}

impl PackPolicy {
    /// The numeric and boolean leaves of the object at JSON pointer `object` in `raw`.
    pub fn parse(raw: &str, object: &str) -> Result<Self, String> {
        let prefix = format!("{POLICY_ROOT}/pack#");
        let values = policy_tags_from_json(raw, object, "pack")?
            .into_iter()
            .filter_map(|(n, v)| {
                n.strip_prefix(prefix.as_str())
                    .map(|k| (String::from(k), v))
            })
            .collect();
        Ok(Self { values })
    }

    /// A numeric leaf.
    pub fn number(&self, key: &str) -> Result<f64, String> {
        self.values
            .get(key)
            .copied()
            .ok_or_else(|| format!("policy has no '{key}'"))
    }

    /// A whole, non-negative leaf that fits in `u32`.
    pub fn whole(&self, key: &str) -> Result<u32, String> {
        let v = self.number(key)?;
        // `f64::fract` needs std; a round trip through u32 checks wholeness in no_std.
        let w = v as u32;
        if !(0.0..=f64::from(u32::MAX)).contains(&v) || f64::from(w) != v {
            return Err(format!("policy '{key}' is {v}, not a whole count"));
        }
        Ok(w)
    }

    /// A boolean leaf (stored as 1 or 0).
    pub fn flag(&self, key: &str) -> Result<bool, String> {
        match self.number(key)? {
            1.0 => Ok(true),
            0.0 => Ok(false),
            v => Err(format!("policy '{key}' is {v}, not a flag")),
        }
    }
}
