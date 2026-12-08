//! GlassBox gate (`PROP-GLASSBOX-01`), the Rust replacement for the retired Python checker.
//!
//! Owns five mechanical invariants over the members of the workspace `Cargo.toml`: crate profiles
//! with an exact-set dependency-direction ratchet; the `native-policy.toml` allow-list of native
//! packages; no `todo!`/`unimplemented!` outside tests; no allocation, lock or unwrap in a
//! `/// hot_path` function; and per-crate unwrap, undocumented-`unsafe` and ambient-call counts
//! that may only shrink against `tools/glassbox_baseline.json`.
//!
//! Anything it cannot read or parse is an error, never a pass. It checks source text, not
//! behaviour: a count of zero says nothing about calls into other crates.
//!
//! Deliberately stricter than that checker: path dependencies under `[target.*]` or
//! inherited from the workspace count for direction; `return Instant::now()` is seen; only a real
//! `mod test`/`mod tests` is skipped as test code; and a `/// hot_path` tag must annotate a
//! function, whose body is found past a `;` in its signature and may not `.collect::<..>()`.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;

/// Ratchet file, relative to the repository root.
pub const BASELINE_REL: &str = "tools/glassbox_baseline.json";
const NATIVE_POLICY_REL: &str = "native-policy.toml";
/// A package that depends on one of these builds or binds native code.
const NATIVE_BUILD_TOOLS: [&str; 5] = ["cc", "cmake", "pkg-config", "vcpkg", "bindgen"];
/// Kernel crates that may never own a native dependency, whatever the policy file says.
const PURE_KERNEL_NO_NATIVE: [&str; 3] =
    ["maelstrom-core", "maelstrom-w101", "maelstrom-navigation"];
const METRIC_KEYS: [&str; 3] = ["unwrap_expect", "undocumented_unsafe", "ambient_authority"];
/// Lines above an `unsafe` that may carry its `SAFETY` comment.
const SAFETY_LOOKBACK: usize = 10;
/// Lines above an ambient call that may carry its `ALLOWED_AMBIENT` marker.
const AMBIENT_MARKER_LOOKBACK: usize = 3;

/// Non-test counts for one file or one crate.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GlassBoxCrateMetrics {
    pub unwrap_expect: usize,
    pub undocumented_unsafe: usize,
    pub ambient_authority: usize,
}

impl GlassBoxCrateMetrics {
    /// Counts in [`METRIC_KEYS`] order.
    fn counts(&self) -> [usize; 3] {
        [
            self.unwrap_expect,
            self.undocumented_unsafe,
            self.ambient_authority,
        ]
    }

    fn add(&mut self, other: &Self) {
        self.unwrap_expect += other.unwrap_expect;
        self.undocumented_unsafe += other.undocumented_unsafe;
        self.ambient_authority += other.ambient_authority;
    }
}

/// Workspace-wide result of a passing scan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GlassBoxWorkspaceReport {
    pub crate_count: usize,
    pub total_unwrap_expect: usize,
    pub total_undocumented_unsafe: usize,
    pub total_ambient_authority: usize,
    pub per_crate: BTreeMap<String, GlassBoxCrateMetrics>,
    /// Counts that have dropped below the baseline and could be locked in.
    pub notices: Vec<String>,
}

/// One workspace member as the direction ratchet sees it.
#[derive(Debug, Clone)]
pub struct CrateSpec {
    pub name: String,
    pub dir: PathBuf,
    /// Declared profile and its rank; `None` when missing or unknown (already reported).
    pub profile: Option<(&'static str, u8)>,
    pub internal_deps: BTreeSet<String>,
}

/// Resolved `cargo metadata` for one target triple; injected so tests need no real workspace.
pub type MetadataSource<'a> = &'a dyn Fn(&str) -> Result<Value, String>;

/// Everything one scan of the workspace found, before comparing it with the baseline.
struct Scan {
    crates: Vec<CrateSpec>,
    measured: BTreeMap<String, GlassBoxCrateMetrics>,
    violations: BTreeSet<String>,
    errors: Vec<String>,
}

/// `kernel < control < presentation == tooling`.
fn profile_rank(profile: &str) -> Option<(&'static str, u8)> {
    match profile {
        "kernel" => Some(("kernel", 0)),
        "control" => Some(("control", 1)),
        "presentation" => Some(("presentation", 2)),
        "tooling" => Some(("tooling", 2)),
        _ => None,
    }
}

fn read_toml(path: &Path) -> Result<toml::Table, String> {
    let text = fs::read_to_string(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    text.parse()
        .map_err(|e| format!("parse {}: {e}", path.display()))
}

fn canonical(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

/// The crate's own dependency tables, including per-target ones (dev-dependencies excluded).
fn dependency_tables(manifest: &toml::Table) -> Vec<&toml::Table> {
    let mut owners = vec![manifest];
    if let Some(targets) = manifest.get("target").and_then(toml::Value::as_table) {
        owners.extend(targets.values().filter_map(toml::Value::as_table));
    }
    owners
        .iter()
        .flat_map(|owner| {
            ["dependencies", "build-dependencies"]
                .iter()
                .filter_map(|section| owner.get(*section).and_then(toml::Value::as_table))
        })
        .collect()
}

/// Reads every workspace member; the second list is what could not be read or classified.
pub fn load_workspace_crates(root: &Path) -> (Vec<CrateSpec>, Vec<String>) {
    let workspace = match read_toml(&root.join("Cargo.toml")) {
        Ok(table) => table,
        Err(e) => return (Vec::new(), vec![e]),
    };
    let section = workspace.get("workspace");
    let members: Vec<&str> = section
        .and_then(|w| w.get("members"))
        .and_then(toml::Value::as_array)
        .map(|list| list.iter().filter_map(toml::Value::as_str).collect())
        .unwrap_or_default();
    if members.is_empty() {
        return (
            Vec::new(),
            vec![String::from("Cargo.toml missing [workspace].members")],
        );
    }

    let mut errors = Vec::new();
    let mut manifests = Vec::new();
    for rel in members {
        let dir = root.join(rel);
        match read_toml(&dir.join("Cargo.toml")) {
            Err(e) => errors.push(e),
            Ok(manifest) => match manifest
                .get("package")
                .and_then(|p| p.get("name"))
                .and_then(toml::Value::as_str)
            {
                Some(name) => manifests.push((rel, dir, name.to_string(), manifest)),
                None => errors.push(format!("{rel}/Cargo.toml missing [package].name")),
            },
        }
    }
    let by_dir: BTreeMap<PathBuf, &str> = manifests
        .iter()
        .map(|(_, dir, name, _)| (canonical(dir), name.as_str()))
        .collect();
    let inherited = section.and_then(|w| w.get("dependencies"));

    let mut crates = Vec::new();
    for (rel, dir, name, manifest) in &manifests {
        let declared = manifest
            .get("package")
            .and_then(|p| p.get("metadata"))
            .and_then(|m| m.get("maelstrom"))
            .and_then(|m| m.get("profile"))
            .and_then(toml::Value::as_str);
        let profile = declared.and_then(profile_rank);
        if profile.is_none() {
            errors.push(format!(
                "{rel}/Cargo.toml: missing or invalid [package.metadata.maelstrom] profile \
                 (expected kernel, control, presentation or tooling; got {declared:?})"
            ));
        }
        let mut internal_deps = BTreeSet::new();
        for table in dependency_tables(manifest) {
            for (key, spec) in table {
                let local = spec.get("path").and_then(toml::Value::as_str);
                let path = match local {
                    Some(path) => Some(dir.join(path)),
                    None if spec.get("workspace").and_then(toml::Value::as_bool) == Some(true) => {
                        inherited
                            .and_then(|deps| deps.get(key))
                            .and_then(|dep| dep.get("path"))
                            .and_then(toml::Value::as_str)
                            .map(|path| root.join(path))
                    }
                    None => None,
                };
                if let Some(path) = path {
                    let target = by_dir.get(&canonical(&path)).copied().unwrap_or(key);
                    internal_deps.insert(target.to_string());
                }
            }
        }
        crates.push(CrateSpec {
            name: name.clone(),
            dir: dir.clone(),
            profile,
            internal_deps,
        });
    }
    crates.sort_by(|a, b| a.name.cmp(&b.name));
    (crates, errors)
}

/// Names and directories of the workspace members; any unreadable member is an error.
pub fn parse_workspace_members(root: &Path) -> Result<Vec<(String, PathBuf)>, String> {
    let (crates, errors) = load_workspace_crates(root);
    if errors.is_empty() {
        Ok(crates.into_iter().map(|c| (c.name, c.dir)).collect())
    } else {
        Err(errors.join("; "))
    }
}

/// Edges that point from a lower ring to a higher one.
pub fn dep_direction_violations(crates: &[CrateSpec]) -> BTreeSet<String> {
    let by_name: BTreeMap<&str, &CrateSpec> = crates.iter().map(|c| (c.name.as_str(), c)).collect();
    let mut violations = BTreeSet::new();
    for from in crates {
        let Some((from_profile, from_rank)) = from.profile else {
            continue;
        };
        for dep in &from.internal_deps {
            if let Some(to) = by_name.get(dep.as_str()) {
                if let Some((to_profile, to_rank)) = to.profile {
                    if from_rank < to_rank {
                        violations.insert(format!(
                            "{} ({from_profile}) -> {} ({to_profile})",
                            from.name, to.name
                        ));
                    }
                }
            }
        }
    }
    violations
}

/// Runs `cargo metadata` offline for `target` in `root`.
pub fn cargo_metadata(root: &Path, target: &str) -> Result<Value, String> {
    let done = Command::new(env!("CARGO"))
        .args(["metadata", "--offline", "--format-version=1"])
        .args(["--filter-platform", target])
        .current_dir(root)
        .output()
        .map_err(|e| format!("run cargo metadata: {e}"))?;
    if !done.status.success() {
        return Err(String::from_utf8_lossy(&done.stderr).trim().to_string());
    }
    serde_json::from_slice(&done.stdout).map_err(|e| format!("parse cargo metadata: {e}"))
}

fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap_or("")
}

fn list<'a>(value: &'a Value, key: &str) -> &'a [Value] {
    value[key].as_array().map_or(&[], Vec::as_slice)
}

