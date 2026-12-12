//! Discovers every Rust module in the workspace and writes a `ModuleRegistry` for each one that
//! does not declare its own, so the data service's master registry covers the whole project under
//! one contract. Also lists modules no other module appears to use.
//!
//! This reads source text. A discovered entry states only what the text shows: the module exists,
//! which data topics it names and which modules it refers to. It claims no behaviour.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

const TOPICS: [&str; 6] = [
    "Context",
    "Knowledge",
    "Intent",
    "Resources",
    "Actions",
    "Governance",
];

struct Module {
    /// Matches `module_path!()` for modules laid out by file name.
    id: String,
    code: String,
    items: Vec<String>,
    /// Capability names of a module that declares its own registry.
    declared: Option<Vec<String>>,
}

fn rust_files(dir: &Path, found: &mut Vec<PathBuf>) -> Result<(), String> {
    for entry in fs::read_dir(dir).map_err(|e| format!("read {}: {e}", dir.display()))? {
        let path = entry.map_err(|e| e.to_string())?.path();
        if path.is_dir() {
            if path.file_name().is_some_and(|n| n != "tests") {
                rust_files(&path, found)?;
            }
        } else if path.extension().is_some_and(|x| x == "rs") {
            found.push(path);
        }
    }
    Ok(())
}

/// Source without comments, re-exports, module lines or the trailing test module.
fn code_of(source: &str) -> String {
    let mut code = String::new();
    let mut lines = source.lines().peekable();
    let mut reexport = false;
    let mut registry = false;
    while let Some(line) = lines.next() {
        let text = line.trim_start();
        // A declaration's names and field text are not use of another module.
        registry |= line.starts_with("pub const REGISTRY: ModuleRegistry");
        if registry {
            registry = line.trim_end() != "};";
            continue;
        }
        if text.starts_with("#[cfg(test)]")
            && lines
                .peek()
                .is_some_and(|n| n.trim_start().starts_with("mod "))
        {
            break;
        }
        reexport |= text.starts_with("pub use ");
        if reexport {
            reexport = !text.contains(';');
            continue;
        }
        if text.starts_with("//") || text.starts_with("pub mod ") || text.starts_with("mod ") {
            continue;
        }
        code.push_str(line);
        code.push('\n');
    }
    code
}

/// Names of top-level `pub` items.
fn items_of(code: &str) -> Vec<String> {
    code.lines()
        .filter_map(|line| {
            let rest = line.strip_prefix("pub ")?;
            let rest = [
                "struct ", "enum ", "trait ", "fn ", "const ", "static ", "type ",
            ]
            .iter()
            .find_map(|kind| rest.strip_prefix(kind))?;
            let name: String = rest
                .chars()
                .take_while(|c| c.is_alphanumeric() || *c == '_')
                .collect();
            (!name.is_empty() && name != "REGISTRY").then_some(name)
        })
        .collect()
}

fn declared_capabilities(source: &str) -> Option<Vec<String>> {
    if !source
        .lines()
        .any(|l| l.starts_with("pub const REGISTRY: ModuleRegistry"))
    {
        return None;
    }
    Some(
        source
            .lines()
            .filter_map(|l| l.trim().strip_prefix("capability: \""))
            .filter_map(|l| l.split('"').next())
            .map(str::to_string)
            .collect(),
    )
}

fn words(code: &str) -> BTreeSet<&str> {
    code.split(|c: char| !(c.is_alphanumeric() || c == '_'))
        .filter(|w| !w.is_empty())
        .collect()
}

fn names_path(code: &str, stem: &str) -> bool {
    code.match_indices(&format!("{stem}::"))
        .any(|(at, _)| !code[..at].ends_with(|c: char| c.is_alphanumeric() || c == '_'))
}

fn discover(root: &Path) -> Result<Vec<Module>, String> {
    let mut roots: Vec<(String, PathBuf, String)> = Vec::new();
    let crates = root.join("crates");
    for entry in fs::read_dir(&crates).map_err(|e| e.to_string())? {
        let folder = entry.map_err(|e| e.to_string())?.path();
        if folder.join("src").is_dir() {
            let name = folder.file_name().unwrap_or_default().to_string_lossy();
            roots.push((name.replace('-', "_"), folder.join("src"), String::new()));
        }
    }
    let navigation = root.join("MaelstromNavigation");
    for (dir, prefix) in [("src", ""), ("rust", "rust::")] {
        if navigation.join(dir).is_dir() {
            roots.push((
                "maelstrom_navigation".into(),
                navigation.join(dir),
                prefix.into(),
            ));
        }
    }
    let mut modules = BTreeMap::new();
    for (krate, dir, prefix) in roots {
        println!("cargo:rerun-if-changed={}", dir.display());
        let mut files = Vec::new();
        rust_files(&dir, &mut files)?;
        for file in files {
            let relative = file.strip_prefix(&dir).map_err(|e| e.to_string())?;
            let mut path = relative
                .with_extension("")
                .to_string_lossy()
                .replace(['\\', '/'], "::");
            if let Some(parent) = path.strip_suffix("::mod") {
                path = parent.to_string();
            }
            let source =
                fs::read_to_string(&file).map_err(|e| format!("read {}: {e}", file.display()))?;
            let id = format!("{krate}::{prefix}{path}");
            let code = code_of(&source);
            modules.insert(
                id.clone(),
                Module {
                    id,
                    items: items_of(&code),
                    declared: declared_capabilities(&source),
                    code,
                },
            );
        }
    }
    if modules.len() < 100 {
        return Err(format!("only {} modules discovered", modules.len()));
    }
    Ok(modules.into_values().collect())
}

