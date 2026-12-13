//! Accountability ratchet for the master registry: every source module under `crates/*/src` owns a
//! `const REGISTRY: ModuleRegistry` or is listed in `unregistered_modules.txt`. That list may only
//! shrink. A registry outside `maelstrom-core` must also appear in its crate's stack.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

const UNREGISTERED: &str = include_str!("unregistered_modules.txt");
const MARKER: &str = "const REGISTRY: ModuleRegistry";

fn rust_files(dir: &Path, found: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).expect("readable source folder") {
        let path = entry.expect("readable entry").path();
        if path.is_dir() {
            rust_files(&path, found);
        } else if path.extension().is_some_and(|x| x == "rs") {
            found.push(path);
        }
    }
}

/// `<crate folder>/<path under src without .rs>` mapped to source text.
fn modules() -> BTreeMap<String, String> {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut modules = BTreeMap::new();
    for entry in fs::read_dir(&crates).expect("readable crates folder") {
        let folder = entry.expect("readable entry").path();
        let src = folder.join("src");
        if !src.is_dir() {
            continue;
        }
        let name = folder
            .file_name()
            .expect("crate folder name")
            .to_string_lossy();
        let mut files = Vec::new();
        rust_files(&src, &mut files);
        for file in files {
            let relative = file.strip_prefix(&src).expect("file under src");
            let module = relative
                .with_extension("")
                .to_string_lossy()
                .replace('\\', "/");
            let text = fs::read_to_string(&file).expect("readable source");
            modules.insert(format!("{name}/{module}"), text);
        }
    }
    modules
}

fn registered(source: &str) -> bool {
    source
        .lines()
        .any(|l| l.starts_with(&format!("pub {MARKER}")))
}

#[test]
fn every_module_is_registered_or_listed_and_the_list_only_shrinks() {
    let listed: BTreeSet<&str> = UNREGISTERED
        .lines()
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .collect();
    let found = modules();
    assert!(found.len() > 100, "only {} modules found", found.len());
    let new: Vec<&String> = found
        .iter()
        .filter(|(id, text)| !registered(text) && !listed.contains(id.as_str()))
        .map(|(id, _)| id)
        .collect();
    assert!(new.is_empty(), "give these modules a REGISTRY: {new:#?}");
    // A listed file that is absent is allowed: it may exist only in another worker's checkout.
    let stale: Vec<&String> = found
        .iter()
        .filter(|(id, text)| registered(text) && listed.contains(id.as_str()))
        .map(|(id, _)| id)
        .collect();
    assert!(
        stale.is_empty(),
        "remove from unregistered_modules.txt: {stale:#?}"
    );
}

#[test]
fn every_w101_registry_is_in_the_w101_stack() {
    let found = modules();
    let stack = &found["maelstrom-w101/module_registries"];
    let missing: Vec<&str> = found
        .iter()
        .filter(|(_, text)| registered(text))
        .filter_map(|(id, _)| id.strip_prefix("maelstrom-w101/"))
        .filter(|name| *name != "module_registries")
        .filter(|name| !stack.contains(&format!("&crate::{}::REGISTRY", name.replace('/', "::"))))
        .collect();
    assert!(missing.is_empty(), "add to STACK: {missing:?}");
}