type AllowList = BTreeMap<(String, String, Option<String>), BTreeSet<String>>;

/// Reads the `[[allowed]]` entries; a malformed entry is an error and allows nothing.
fn parse_allow_list(policy: &toml::Table) -> (AllowList, Vec<String>) {
    let mut allowed = AllowList::new();
    let mut errors = Vec::new();
    let entries = policy.get("allowed").and_then(toml::Value::as_array);
    for (index, entry) in entries.into_iter().flatten().enumerate() {
        let field = |key: &str| {
            entry
                .get(key)
                .and_then(toml::Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string()
        };
        let (name, version) = (field("name"), field("version"));
        if name.is_empty() || version.is_empty() {
            errors.push(format!(
                "{NATIVE_POLICY_REL} [[allowed]][{index}]: missing name/version"
            ));
            continue;
        }
        if field("justification").is_empty() {
            errors.push(format!(
                "{NATIVE_POLICY_REL} {name} {version}: missing non-empty justification"
            ));
        }
        let listed = entry.get("owning_adapter").and_then(toml::Value::as_array);
        let owners: BTreeSet<String> = listed
            .into_iter()
            .flatten()
            .filter_map(toml::Value::as_str)
            .map(|o| o.trim().to_string())
            .filter(|o| !o.is_empty())
            .collect();
        let blank = |o: &toml::Value| o.as_str().is_none_or(|s| s.trim().is_empty());
        if listed.is_none_or(|l| l.is_empty() || l.iter().any(blank)) {
            errors.push(format!(
                "{NATIVE_POLICY_REL} {name} {version}: missing non-empty owning_adapter list"
            ));
            continue;
        }
        let kernel: Vec<&String> = owners
            .iter()
            .filter(|o| PURE_KERNEL_NO_NATIVE.contains(&o.as_str()))
            .collect();
        if !kernel.is_empty() {
            errors.push(format!(
                "{NATIVE_POLICY_REL} {name} {version}: pure kernel crate(s) {kernel:?} may not own \
                 native C/FFI dependencies"
            ));
        }
        let target = Some(field("target")).filter(|t| !t.is_empty());
        allowed.insert((name, version, target), owners);
    }
    (allowed, errors)
}

/// Names of the closest workspace crates that reach package `start`.
fn nearest_workspace_owners(
    start: &str,
    parents: &BTreeMap<&str, BTreeSet<&str>>,
    members: &BTreeSet<&str>,
    packages: &BTreeMap<&str, &Value>,
) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    let mut seen = BTreeSet::from([start]);
    let mut queue = VecDeque::from([start]);
    while let Some(current) = queue.pop_front() {
        if current != start && members.contains(current) {
            if let Some(package) = packages.get(current) {
                found.insert(text(package, "name").to_string());
            }
            continue;
        }
        for parent in parents.get(current).into_iter().flatten().copied() {
            if seen.insert(parent) {
                queue.push_back(parent);
            }
        }
    }
    found
}

/// Audits one target's resolved packages against the allow-list.
fn audit_target(
    target: &str,
    metadata: &Value,
    allowed: &AllowList,
    tooling: &BTreeSet<&str>,
) -> Vec<String> {
    let packages: BTreeMap<&str, &Value> = list(metadata, "packages")
        .iter()
        .map(|p| (text(p, "id"), p))
        .collect();
    let nodes = list(&metadata["resolve"], "nodes");
    if packages.is_empty() || nodes.is_empty() {
        return vec![format!("cargo metadata for {target} resolved nothing")];
    }
    let members: BTreeSet<&str> = list(metadata, "workspace_members")
        .iter()
        .filter_map(Value::as_str)
        .collect();
    let mut parents: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for node in nodes {
        for dep in list(node, "deps") {
            parents
                .entry(text(dep, "pkg"))
                .or_default()
                .insert(text(node, "id"));
        }
    }
    let mut ordered: Vec<(&str, &Value)> = packages.iter().map(|(id, p)| (*id, *p)).collect();
    ordered.sort_by_key(|(_, p)| (text(p, "name"), text(p, "version")));

    let mut errors = Vec::new();
    for (id, package) in ordered {
        if !parents.contains_key(id) && !members.contains(id) {
            continue;
        }
        let native = !text(package, "links").is_empty()
            || list(package, "dependencies")
                .iter()
                .any(|d| NATIVE_BUILD_TOOLS.contains(&text(d, "name")));
        if !native {
            continue;
        }
        let owners = nearest_workspace_owners(id, &parents, &members, &packages);
        if owners.is_empty() {
            continue;
        }
        let (name, version) = (text(package, "name"), text(package, "version"));
        let key = |t: Option<&str>| (name.to_string(), version.to_string(), t.map(String::from));
        let Some(permitted) = allowed
            .get(&key(Some(target)))
            .or_else(|| allowed.get(&key(None)))
        else {
            errors.push(format!(
                "native-policy undeclared package on {target}: {name} {version} (reached by \
                 {owners:?}); pin in {NATIVE_POLICY_REL} after 4-vector review"
            ));
            continue;
        };
        let unauthorized: Vec<&String> = owners
            .iter()
            .filter(|o| !permitted.contains(*o) && !tooling.contains(o.as_str()))
            .collect();
        if !unauthorized.is_empty() {
            errors.push(format!(
                "native-policy unauthorized reacher on {target}: {name} {version} reached by \
                 {unauthorized:?} (allowed owning_adapter={permitted:?})"
            ));
        }
    }
    errors
}

