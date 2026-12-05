//! Caller and provider alignment inside the game packs. It only reads.
//!
//! For every `games/<slug>/` with a manifest: intent capabilities, deck calls and build-spec steps
//! must name something the same manifest declares, and every card a function lists as dependent must
//! be a deck of that pack or an entry in [`REGISTER`]. A function reachable from a deck must list
//! that deck, because rolling a binding back reports only the listed cards.
//!
//! Resolving says a name is declared, not that it works. Names that resolve only to an unverified
//! skeleton slot are reported, not failed. `verify-packs` validates the build specs further, but it
//! loads a runtime crate and so is absent from the commit gate; this check is in it.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use serde_json::Value;

use crate::capability_checks::load_bounded_json;

/// Cards that manifests depend on but their pack's `decks.json` does not define. One per line:
/// `<slug> <card> <source file defining it, or - when nothing does>`.
pub const REGISTER: &str = "crates/xtask/pack_external_cards.txt";
/// Largest pack file read; the biggest checked one today is a few tens of KiB.
const MAX_PACK_BYTES: u64 = 1024 * 1024;

/// What one run covered.
#[derive(Debug, Default)]
pub struct Report {
    pub packs: usize,
    /// Intent, deck, build-step and dependent-card references that were resolved.
    pub references: usize,
    /// Calls that resolve only to a skeleton slot not marked `Verified`.
    pub unverified: Vec<String>,
    /// Dependent cards the register records as defined nowhere.
    pub undefined: Vec<String>,
}

struct Function {
    verified: bool,
    dependents: BTreeSet<String>,
}

struct Pack {
    slug: String,
    functions: BTreeMap<String, Function>,
    data: BTreeSet<String>,
}

fn items<'a>(value: &'a Value, what: &str) -> Result<&'a Vec<Value>, String> {
    value
        .as_array()
        .ok_or_else(|| format!("{what}: expected a list"))
}

fn text<'a>(value: &'a Value, key: &str, what: &str) -> Result<&'a str, String> {
    value
        .get(key)
        .and_then(Value::as_str)
        .filter(|found| !found.is_empty())
        .ok_or_else(|| format!("{what}: missing '{key}'"))
}

fn optional(path: &Path, label: &str) -> Result<Option<Value>, String> {
    if !path.exists() {
        return Ok(None);
    }
    load_bounded_json(path, MAX_PACK_BYTES, label).map(Some)
}

fn load_pack(slug: &str, manifest: &Value) -> Result<Pack, String> {
    let mut functions: BTreeMap<String, Function> = BTreeMap::new();
    for section in ["requires_functions", "skeleton_slots"] {
        let Some(entries) = manifest.get(section) else {
            continue;
        };
        let entries = entries
            .as_object()
            .ok_or_else(|| format!("games/{slug}: '{section}' is not a map"))?;
        for (name, body) in entries {
            let found = functions.entry(name.clone()).or_insert(Function {
                verified: false,
                dependents: BTreeSet::new(),
            });
            found.verified |= body.get("status").and_then(Value::as_str) == Some("Verified");
            if let Some(cards) = body.get("dependent_cards") {
                for card in items(cards, &format!("games/{slug} '{name}' dependent_cards"))? {
                    let card = card.as_str().ok_or_else(|| {
                        format!("games/{slug} '{name}': a dependent card is not a name")
                    })?;
                    found.dependents.insert(card.to_string());
                }
            }
        }
    }
    let data = manifest
        .get("provides_data")
        .and_then(Value::as_object)
        .map(|entries| entries.keys().cloned().collect())
        .unwrap_or_default();
    Ok(Pack {
        slug: slug.to_string(),
        functions,
        data,
    })
}