/// For each module, the indexes of the other modules that appear to use it.
fn users(modules: &[Module]) -> Vec<BTreeSet<usize>> {
    let vocabulary: Vec<BTreeSet<&str>> = modules.iter().map(|m| words(&m.code)).collect();
    let mut definitions: BTreeMap<&str, u32> = BTreeMap::new();
    for item in modules.iter().flat_map(|m| &m.items) {
        *definitions.entry(item).or_default() += 1;
    }
    modules
        .iter()
        .enumerate()
        .map(|(at, module)| {
            let krate = module.id.split("::").next().unwrap_or_default();
            let stem = module.id.rsplit("::").next().unwrap_or_default();
            // A name defined in one place only identifies its module, even through a re-export.
            let unique: Vec<&str> = module
                .items
                .iter()
                .map(String::as_str)
                .filter(|item| definitions.get(item) == Some(&1))
                .collect();
            (0..modules.len())
                .filter(|other| *other != at)
                .filter(|other| {
                    let o = &modules[*other];
                    // A stack names every declared module without using any of them.
                    if o.id.ends_with("::module_registries") {
                        return false;
                    }
                    let reachable = o.id.split("::").next() == Some(krate)
                        || vocabulary[*other].contains(krate);
                    (reachable && names_path(&o.code, stem))
                        || unique.iter().any(|item| vocabulary[*other].contains(item))
                })
                .collect()
        })
        .collect()
}

fn is_entry_point(id: &str) -> bool {
    id.contains("::bin::") || id.ends_with("::lib") || id.ends_with("main")
}

fn identity(id: &str) -> String {
    format!("module.{}", id.replace("::", "."))
}

fn main() -> Result<(), String> {
    let manifest = std::env::var("CARGO_MANIFEST_DIR").map_err(|e| e.to_string())?;
    let root = Path::new(&manifest).join("../..");
    println!("cargo:rerun-if-changed=build.rs");
    let modules = discover(&root)?;
    let users = users(&modules);

    let mut calls = vec![BTreeSet::new(); modules.len()];
    for (used, by) in users.iter().enumerate() {
        let target = &modules[used];
        let capability = match &target.declared {
            Some(names) => names.first().cloned(),
            None => Some(identity(&target.id)),
        };
        if let Some(capability) = capability {
            for caller in by {
                calls[*caller].insert(capability.clone());
            }
        }
    }

    let mut out = String::from(
        "/// A registry for every module that does not declare its own.\n\
         pub static DISCOVERED: &[&ModuleRegistry] = &[\n",
    );
    for (at, module) in modules.iter().enumerate() {
        if module.declared.is_some() {
            continue;
        }
        let topics: Vec<String> = TOPICS
            .iter()
            .filter(|t| module.code.contains(&format!("DataTopic::{t}")))
            .map(|t| format!("DataTopic::{t}"))
            .collect();
        let calls: Vec<&String> = calls[at].iter().collect();
        out.push_str(&format!(
            "&ModuleRegistry {{ module: {:?}, provides: &[CallSpec {{ capability: {:?}, inputs: &[], outputs: &[], subscribes: &[{}], publishes: &[] }}], calls: &{:?} }},\n",
            module.id,
            identity(&module.id),
            topics.join(", "),
            calls,
        ));
    }
    let unused: Vec<&String> = modules
        .iter()
        .zip(&users)
        .filter(|(m, by)| by.is_empty() && !is_entry_point(&m.id))
        .map(|(m, _)| &m.id)
        .collect();
    out.push_str(&format!(
        "];\n/// Modules, other than entry points, that no other module's code appears to use.\n\
         pub static UNUSED: &[&str] = &{unused:?};\n"
    ));
    let target = std::env::var("OUT_DIR").map_err(|e| e.to_string())?;
    fs::write(Path::new(&target).join("module_catalog.rs"), out).map_err(|e| e.to_string())
}