/// Checks `native-policy.toml` against the resolved packages of every configured target.
pub fn check_native_policy(root: &Path, metadata: MetadataSource<'_>) -> Vec<String> {
    let path = root.join(NATIVE_POLICY_REL);
    if !path.is_file() {
        return if root.join("Cargo.lock").is_file() {
            vec![format!(
                "missing {NATIVE_POLICY_REL} while Cargo.lock is present"
            )]
        } else {
            Vec::new()
        };
    }
    let policy = match read_toml(&path) {
        Ok(policy) => policy,
        Err(e) => return vec![e],
    };
    let strings = |key: &str| -> Vec<&str> {
        policy
            .get(key)
            .and_then(toml::Value::as_array)
            .map(|a| a.iter().filter_map(toml::Value::as_str).collect())
            .unwrap_or_default()
    };
    let (allowed, mut errors) = parse_allow_list(&policy);
    if !errors.is_empty() {
        return errors;
    }
    let mut targets = strings("targets");
    if targets.is_empty() {
        targets.push("x86_64-pc-windows-msvc");
    }
    let tooling: BTreeSet<&str> = strings("tooling_profile_crates").into_iter().collect();
    for target in targets {
        match metadata(target) {
            Ok(resolved) => errors.extend(audit_target(target, &resolved, &allowed, &tooling)),
            Err(e) => errors.push(format!("cargo metadata failed for target {target}: {e}")),
        }
    }
    errors
}

fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// Replaces string, raw-string and char literals (and comments when `blank_comments`) with spaces,
/// keeping byte offsets and line breaks.
fn mask_source(source: &str, blank_comments: bool) -> String {
    let bytes = source.as_bytes();
    let n = bytes.len();
    let mut out = bytes.to_vec();
    let blank = |buf: &mut [u8], start: usize, end: usize| {
        for b in &mut buf[start..end.min(n)] {
            if *b != b'\n' {
                *b = b' ';
            }
        }
    };
    let starts_word = |i: usize| i == 0 || !is_ident_byte(bytes[i - 1]);
    let next_is = |i: usize, b: u8| i + 1 < n && bytes[i + 1] == b;

    let mut i = 0usize;
    while i < n {
        let ch = bytes[i];
        if ch == b'/' && next_is(i, b'/') {
            let start = i;
            while i < n && bytes[i] != b'\n' {
                i += 1;
            }
            if blank_comments {
                blank(&mut out, start, i);
            }
            continue;
        }
        if ch == b'/' && next_is(i, b'*') {
            let start = i;
            let mut depth = 1usize;
            i += 2;
            while i < n && depth > 0 {
                if bytes[i] == b'/' && next_is(i, b'*') {
                    depth += 1;
                    i += 2;
                } else if bytes[i] == b'*' && next_is(i, b'/') {
                    depth -= 1;
                    i += 2;
                } else {
                    i += 1;
                }
            }
            if blank_comments {
                blank(&mut out, start, i);
            }
            continue;
        }
        if (ch == b'r' || (ch == b'b' && next_is(i, b'r'))) && starts_word(i) {
            let mut j = i + if ch == b'b' { 2 } else { 1 };
            let hashes = bytes[j.min(n)..].iter().take_while(|&&b| b == b'#').count();
            j += hashes;
            if j < n && bytes[j] == b'"' {
                let start = i;
                let mut closing = vec![b'"'];
                closing.resize(1 + hashes, b'#');
                i = bytes[j + 1..]
                    .windows(closing.len())
                    .position(|w| w == closing.as_slice())
                    .map_or(n, |at| j + 1 + at + closing.len());
                blank(&mut out, start, i);
                continue;
            }
        }
        if ch == b'"' || (ch == b'b' && next_is(i, b'"') && starts_word(i)) {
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
            blank(&mut out, start, i);
            continue;
        }
        if ch == b'\'' || (ch == b'b' && next_is(i, b'\'') && starts_word(i)) {
            let quote = if ch == b'b' { i + 1 } else { i };
            let end = if next_is(quote, b'\\') {
                // An escape is at most `'\u{10FFFF}'`, ten bytes from quote to quote.
                (quote + 2..n.min(quote + 11))
                    .take_while(|&k| bytes[k] != b'\n')
                    .find(|&k| bytes[k] == b'\'')
            } else if quote + 2 < n && bytes[quote + 2] == b'\'' && bytes[quote + 1] != b'\n' {
                Some(quote + 2)
            } else {
                None
            };
            if let Some(end) = end {
                blank(&mut out, i, end + 1);
                i = end + 1;
                continue;
            }
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Replaces comments and literals with spaces, preserving line breaks.
pub fn mask_rust_code(source: &str) -> String {
    mask_source(source, true)
}

/// Index just past the bracket that closes the one opened before `from`.
fn matching_end(bytes: &[u8], from: usize, open: u8, close: u8) -> usize {
    let mut depth = 1usize;
    let mut j = from;
    while j < bytes.len() && depth > 0 {
        if bytes[j] == open {
            depth += 1;
        } else if bytes[j] == close {
            depth -= 1;
        }
        j += 1;
    }
    j
}

/// Span of the first `#[cfg(test)]` attribute, allowing whitespace between its parts.
fn find_cfg_test_attr(haystack: &[u8]) -> Option<(usize, usize)> {
    (0..haystack.len())
        .filter(|&i| haystack[i] == b'#')
        .find_map(|start| {
            let mut at = start + 1;
            for part in ["[", "cfg", "(", "test", ")", "]"] {
                while haystack.get(at).is_some_and(u8::is_ascii_whitespace) {
                    at += 1;
                }
                if !haystack.get(at..)?.starts_with(part.as_bytes()) {
                    return None;
                }
                at += part.len();
            }
            Some((start, at))
        })
}

/// True for a line opening `mod test {` or `mod tests {`.
fn opens_test_module(line: &str) -> bool {
    let Some(rest) = line.trim_start().strip_prefix("mod") else {
        return false;
    };
    if !rest.starts_with(char::is_whitespace) {
        return false;
    }
    let Some(rest) = rest.trim_start().strip_prefix("test") else {
        return false;
    };
    rest.strip_prefix('s')
        .unwrap_or(rest)
        .trim_start()
        .starts_with('{')
}

/// Blanks `#[cfg(test)]` items and `mod tests { ... }` blocks in already-masked code.
pub fn mask_cfg_test_items(masked: &str) -> String {
    let mut bytes = masked.as_bytes().to_vec();
    let n = bytes.len();
    let blank = |buf: &mut [u8], start: usize, end: usize| {
        for b in &mut buf[start..end.min(n)] {
            if *b != b'\n' {
                *b = b' ';
            }
        }
    };

    let mut pos = 0usize;
    while let Some((rel_start, rel_end)) = find_cfg_test_attr(&bytes[pos..]) {
        let start = pos + rel_start;
        let mut next = pos + rel_end;
        let mut i = next;
        while i < n {
            match bytes[i] {
                // A further attribute on the same item: step over it.
                b'#' => match bytes[i..].iter().position(|&b| b == b'[') {
                    Some(open) => i = matching_end(&bytes, i + open + 1, b'[', b']'),
                    None => break,
                },
                b'{' => {
                    next = matching_end(&bytes, i + 1, b'{', b'}');
                    blank(&mut bytes, start, next);
                    break;
                }
                b';' => {
                    next = i + 1;
                    blank(&mut bytes, start, next);
                    break;
                }
                _ => i += 1,
            }
        }
        pos = next;
    }

    let mut line_start = 0usize;
    while line_start < n {
        let line_end = bytes[line_start..]
            .iter()
            .position(|&b| b == b'\n')
            .map_or(n, |at| line_start + at + 1);
        if opens_test_module(&String::from_utf8_lossy(&bytes[line_start..line_end])) {
            if let Some(open) = bytes[line_start..].iter().position(|&b| b == b'{') {
                let end = matching_end(&bytes, line_start + open + 1, b'{', b'}');
                blank(&mut bytes, line_start, end);
                line_start = end;
                continue;
            }
        }
        line_start = line_end;
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

/// Words, `::` and single punctuation characters of masked code, each with its byte offset.
fn tokens(code: &str) -> Vec<(usize, &str)> {
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    let mut out = Vec::new();
    let mut chars = code.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        if c.is_whitespace() {
            continue;
        }
        let mut end = at + c.len_utf8();
        if is_word(c) {
            while let Some(&(next, d)) = chars.peek().filter(|(_, d)| is_word(*d)) {
                end = next + d.len_utf8();
                chars.next();
            }
        } else if c == ':' && chars.peek().is_some_and(|&(_, d)| d == ':') {
            end += 1;
            chars.next();
        }
        out.push((at, &code[at..end]));
    }
    out
}

fn token<'a>(list: &[(usize, &'a str)], i: usize) -> &'a str {
    list.get(i).map_or("", |t| t.1)
}

