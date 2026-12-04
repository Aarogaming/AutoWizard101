//! Documentation ratchet: per crate, the number of non-test `pub` types without a doc comment and
//! of source files without a `//!` header may stay flat or shrink, never grow.
//!
//! Checks that a comment exists, not that it is true. Kept out of `tools/glassbox_baseline.json`
//! because the older checker rewrites that file and would drop these counts. A crate or count
//! missing from the baseline is treated as zero, so it fails closed.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use serde_json::{json, Value};

use crate::{
    collect_crate_rust_files, mask_cfg_test_items, mask_rust_code, parse_workspace_members,
};

const BASELINE_REL: &str = "crates/xtask/doc_baseline.json";
const KEYS: [&str; 2] = ["undocumented_pub_types", "missing_module_header"];

/// Counts per crate, in [`KEYS`] order.
pub type DocCounts = BTreeMap<String, [u64; 2]>;

/// True for a line declaring a public type; `pub(crate)` and narrower are internal.
fn declares_pub_type(code: &str) -> bool {
    let Some(rest) = code.trim_start().strip_prefix("pub ") else {
        return false;
    };
    let rest = rest.trim_start();
    let rest = rest.strip_prefix("unsafe ").unwrap_or(rest).trim_start();
    ["struct ", "enum ", "trait ", "union "]
        .iter()
        .any(|kw| rest.starts_with(kw))
}

fn is_doc_line(line: &str) -> bool {
    if let Some(text) = line.strip_prefix("///") {
        return !text.starts_with('/') && !text.trim().is_empty();
    }
    (line.starts_with("/**") && !line.starts_with("/**/"))
        || (line.starts_with("#[doc") && line.contains('"') && !line.contains("\"\""))
}

/// Walks up from a declaration over attributes and plain comments looking for a doc comment.
fn has_doc_comment(lines: &[&str], decl: usize) -> bool {
    let mut k = decl;
    while k > 0 {
        k -= 1;
        let line = lines[k].trim();
        if is_doc_line(line) {
            return true;
        }
        if line.ends_with("*/") {
            while k > 0 && !lines[k].contains("/*") {
                k -= 1;
            }
            return lines[k].trim().starts_with("/**");
        }
        if line.ends_with(']') && !line.starts_with("//") {
            // The attribute may span several lines.
            while k > 0 && !lines[k].trim().starts_with("#[") {
                k -= 1;
            }
            if is_doc_line(lines[k].trim()) {
                return true;
            }
        } else if !line.starts_with("//") {
            return false;
        }
    }
    false
}

fn has_module_header(lines: &[&str]) -> bool {
    for raw in lines {
        let line = raw.trim().trim_start_matches('\u{feff}');
        if line.starts_with("/*!") {
            return true;
        }
        if let Some(text) = line.strip_prefix("//!") {
            if !text.trim().is_empty() {
                return true;
            }
        } else if !line.is_empty() && !line.starts_with("//") && !line.starts_with("#![") {
            return false;
        }
    }
    false
}

/// `[undocumented public types, missing header]` for one source file.
pub fn scan_source(source: &str) -> [u64; 2] {
    let original: Vec<&str> = source.lines().collect();
    let masked = mask_cfg_test_items(&mask_rust_code(source));
    let types = masked
        .lines()
        .take(original.len())
        .enumerate()
        .filter(|(i, code)| declares_pub_type(code) && !has_doc_comment(&original, *i))
        .count() as u64;
    [types, u64::from(!has_module_header(&original))]
}

/// Scans every workspace crate under `root`.
pub fn measure(root: &Path) -> Result<DocCounts, String> {
    let mut out = DocCounts::new();
    for (name, dir) in parse_workspace_members(root)? {
        let mut total = [0u64; 2];
        for path in collect_crate_rust_files(root, &dir)? {
            let text =
                fs::read_to_string(&path).map_err(|e| format!("read {}: {e}", path.display()))?;
            let found = scan_source(&text);
            total[0] += found[0];
            total[1] += found[1];
        }
        out.insert(name, total);
    }
    Ok(out)
}