impl Pack {
    /// Resolves one call. `readable` also admits observed data, which an intent or a build step may
    /// name but a deck leaf may not.
    fn resolve(
        &self,
        name: &str,
        readable: bool,
        caller: &str,
        report: &mut Report,
        errors: &mut Vec<String>,
    ) {
        report.references += 1;
        match self.functions.get(name) {
            Some(found) if !found.verified => report
                .unverified
                .push(format!("{}: {caller} -> {name}", self.slug)),
            Some(_) => {}
            None if readable && self.data.contains(name) => {}
            None => errors.push(format!(
                "games/{}: {caller} calls '{name}', which the manifest does not declare",
                self.slug
            )),
        }
    }
}

/// Every action reachable from `deck`, following sub-decks; a cycle or missing sub-deck is an error.
fn reachable(
    decks: &BTreeMap<String, Vec<(Option<String>, Option<String>)>>,
    deck: &str,
    path: &mut Vec<String>,
    found: &mut BTreeSet<String>,
) -> Result<(), String> {
    if path.iter().any(|seen| seen == deck) {
        return Err(format!("deck cycle through '{deck}'"));
    }
    let entries = decks
        .get(deck)
        .ok_or_else(|| format!("sub-deck '{deck}' is not defined"))?;
    path.push(deck.to_string());
    for (sub, leaf) in entries {
        if let Some(sub) = sub {
            reachable(decks, sub, path, found)?;
        }
        found.extend(leaf.clone());
    }
    path.pop();
    Ok(())
}

fn check_decks(
    pack: &Pack,
    raw: &Value,
    report: &mut Report,
    errors: &mut Vec<String>,
) -> Result<BTreeSet<String>, String> {
    let slug = &pack.slug;
    let mut decks = BTreeMap::new();
    for deck in items(raw, &format!("games/{slug}/decks.json"))? {
        let id = text(deck, "DeckId", &format!("games/{slug}/decks.json"))?;
        let what = format!("games/{slug} {id}");
        let mut entries = Vec::new();
        for entry in items(&deck["Entries"], &what)? {
            let named = |key: &str| entry.get(key).and_then(Value::as_str).map(str::to_string);
            let (sub, leaf) = (named("SubDeckId"), named("LeafActionId"));
            if sub.is_some() == leaf.is_some() {
                errors.push(format!(
                    "{what}: an entry needs exactly one of SubDeckId and LeafActionId"
                ));
            }
            if let Some(leaf) = &leaf {
                pack.resolve(leaf, false, id, report, errors);
            }
            report.references += usize::from(sub.is_some());
            entries.push((sub, leaf));
        }
        if decks.insert(id.to_string(), entries).is_some() {
            errors.push(format!("games/{slug}: deck '{id}' is defined twice"));
        }
    }
    for id in decks.keys() {
        let mut called = BTreeSet::new();
        if let Err(why) = reachable(&decks, id, &mut Vec::new(), &mut called) {
            errors.push(format!("games/{slug} {id}: {why}"));
            continue;
        }
        for name in called {
            if let Some(function) = pack.functions.get(&name) {
                if !function.dependents.contains(id) {
                    errors.push(format!(
                        "games/{slug}: {id} reaches '{name}', which does not list it in dependent_cards"
                    ));
                }
            }
        }
    }
    Ok(decks.into_keys().collect())
}

/// `(slug, card) -> defining source`, `None` where the register says nothing defines it.
type Register = BTreeMap<(String, String), Option<String>>;

fn load_register(root: &Path) -> Result<Register, String> {
    let raw =
        fs::read_to_string(root.join(REGISTER)).map_err(|e| format!("read {REGISTER}: {e}"))?;
    let mut register = Register::new();
    for line in raw.lines().map(str::trim) {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let [slug, card, source] = line.split_whitespace().collect::<Vec<_>>()[..] else {
            return Err(format!(
                "{REGISTER}: expected '<slug> <card> <source|->': {line}"
            ));
        };
        let source = (source != "-").then(|| source.to_string());
        if register
            .insert((slug.to_string(), card.to_string()), source)
            .is_some()
        {
            return Err(format!("{REGISTER}: {slug} {card} is listed twice"));
        }
    }
    Ok(register)
}