/// `todo!` or `unimplemented!`.
fn stub_macro<'a>(code: &[(usize, &'a str)]) -> Option<&'a str> {
    (0..code.len()).find_map(|i| {
        let word = token(code, i);
        (matches!(word, "todo" | "unimplemented") && token(code, i + 1) == "!").then_some(word)
    })
}

fn unwrap_calls(code: &[(usize, &str)]) -> usize {
    (0..code.len())
        .filter(|&i| {
            token(code, i) == "."
                && matches!(token(code, i + 1), "unwrap" | "expect")
                && token(code, i + 2) == "("
        })
        .count()
}

/// Reads of the clock or process environment, and detached thread creation.
fn calls_ambient(code: &[(usize, &str)]) -> bool {
    (0..code.len()).any(|i| {
        if token(code, i + 1) != "::" {
            return false;
        }
        let name = token(code, i + 2);
        match token(code, i) {
            "SystemTime" | "Instant" => name == "now",
            "env" => matches!(
                name,
                "var" | "var_os" | "set_var" | "remove_var" | "temp_dir" | "current_dir"
            ),
            "thread" => name == "spawn",
            _ => false,
        }
    })
}

/// First allocation, lock or panic site a `hot_path` body may not contain.
fn banned_in_hot_path(code: &[(usize, &str)]) -> Option<(usize, String)> {
    (0..code.len()).find_map(|i| {
        let (first, second, third) = (token(code, i), token(code, i + 1), token(code, i + 2));
        let banned = match first {
            "vec" | "format" => second == "!",
            "." => {
                matches!(
                    second,
                    "to_string"
                        | "to_owned"
                        | "clone"
                        | "into_boxed_slice"
                        | "collect"
                        | "unwrap"
                        | "expect"
                        | "lock"
                        | "read"
                        | "write"
                ) && (third == "(" || (second == "collect" && third == "::"))
            }
            "Vec" => second == "::" && matches!(third, "new" | "with_capacity" | "from_elem"),
            "String" => second == "::" && matches!(third, "new" | "from" | "with_capacity"),
            "Box" | "Arc" | "Rc" | "Mutex" | "RwLock" => {
                second == "::" && matches!(third, "new" | "pin")
            }
            "HashMap" | "BTreeMap" | "HashSet" | "BTreeSet" => {
                second == "::" && matches!(third, "new" | "with_capacity" | "from")
            }
            _ => false,
        };
        banned.then(|| {
            let shown: String = [first, second, third].concat();
            (code[i].0, shown)
        })
    })
}

/// Byte offset of the `{` that opens the body of the function whose signature starts at `from`;
/// `None` for a declaration that ends in `;`.
fn body_open(bytes: &[u8], from: usize) -> Option<usize> {
    let mut nested = 0usize;
    for (at, &b) in bytes.iter().enumerate().skip(from) {
        match b {
            b'(' | b'[' => nested += 1,
            b')' | b']' => nested = nested.saturating_sub(1),
            b'{' if nested == 0 => return Some(at),
            b';' if nested == 0 => return None,
            _ => {}
        }
    }
    None
}

/// Checks the body of every function tagged `/// hot_path` or `#[doc = "hot_path"]`.
fn hot_path_violations(rel: &str, source: &str, masked: &str, production: &str) -> Vec<String> {
    let original: Vec<&str> = source.lines().collect();
    // Literals blanked but comments kept: tells a real tag from tag text inside a string.
    let commented = mask_source(source, false);
    let commented: Vec<&str> = commented.lines().collect();
    let code: Vec<&str> = masked.lines().collect();
    let live: Vec<&str> = production.lines().collect();
    let offsets: Vec<usize> = masked
        .split_inclusive('\n')
        .scan(0usize, |at, line| {
            let start = *at;
            *at += line.len();
            Some(start)
        })
        .collect();

    let mut violations = Vec::new();
    for (tag, line) in original.iter().enumerate() {
        let kept = commented.get(tag).map_or("", |l| l.trim());
        let is_tag = match line.trim() {
            "/// hot_path" => kept == "/// hot_path",
            "#[doc = \"hot_path\"]" => kept.starts_with("#[doc"),
            _ => false,
        };
        if !is_tag {
            continue;
        }
        let mut at = tag + 1;
        let mut open_brackets = 0i64;
        while let Some(next) = original.get(at).map(|l| l.trim()) {
            let attribute = open_brackets > 0 || next.starts_with("#[");
            if attribute {
                for b in code.get(at).map_or("", |l| *l).bytes() {
                    open_brackets += i64::from(b == b'[') - i64::from(b == b']');
                }
            } else if !(next.is_empty() || next.starts_with("//")) {
                break;
            }
            at += 1;
        }
        let signature = tokens(code.get(at).map_or("", |l| *l));
        let function = (0..signature.len()).find(|&i| token(&signature, i) == "fn");
        let Some(function) = function else {
            violations.push(format!(
                "hot_path tag annotates no function at {rel}:{}",
                tag + 1
            ));
            continue;
        };
        if live.get(at).is_none_or(|l| l.trim().is_empty()) {
            continue; // test-only code
        }
        let start = offsets[at] + signature[function].0;
        let Some(open) = body_open(masked.as_bytes(), start) else {
            continue; // a declaration has no body to check
        };
        let end = matching_end(production.as_bytes(), open + 1, b'{', b'}');
        let body = &production[open..end];
        if let Some((offset, what)) = banned_in_hot_path(&tokens(body)) {
            let line = production[..open + offset].matches('\n').count() + 1;
            violations.push(format!(
                "hot_path banned alloc/lock/unwrap in {rel}:{line}: {what}"
            ));
        }
    }
    violations
}

fn has_safety_comment(lines: &[&str], at: usize) -> bool {
    lines[at].contains("// SAFETY:")
        || lines[at.saturating_sub(SAFETY_LOOKBACK)..at]
            .iter()
            .any(|l| {
                l.contains("// SAFETY:") || l.contains("/// # Safety") || l.contains("// # Safety")
            })
}