fn load_baseline(root: &Path) -> Result<Option<Value>, String> {
    let path = root.join(BASELINE_REL);
    if !path.exists() {
        return Ok(None);
    }
    let raw = fs::read_to_string(&path).map_err(|e| format!("read {}: {e}", path.display()))?;
    serde_json::from_str(&raw)
        .map(Some)
        .map_err(|e| format!("parse {BASELINE_REL}: {e}"))
}

/// Every count that exceeds `baseline`.
pub fn regressions(counts: &DocCounts, baseline: &Value) -> Vec<String> {
    let mut errors = Vec::new();
    for (name, found) in counts {
        for (key, current) in KEYS.iter().zip(found) {
            let limit = baseline["crates"][name.as_str()][*key]
                .as_u64()
                .unwrap_or(0);
            if *current > limit {
                errors.push(format!(
                    "{name}.{key}: current {current} > baseline {limit}"
                ));
            }
        }
    }
    errors
}

/// Fails if any crate has more undocumented types or headerless files than its baseline.
pub fn verify(root: &Path) -> Result<[u64; 2], String> {
    let baseline = load_baseline(root)?.ok_or_else(|| format!("missing {BASELINE_REL}"))?;
    let counts = measure(root)?;
    let errors = regressions(&counts, &baseline);
    if !errors.is_empty() {
        return Err(format!("documentation ratchet: {}", errors.join("; ")));
    }
    Ok(counts
        .values()
        .fold([0, 0], |a, c| [a[0] + c[0], a[1] + c[1]]))
}

/// Writes the measured counts as the new baseline. Refuses to raise an existing one.
pub fn update_baseline(root: &Path) -> Result<(), String> {
    let counts = measure(root)?;
    if let Some(previous) = load_baseline(root)? {
        let errors = regressions(&counts, &previous);
        if !errors.is_empty() {
            return Err(format!("refusing to raise: {}", errors.join("; ")));
        }
    }
    let crates: serde_json::Map<String, Value> = counts
        .iter()
        .map(|(name, c)| (name.clone(), json!({ KEYS[0]: c[0], KEYS[1]: c[1] })))
        .collect();
    let text = serde_json::to_string_pretty(&json!({ "crates": crates }))
        .map_err(|e| format!("encode baseline: {e}"))?;
    fs::write(root.join(BASELINE_REL), text + "\n")
        .map_err(|e| format!("write {BASELINE_REL}: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_only_undocumented_public_non_test_types() {
        let documented = "//! Header.\n/// Doc.\n#[derive(\n    Debug,\n)]\npub struct A;\n\
            /** Block. */\npub enum B {}\n#[doc = \"Attr.\"]\n// note\npub trait C {}\n\
            pub(crate) struct Internal;\n// pub struct InComment;\n\
            #[cfg(test)]\nmod tests {\n    pub struct T;\n}\n";
        assert_eq!(scan_source(documented), [0, 0]);
        let bare = "//!\n///\npub struct Bare;\nfn f() {}\npub unsafe trait Raw {}\n";
        assert_eq!(scan_source(bare), [2, 1]);
    }

    #[test]
    fn growth_and_unknown_crates_fail_and_shrinking_passes() {
        let baseline = json!({"crates": {"a": {KEYS[0]: 2, KEYS[1]: 0}}});
        let counts = |n: &str, c: [u64; 2]| DocCounts::from([(n.to_string(), c)]);
        assert!(regressions(&counts("a", [1, 0]), &baseline).is_empty());
        assert_eq!(regressions(&counts("a", [3, 1]), &baseline).len(), 2);
        assert_eq!(regressions(&counts("new", [1, 0]), &baseline).len(), 1);
    }

    #[test]
    fn repository_stays_within_its_documentation_baseline() {
        let root = crate::repo_root().expect("repo root");
        verify(&root).expect("documentation ratchet");
    }
}