/// Checks every pack under `games/`; all broken references are reported together.
pub fn verify(root: &Path) -> Result<Report, String> {
    let mut register = load_register(root)?;
    let games = root.join("games");
    let mut folders = Vec::new();
    for entry in fs::read_dir(&games).map_err(|e| format!("read {}: {e}", games.display()))? {
        let folder = entry.map_err(|e| format!("dir entry: {e}"))?.path();
        if folder.join("manifest.json").exists() {
            folders.push(folder);
        }
    }
    folders.sort();

    let mut report = Report::default();
    let mut errors = Vec::new();
    for folder in folders {
        let slug = folder
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or("non-utf8 pack folder")?;
        let manifest =
            load_bounded_json(&folder.join("manifest.json"), MAX_PACK_BYTES, "Manifest")?;
        let pack = load_pack(slug, &manifest)?;
        report.packs += 1;

        if let Some(raw) = optional(&folder.join("intents.json"), "Intents")? {
            if let Some(intents) = raw.get("intents") {
                for intent in items(intents, &format!("games/{slug}/intents.json"))? {
                    let what = format!("games/{slug}/intents.json");
                    let caller = text(intent, "intent_id", &what)?;
                    let name = text(intent, "capability", &what)?;
                    pack.resolve(name, true, caller, &mut report, &mut errors);
                }
            }
        }

        let decks = match optional(&folder.join("decks.json"), "Decks")? {
            Some(raw) => check_decks(&pack, &raw, &mut report, &mut errors)?,
            None => BTreeSet::new(),
        };

        if let Some(raw) = optional(&folder.join("build-specs.json"), "Build specs")? {
            let what = format!("games/{slug}/build-specs.json");
            for spec in items(&raw, &what)? {
                let id = text(spec, "spec_id", &what)?;
                for phase in items(&spec["phases"], &what)? {
                    for step in items(&phase["steps"], &what)? {
                        let name = text(step, "adapter_capability_id", &what)?;
                        pack.resolve(name, true, id, &mut report, &mut errors);
                    }
                }
            }
        }

        let dependents: BTreeSet<&String> = pack
            .functions
            .values()
            .flat_map(|function| &function.dependents)
            .collect();
        for card in dependents {
            report.references += 1;
            let key = (slug.to_string(), card.clone());
            match (decks.contains(card), register.remove(&key)) {
                (true, None) => {}
                (true, Some(_)) => errors.push(format!(
                    "{REGISTER}: {slug} {card} is a local deck; remove the entry"
                )),
                (false, None) => errors.push(format!(
                    "games/{slug}: dependent card '{card}' is neither a local deck nor in {REGISTER}"
                )),
                (false, Some(None)) => report.undefined.push(format!("{slug}: {card}")),
                (false, Some(Some(source))) => {
                    let quoted = format!("\"{card}\"");
                    if !fs::read_to_string(root.join(&source)).is_ok_and(|s| s.contains(&quoted)) {
                        errors.push(format!(
                            "{REGISTER}: {source} does not name {quoted} for pack {slug}"
                        ));
                    }
                }
            }
        }
    }

    errors.extend(
        register
            .keys()
            .map(|(slug, card)| format!("{REGISTER}: nothing depends on {slug} {card}")),
    );
    if report.packs == 0 || report.references == 0 {
        errors.push(String::from("no pack references found under games/"));
    }
    if errors.is_empty() {
        Ok(report)
    } else {
        Err(errors.join("\n"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    struct Fixture(PathBuf);

    impl Fixture {
        fn new(name: &str) -> Self {
            // ALLOWED_AMBIENT: tests write under the system temporary folder.
            let root =
                std::env::temp_dir().join(format!("xtask-pack-refs-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&root);
            let fixture = Self(root);
            fixture.write(
                "games/g/manifest.json",
                r#"{"provides_data":{"seen":{}},
                    "requires_functions":{"Go":{"status":"Verified","dependent_cards":["deck.a","deck.b","ext.card"]}},
                    "skeleton_slots":{"Open":{"status":"Candidate","dependent_cards":["ghost"]}}}"#,
            );
            fixture.write(
                "games/g/intents.json",
                r#"{"intents":[{"intent_id":"i.open","capability":"Open"},{"intent_id":"i.see","capability":"seen"}]}"#,
            );
            fixture.write(
                "games/g/decks.json",
                r#"[{"DeckId":"deck.a","Entries":[{"LeafActionId":"Go"}]},
                    {"DeckId":"deck.b","Entries":[{"SubDeckId":"deck.a"}]}]"#,
            );
            fixture.write("src/cards.cs", r#"const string Id = "ext.card";"#);
            fixture.write(REGISTER, "# note\ng ext.card src/cards.cs\ng ghost -\n");
            fixture
        }

        fn write(&self, name: &str, body: &str) {
            let path = self.0.join(name);
            fs::create_dir_all(path.parent().expect("parent")).expect("folder");
            fs::write(path, body).expect("write");
        }

        fn fails(&self, name: &str, body: &str, expected: &str) {
            let before = fs::read_to_string(self.0.join(name)).ok();
            self.write(name, body);
            let why = verify(&self.0).expect_err(expected);
            assert!(why.contains(expected), "{expected}: {why}");
            match before {
                Some(before) => self.write(name, &before),
                None => fs::remove_file(self.0.join(name)).expect("remove"),
            }
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn aligned_pack_passes_and_reports_what_is_unverified() {
        let fixture = Fixture::new("pass");
        let report = verify(&fixture.0).expect("aligned");
        assert_eq!(report.packs, 1);
        assert_eq!(report.unverified, ["g: i.open -> Open"]);
        assert_eq!(report.undefined, ["g: ghost"]);
    }

    #[test]
    fn broken_callers_and_providers_fail() {
        let f = Fixture::new("fail");
        f.fails(
            "games/g/intents.json",
            r#"{"intents":[{"intent_id":"i","capability":"Fly"}]}"#,
            "calls 'Fly'",
        );
        f.fails(
            "games/g/decks.json",
            r#"[{"DeckId":"deck.a","Entries":[{"LeafActionId":"seen"}]},{"DeckId":"deck.b","Entries":[]}]"#,
            "calls 'seen'",
        );
        f.fails(
            "games/g/decks.json",
            r#"[{"DeckId":"deck.a","Entries":[{"SubDeckId":"deck.b"}]},{"DeckId":"deck.b","Entries":[{"SubDeckId":"deck.a"}]}]"#,
            "deck cycle",
        );
        f.fails(
            "games/g/decks.json",
            r#"[{"DeckId":"deck.a","Entries":[{"LeafActionId":"Go"}]},{"DeckId":"deck.b","Entries":[{"SubDeckId":"deck.c"}]}]"#,
            "'deck.c' is not defined",
        );
        f.fails(
            "games/g/decks.json",
            r#"[{"DeckId":"deck.a","Entries":[]},{"DeckId":"deck.b","Entries":[]},{"DeckId":"deck.z","Entries":[{"LeafActionId":"Go"}]}]"#,
            "does not list it",
        );
        f.fails(
            "games/g/build-specs.json",
            r#"[{"spec_id":"s","phases":[{"steps":[{"adapter_capability_id":"Dig"}]}]}]"#,
            "calls 'Dig'",
        );
        f.fails(REGISTER, "g ghost -\n", "'ext.card' is neither");
        f.fails("src/cards.cs", "renamed", "does not name");
        f.fails(
            REGISTER,
            "g ext.card src/cards.cs\ng ghost -\ng gone -\n",
            "nothing depends on g gone",
        );
    }
}