/// Counts and hard violations for one source file.
pub fn scan_rust_source_glassbox(
    rel_file: &str,
    original: &str,
    is_bootstrap: bool,
) -> (GlassBoxCrateMetrics, Vec<String>) {
    let mut metrics = GlassBoxCrateMetrics::default();
    let masked = mask_rust_code(original);
    let production = mask_cfg_test_items(&masked);
    let mut errors = hot_path_violations(rel_file, original, &masked, &production);
    let lines: Vec<&str> = original.lines().collect();
    let file_allows_ambient = original.contains("#![allow(ambient_authority)]");

    for (at, code) in production.lines().take(lines.len()).enumerate() {
        let code = tokens(code);
        if code.is_empty() {
            continue;
        }
        if let Some(stub) = stub_macro(&code) {
            errors.push(format!("stub forbidden ({stub}!) at {rel_file}:{}", at + 1));
        }
        let unwraps = unwrap_calls(&code);
        let infallible = lines[at.saturating_sub(1)..=at]
            .iter()
            .any(|l| l.contains("// INFALLIBLE:"));
        if unwraps > 0 && !infallible {
            metrics.unwrap_expect += unwraps;
        }
        if code.iter().any(|t| t.1 == "unsafe") && !has_safety_comment(&lines, at) {
            metrics.undocumented_unsafe += 1;
        }
        if !is_bootstrap && !file_allows_ambient && calls_ambient(&code) {
            let allowed = lines[at.saturating_sub(AMBIENT_MARKER_LOOKBACK)..=at]
                .iter()
                .any(|l| l.contains("ALLOWED_AMBIENT") || l.contains("allow(ambient_authority)"));
            if !allowed {
                metrics.ambient_authority += 1;
            }
        }
    }
    (metrics, errors)
}

/// Targets of `#[path = "..."]` attributes.
fn path_attr_targets(source: &str) -> Vec<&str> {
    source
        .split("#[")
        .skip(1)
        .filter_map(|rest| {
            let rest = rest.trim_start().strip_prefix("path")?.trim_start();
            let rest = rest.strip_prefix('=')?.trim_start().strip_prefix('"')?;
            rest.split_once('"').map(|(target, _)| target)
        })
        .collect()
}

fn walk_rust_files(dir: &Path, out: &mut Vec<PathBuf>) -> Result<(), String> {
    let entries = fs::read_dir(dir).map_err(|e| format!("read {}: {e}", dir.display()))?;
    for entry in entries {
        let path = entry.map_err(|e| format!("dir entry: {e}"))?.path();
        if path.is_dir() {
            walk_rust_files(&path, out)?;
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
    Ok(())
}

/// A crate's `src/` files plus any file inside the repository they include by `#[path]`.
pub fn collect_crate_rust_files(root: &Path, crate_dir: &Path) -> Result<Vec<PathBuf>, String> {
    let src = crate_dir.join("src");
    if !src.is_dir() {
        return Ok(Vec::new());
    }
    let root = canonical(root);
    let mut found = Vec::new();
    walk_rust_files(&src, &mut found)?;
    found.sort();
    let mut queue: VecDeque<PathBuf> = found.iter().map(|p| canonical(p)).collect();
    let mut seen = BTreeSet::new();
    let mut ordered = Vec::new();
    while let Some(path) = queue.pop_front() {
        if !path.is_file() || !seen.insert(path.clone()) {
            continue;
        }
        let text =
            fs::read_to_string(&path).map_err(|e| format!("read {}: {e}", path.display()))?;
        if let Some(parent) = path.parent() {
            queue.extend(
                path_attr_targets(&text)
                    .into_iter()
                    .filter_map(|target| fs::canonicalize(parent.join(target)).ok())
                    .filter(|included| included.starts_with(&root)),
            );
        }
        ordered.push(path);
    }
    Ok(ordered)
}

/// Entrypoints may read the clock and environment.
fn is_bootstrap_path(crate_dir: &Path, file: &Path) -> bool {
    let name = file.file_name().and_then(|n| n.to_str()).unwrap_or("");
    name == "main.rs"
        || name == "build.rs"
        || name.ends_with("_main.rs")
        || file
            .strip_prefix(canonical(crate_dir))
            .is_ok_and(|rel| rel.components().any(|c| c.as_os_str() == "bin"))
}

fn scan_workspace(root: &Path, metadata: MetadataSource<'_>) -> Scan {
    let (crates, mut errors) = load_workspace_crates(root);
    errors.extend(check_native_policy(root, metadata));
    let root_canonical = canonical(root);
    let mut measured = BTreeMap::new();
    for spec in &crates {
        let mut total = GlassBoxCrateMetrics::default();
        match collect_crate_rust_files(root, &spec.dir) {
            Err(e) => errors.push(e),
            Ok(files) => {
                for file in files {
                    let rel = file
                        .strip_prefix(&root_canonical)
                        .unwrap_or(&file)
                        .to_string_lossy()
                        .replace('\\', "/");
                    match fs::read_to_string(&file) {
                        Err(e) => errors.push(format!("read {rel}: {e}")),
                        Ok(source) => {
                            let bootstrap = is_bootstrap_path(&spec.dir, &file);
                            let (found, violations) =
                                scan_rust_source_glassbox(&rel, &source, bootstrap);
                            total.add(&found);
                            errors.extend(violations);
                        }
                    }
                }
            }
        }
        measured.insert(spec.name.clone(), total);
    }
    match read_examples(root, &crates) {
        Ok((examples, dirs)) => errors.extend(example_actuation_violations(&examples, &dirs)),
        Err(e) => errors.push(e),
    }
    let violations = dep_direction_violations(&crates);
    Scan {
        crates,
        measured,
        violations,
        errors,
    }
}

/// Names that let a file send OS input, own the input lease or capture the game window.
/// Module paths are listed too, so a glob import (`use ...::wgc_capture::*`) is caught.
const ACTUATION_NAMES: [&str; 7] = [
    "FailSafeInputActuator",
    "UserInputLease",
    "WgcWindowCapturer",
    "SendInput",
    "safe_input_actuator",
    "user_input_lease",
    "wgc_capture",
];

/// Examples that drove input or capture themselves before the owner's 2026-12-08 rule that live
/// work runs through Maelstrom's host (AGENTS.md, "Live work runs through Maelstrom"). They are
/// being retired into host cards; this list may only shrink. An example removed from it, or
/// deleted, must drop out of the list in the same change.
const RETIRING_ACTUATING_EXAMPLES: [&str; 9] = [
    "crates/maelstrom-platform/examples/exposure_experiment.rs",
    "crates/maelstrom-platform/examples/hud_phase_probe.rs",
    "crates/maelstrom-platform/examples/invariant_probe.rs",
    "crates/maelstrom-platform/examples/key_probe.rs",
    "crates/maelstrom-platform/examples/mc_train.rs",
    "crates/maelstrom-platform/examples/menu_hop.rs",
    "crates/maelstrom-platform/examples/settings_controls.rs",
    "crates/maelstrom-platform/examples/settings_vlm.rs",
    "crates/maelstrom-platform/examples/signal_arena_qualification.rs",
];

/// Whether `source` (comments and strings masked out) names an input, lease or capture type.
fn names_actuation(source: &str) -> bool {
    let masked = mask_rust_code(source);
    tokens(&masked)
        .iter()
        .any(|(_, word)| ACTUATION_NAMES.contains(word))
}

/// Errors for examples outside the retiring list that actuate, and for list entries that no
/// longer exist or no longer actuate (the list must shrink with them). `examples` holds
/// `(repo-relative path, source)` for every `crates/*/examples/*.rs`; `crate_dirs` are the
/// repo-relative directories of the scanned crates, so a list entry is only called gone when
/// its crate was scanned (test fixtures have other crates).
pub fn example_actuation_violations(
    examples: &[(String, String)],
    crate_dirs: &[String],
) -> Vec<String> {
    let mut errors = Vec::new();
    for (rel, source) in examples {
        let listed = RETIRING_ACTUATING_EXAMPLES.contains(&rel.as_str());
        match (names_actuation(source), listed) {
            (true, false) => errors.push(format!(
                "{rel}: examples may not send input, take the input lease or capture the game; \
                 live work runs through Maelstrom's host (AGENTS.md)"
            )),
            (false, true) => errors.push(format!(
                "{rel} no longer actuates: remove it from RETIRING_ACTUATING_EXAMPLES"
            )),
            _ => {}
        }
    }
    for listed in RETIRING_ACTUATING_EXAMPLES {
        let scanned = crate_dirs
            .iter()
            .any(|d| listed.starts_with(&format!("{d}/examples/")));
        if scanned && !examples.iter().any(|(rel, _)| rel == listed) {
            errors.push(format!(
                "{listed} is gone: remove it from RETIRING_ACTUATING_EXAMPLES"
            ));
        }
    }
    errors
}

/// Every `<crate>/examples/*.rs` as `(repo-relative path, source)`, and each crate's
/// repo-relative directory.
type Examples = (Vec<(String, String)>, Vec<String>);
fn read_examples(root: &Path, crates: &[CrateSpec]) -> Result<Examples, String> {
    let root_canonical = canonical(root);
    let rel_of = |p: &Path| {
        let full = canonical(p);
        full.strip_prefix(&root_canonical)
            .unwrap_or(&full)
            .to_string_lossy()
            .replace('\\', "/")
    };
    let dirs = crates.iter().map(|c| rel_of(&c.dir)).collect();
    let mut out = Vec::new();
    for spec in crates {
        let dir = spec.dir.join("examples");
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries {
            let path = entry
                .map_err(|e| format!("read {}: {e}", dir.display()))?
                .path();
            if path.extension().is_some_and(|x| x == "rs") {
                let source = fs::read_to_string(&path)
                    .map_err(|e| format!("read {}: {e}", path.display()))?;
                out.push((rel_of(&path), source));
            }
        }
    }
    out.sort();
    Ok((out, dirs))
}

fn read_baseline(path: &Path) -> Result<Option<Value>, String> {
    if !path.is_file() {
        return Ok(None);
    }
    let raw = fs::read_to_string(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    serde_json::from_str(&raw)
        .map(Some)
        .map_err(|e| format!("parse {}: {e}", path.display()))
}

fn baseline_edges(baseline: &Value) -> BTreeSet<String> {
    list(baseline, "dep_direction_violations")
        .iter()
        .filter_map(Value::as_str)
        .map(String::from)
        .collect()
}

/// Compares a scan with the baseline, returning `(errors, notices)`.
fn compare(scan: &Scan, baseline: &Value) -> (Vec<String>, Vec<String>) {
    let mut errors = Vec::new();
    let mut notices = Vec::new();
    let recorded = baseline_edges(baseline);
    for edge in scan.violations.difference(&recorded) {
        errors.push(format!("dependency-direction violation: {edge}"));
    }
    for edge in recorded.difference(&scan.violations) {
        errors.push(format!(
            "resolved dependency-direction baseline entry '{edge}' must be removed from the baseline"
        ));
    }
    let crates = baseline["crates"].as_object();
    for (name, found) in &scan.measured {
        let Some(entry) = crates.and_then(|c| c.get(name)) else {
            errors.push(format!("crate '{name}' missing from {BASELINE_REL}"));
            continue;
        };
        for (key, current) in METRIC_KEYS.iter().zip(found.counts()) {
            match entry[*key].as_u64() {
                None => errors.push(format!("crate '{name}' missing {key} baseline")),
                Some(limit) if current as u64 > limit => errors.push(format!(
                    "ratchet regression in {name}.{key}: current {current} > baseline {limit}"
                )),
                Some(limit) if (current as u64) < limit => {
                    notices.push(format!("tightened {name}.{key}: {limit} -> {current}"));
                }
                Some(_) => {}
            }
        }
    }
    for stale in crates.into_iter().flat_map(|c| c.keys()) {
        if !scan.measured.contains_key(stale) {
            errors.push(format!(
                "stale crate '{stale}' in {BASELINE_REL} no longer exists in workspace"
            ));
        }
    }
    (errors, notices)
}

/// Runs every GlassBox invariant over `root`; `exact` also fails on counts that could be lowered.
pub fn check_workspace(
    root: &Path,
    baseline_path: &Path,
    exact: bool,
    metadata: MetadataSource<'_>,
) -> Result<GlassBoxWorkspaceReport, Vec<String>> {
    let mut scan = scan_workspace(root, metadata);
    let mut notices = Vec::new();
    match read_baseline(baseline_path) {
        Err(e) => scan.errors.push(e),
        Ok(None) => scan.errors.push(format!(
            "missing GlassBox baseline {}",
            baseline_path.display()
        )),
        Ok(Some(baseline)) => {
            let (errors, found) = compare(&scan, &baseline);
            scan.errors.extend(errors);
            notices = found;
        }
    }
    if exact {
        scan.errors.append(&mut notices);
    }
    if !scan.errors.is_empty() {
        return Err(scan.errors);
    }
    let mut total = GlassBoxCrateMetrics::default();
    scan.measured.values().for_each(|m| total.add(m));
    Ok(GlassBoxWorkspaceReport {
        crate_count: scan.measured.len(),
        total_unwrap_expect: total.unwrap_expect,
        total_undocumented_unsafe: total.undocumented_unsafe,
        total_ambient_authority: total.ambient_authority,
        per_crate: scan.measured,
        notices,
    })
}

/// The repository gate: `deny.toml` present and every invariant within its baseline.
pub fn verify_glassbox_baseline(root: &Path) -> Result<GlassBoxWorkspaceReport, String> {
    if !root.join("deny.toml").exists() {
        return Err(String::from("missing deny.toml at repo root"));
    }
    check_workspace(root, &root.join(BASELINE_REL), false, &|target| {
        cargo_metadata(root, target)
    })
    .map_err(|errors| errors.join("; "))
}

fn quoted(value: &str) -> String {
    Value::from(value).to_string()
}

/// The baseline file, in the key order it has always had.
fn render_baseline(scan: &Scan) -> String {
    let edges: Vec<String> = scan
        .violations
        .iter()
        .map(|e| format!("\n    {}", quoted(e)))
        .collect();
    let edges = if edges.is_empty() {
        String::from("[]")
    } else {
        format!("[{}\n  ]", edges.join(","))
    };
    let crates: Vec<String> = scan
        .measured
        .iter()
        .map(|(name, m)| {
            let profile = scan
                .crates
                .iter()
                .find(|c| &c.name == name)
                .and_then(|c| c.profile)
                .map_or("unknown", |p| p.0);
            let counts: Vec<String> = METRIC_KEYS
                .iter()
                .zip(m.counts())
                .map(|(key, count)| format!("      {}: {count}", quoted(key)))
                .collect();
            format!(
                "    {}: {{\n      \"profile\": {},\n{}\n    }}",
                quoted(name),
                quoted(profile),
                counts.join(",\n")
            )
        })
        .collect();
    format!(
        "{{\n  \"schema_version\": 2,\n  \"description\": \"GlassBox baseline (PROP-GLASSBOX-01): \
         exact-set ratchet on dep_direction_violations and monotonically non-increasing per-crate \
         counts.\",\n  \"dep_direction_violations\": {edges},\n  \"crates\": {{\n{}\n  }}\n}}\n",
        crates.join(",\n")
    )
}

/// Rewrites the baseline from a clean scan. Without `allow_increase` (an owner override) it never
/// raises a count or records a new direction violation.
pub fn update_glassbox_baseline(
    root: &Path,
    baseline_path: &Path,
    allow_increase: bool,
    metadata: MetadataSource<'_>,
) -> Result<(), String> {
    let mut scan = scan_workspace(root, metadata);
    if !allow_increase {
        match read_baseline(baseline_path)? {
            None => {
                scan.errors.extend(scan.violations.iter().map(|e| {
                    format!("dependency-direction violation present on fresh baseline: {e}")
                }))
            }
            Some(previous) => {
                for edge in scan.violations.difference(&baseline_edges(&previous)) {
                    scan.errors.push(format!(
                        "refusing to add new dependency-direction violation '{edge}'"
                    ));
                }
                for (name, found) in &scan.measured {
                    let Some(entry) = previous["crates"].get(name) else {
                        continue;
                    };
                    for (key, current) in METRIC_KEYS.iter().zip(found.counts()) {
                        let limit = entry[*key].as_u64().unwrap_or(0);
                        if current as u64 > limit {
                            scan.errors.push(format!(
                                "refusing to raise {name}.{key} from {limit} to {current}"
                            ));
                        }
                    }
                }
            }
        }
    }
    if !scan.errors.is_empty() {
        return Err(scan.errors.join("; "));
    }
    fs::write(baseline_path, render_baseline(&scan))
        .map_err(|e| format!("write {}: {e}", baseline_path.display()))
}

#[cfg(test)]
mod tests {
    // Parity cases carried over from the Python checker's tests, plus one case for every
    // way this checker is deliberately stricter. Fixtures are throwaway workspaces on disk.

    use super::*;
    use serde_json::json;

    /// A temporary workspace, removed when the test ends.
    struct Workspace(PathBuf);

    impl Workspace {
        fn new(label: &str) -> Self {
            let root =
                std::env::temp_dir().join(format!("glassbox-{label}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&root);
            fs::create_dir_all(&root).expect("mkdir fixture");
            Self(root)
        }

        fn write(&self, rel: &str, body: &str) {
            let path = self.0.join(rel);
            fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
            fs::write(path, body).expect("write fixture");
        }

        fn members(&self, members: &[&str]) {
            let quoted: Vec<String> = members.iter().map(|m| format!("\"{m}\"")).collect();
            self.write(
                "Cargo.toml",
                &format!("[workspace]\nmembers = [{}]\n", quoted.join(", ")),
            );
        }

        fn member(&self, rel: &str, name: &str, profile: &str, extra: &str, lib: &str) {
            self.write(
                &format!("{rel}/Cargo.toml"),
                &format!(
                    "[package]\nname = \"{name}\"\n[package.metadata.maelstrom]\nprofile = \
                     \"{profile}\"\n{extra}"
                ),
            );
            self.write(&format!("{rel}/src/lib.rs"), lib);
        }

        fn baseline(&self) -> PathBuf {
            self.0.join("base.json")
        }

        fn check(&self) -> Result<GlassBoxWorkspaceReport, Vec<String>> {
            check_workspace(&self.0, &self.baseline(), false, &no_metadata)
        }

        fn update(&self) -> Result<(), String> {
            update_glassbox_baseline(&self.0, &self.baseline(), false, &no_metadata)
        }
    }

    impl Drop for Workspace {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn no_metadata(target: &str) -> Result<Value, String> {
        Err(format!("fixture has no metadata for {target}"))
    }

    fn counts(source: &str) -> (GlassBoxCrateMetrics, Vec<String>) {
        scan_rust_source_glassbox("crates/fake/src/lib.rs", source, false)
    }

    #[test]
    fn injected_failures_are_counted_and_exemptions_honoured() {
        let bad = "fn leaky() {\n    let _ = Some(1).unwrap();\n    let _ = std::env::var(\"HOME\");\n    \
                   unsafe { core::hint::black_box(1); }\n    todo!();\n}\n";
        let (found, errors) = counts(bad);
        assert_eq!(found.counts(), [1, 1, 1]);
        assert_eq!(errors.len(), 1);
        assert!(errors[0].contains("todo!"));

        let clean = r##"
    // todo!() and .unwrap() inside a comment do not count.
    fn clean_fn() {
        let _s = "todo!() unsafe SystemTime::now() .unwrap()";
        let _r = r#"unimplemented!() .expect("x")"#;
        let _c = ('"', b'\'', '\u{10FFFF}');
        // INFALLIBLE: constant Some
        let _ = Some(1).unwrap();
        // ALLOWED_AMBIENT: explicit test marker
        let _ = std::time::SystemTime::now();
        // SAFETY: pure no-op
        unsafe { core::hint::black_box(1); }
    }

    #[cfg(test)]
    mod tests {
        fn test_only() {
            let _ = Some(1).unwrap();
            todo!();
        }
    }
    "##;
        let (found, errors) = counts(clean);
        assert_eq!(found.counts(), [0, 0, 0]);
        assert!(errors.is_empty(), "{errors:?}");
    }

    #[test]
    fn new_examples_may_not_actuate_and_the_retiring_list_only_shrinks() {
        let ex = |rel: &str, src: &str| (rel.to_string(), src.to_string());
        let dirs = vec!["crates/maelstrom-platform".to_string()];
        let mut all: Vec<(String, String)> = RETIRING_ACTUATING_EXAMPLES
            .iter()
            .map(|r| ex(r, "use maelstrom_platform::wgc_capture::WgcWindowCapturer;"))
            .collect();
        assert!(example_actuation_violations(&all, &dirs).is_empty());
        // A new example that sends input fails; naming it only in a comment or string does not.
        all.push(ex(
            "crates/maelstrom-platform/examples/new_probe.rs",
            "fn main() { let a = FailSafeInputActuator::new(); }",
        ));
        all.push(ex(
            "crates/maelstrom-platform/examples/offline.rs",
            "// no SendInput here\nfn main() { let s = \"UserInputLease\"; }",
        ));
        let errors = example_actuation_violations(&all, &dirs);
        assert_eq!(errors.len(), 1, "{errors:?}");
        assert!(errors[0].contains("new_probe.rs"));
        // A listed example that stopped actuating, or was deleted, must leave the list.
        all.truncate(RETIRING_ACTUATING_EXAMPLES.len());
        all[0].1 = String::from("fn main() {}");
        all.remove(1);
        let errors = example_actuation_violations(&all, &dirs);
        assert_eq!(errors.len(), 2, "{errors:?}");
        // A workspace without that crate (a test fixture) reports nothing missing.
        assert!(example_actuation_violations(&[], &[]).is_empty());
    }

    #[test]
    fn ambient_calls_after_a_keyword_and_non_test_modules_are_not_hidden() {
        let source = "fn now() -> Instant {\n    return Instant::now();\n}\n\
                      mod testing {\n    fn f() { Some(1).unwrap(); }\n}\n";
        let (found, _) = counts(source);
        assert_eq!(found.counts(), [1, 0, 1]);
    }

    #[test]
    fn hot_path_bodies_reject_allocation_lock_and_unwrap() {
        let source = "/// hot_path\npub fn bad_alloc(x: i32) -> String {\n    format!(\"{x}\")\n}\n\
            /// hot_path\npub fn bad_lock(m: &Mutex<u32>) -> u32 {\n    *m.lock().unwrap()\n}\n\
            /// hot_path\n#[inline]\n// note\npub fn array(a: [u8; 4]) {\n    a.iter().collect::<Vec<_>>();\n}\n\
            /// hot_path\npub struct NotAFunction;\n";
        let (_, errors) = counts(source);
        assert_eq!(errors.len(), 4, "{errors:?}");
        assert!(errors[2].contains("lib.rs:13"), "{errors:?}");
        assert!(errors[3].contains("annotates no function"), "{errors:?}");

        let fine = "/// hot_path\npub fn fast(a: u64) -> u64 {\n    // vec![1] and x.lock() in a comment\n    \
                    a ^ 1\n}\n/// hot_path\nfn declared(a: u8);\n\
                    const TEXT: &str = \"\n/// hot_path\n\";\n\
                    #[cfg(test)]\nmod tests {\n    /// hot_path\n    fn t() { vec![1]; }\n}\n";
        let (_, errors) = counts(fine);
        assert!(errors.is_empty(), "{errors:?}");
    }

    #[test]
    fn direction_ratchet_is_an_exact_set_including_target_dependencies() {
        let ws = Workspace::new("direction");
        ws.members(&["crates/k", "crates/p"]);
        let upward = "[target.'cfg(windows)'.dependencies]\nm-p = { path = \"../p\" }\n";
        ws.member("crates/k", "m-k", "kernel", upward, "pub fn k() {}\n");
        ws.member("crates/p", "m-p", "presentation", "", "pub fn p() {}\n");
        let refused = ws.update().expect_err("new edge on a fresh baseline");
        assert!(
            refused.contains("m-k (kernel) -> m-p (presentation)"),
            "{refused}"
        );

        ws.member("crates/k", "m-k", "kernel", "", "pub fn k() {}\n");
        ws.update().expect("clean baseline");
        assert!(ws.check().expect("clean").notices.is_empty());

        ws.member("crates/k", "m-k", "kernel", upward, "pub fn k() {}\n");
        let errors = ws.check().expect_err("new edge");
        assert!(
            errors[0].starts_with("dependency-direction violation"),
            "{errors:?}"
        );

        ws.member("crates/k", "m-k", "kernel", "", "pub fn k() {}\n");
        let recorded = fs::read_to_string(ws.baseline())
            .expect("baseline")
            .replace(
                "\"dep_direction_violations\": []",
                "\"dep_direction_violations\": [\"m-k (kernel) -> m-p (presentation)\"]",
            );
        fs::write(ws.baseline(), recorded).expect("write baseline");
        let errors = ws.check().expect_err("stale edge");
        assert!(
            errors[0].starts_with("resolved dependency-direction"),
            "{errors:?}"
        );
    }

    #[test]
    fn counts_may_fall_but_never_rise_and_stale_or_unprofiled_crates_fail() {
        let ws = Workspace::new("ratchet");
        ws.members(&["crates/k"]);
        let documented =
            "pub fn ok(v: Option<i32>, p: *const u8) -> i32 {\n    // INFALLIBLE: const\n    \
                          let a = v.unwrap();\n    // SAFETY: caller upholds non-null\n    \
                          let _ = unsafe { *p };\n    a\n}\n";
        ws.member("crates/k", "m-k", "kernel", "", documented);
        ws.write(
            "crates/k/src/main.rs",
            "fn main() { let _ = Instant::now(); }\n",
        );
        ws.update().expect("baseline");
        assert_eq!(ws.check().expect("pass").total_ambient_authority, 0);

        let regressed = "pub fn bad(v: Option<i32>, p: *const u8) {\n    v.unwrap();\n    \
                         let _ = unsafe { *p };\n    let _ = std::time::Instant::now();\n}\n";
        ws.write("crates/k/src/lib.rs", regressed);
        assert_eq!(ws.check().expect_err("regressed").len(), 3);
        assert!(ws
            .update()
            .expect_err("refused")
            .contains("refusing to raise"));
        update_glassbox_baseline(&ws.0, &ws.baseline(), true, &no_metadata)
            .expect("owner override");

        ws.write("crates/k/src/lib.rs", "pub fn fixed() {}\n");
        assert_eq!(ws.check().expect("fell").notices.len(), 3);
        let exact = check_workspace(&ws.0, &ws.baseline(), true, &no_metadata);
        assert_eq!(exact.expect_err("exact").len(), 3);

        ws.member("crates/k", "renamed", "someday", "", "pub fn fixed() {}\n");
        let errors = ws.check().expect_err("unknown crate").join("\n");
        for expected in ["profile", "missing from", "stale crate 'm-k'"] {
            assert!(errors.contains(expected), "{expected}: {errors}");
        }
        assert!(Workspace::new("empty").check().is_err());
    }

    #[test]
    fn native_policy_pins_versions_owners_and_bans_kernel_ownership() {
        let ws = Workspace::new("native");
        let metadata = |_: &str| {
            Ok(json!({
                "workspace_members": ["m-plat 0.1.0", "m-other 0.1.0"],
                "packages": [
                    {"id": "m-plat 0.1.0", "name": "m-plat", "version": "0.1.0", "links": null,
                     "dependencies": [{"name": "foo-sys"}]},
                    {"id": "m-other 0.1.0", "name": "m-other", "version": "0.1.0", "links": null,
                     "dependencies": []},
                    {"id": "foo-sys 1.2.3", "name": "foo-sys", "version": "1.2.3", "links": "foo",
                     "dependencies": []}
                ],
                "resolve": {"nodes": [
                    {"id": "m-plat 0.1.0", "deps": [{"pkg": "foo-sys 1.2.3"}]},
                    {"id": "m-other 0.1.0", "deps": []},
                    {"id": "foo-sys 1.2.3", "deps": []}
                ]}
            }))
        };
        let policy = |version: &str, just: &str, owner: &str| {
            ws.write(
                NATIVE_POLICY_REL,
                &format!(
                    "[[allowed]]\nname = \"foo-sys\"\nversion = \"{version}\"\njustification = \
                     \"{just}\"\nowning_adapter = [\"{owner}\"]\n"
                ),
            );
            check_native_policy(&ws.0, &metadata).join("\n")
        };
        assert_eq!(policy("1.2.3", "adapter", "m-plat"), "");
        assert!(policy("1.2.0", "stale", "m-plat").contains("undeclared package"));
        assert!(policy("1.2.3", "wrong", "m-other").contains("unauthorized reacher"));
        assert!(policy("1.2.3", "leak", "maelstrom-core").contains("pure kernel crate"));
        assert!(policy("1.2.3", " ", "m-plat").contains("justification"));
        assert!(!policy("1.2.3", "adapter", " ").is_empty());

        policy("1.2.3", "adapter", "m-plat");
        assert!(check_native_policy(&ws.0, &no_metadata)[0].contains("cargo metadata failed"));
        let hollow = |_: &str| Ok(json!({}));
        assert!(check_native_policy(&ws.0, &hollow)[0].contains("resolved nothing"));
        fs::remove_file(ws.0.join(NATIVE_POLICY_REL)).expect("remove policy");
        assert!(check_native_policy(&ws.0, &metadata).is_empty());
        ws.write("Cargo.lock", "");
        assert!(check_native_policy(&ws.0, &metadata)[0].contains("missing"));
    }

    #[test]
    fn rewriting_the_repository_baseline_reproduces_the_checked_in_file() {
        let root = crate::repo_root().expect("repo root");
        let metadata = |target: &str| cargo_metadata(&root, target);
        let scan = scan_workspace(&root, &metadata);
        assert!(scan.errors.is_empty(), "{:?}", scan.errors);
        let checked_in = fs::read_to_string(root.join(BASELINE_REL)).expect("baseline");
        assert_eq!(render_baseline(&scan), checked_in.replace("\r\n", "\n"));
    }
}
