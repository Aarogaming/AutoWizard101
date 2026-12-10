//! Every game pack's `memory-bindings.json` must pass the skeleton's own memory-plane
//! validation (build pin, chain length, RVA, value type, bounds), not just have its keys
//! named by a lexicon mount. Runs over all packs so a binding added for one adapter is held to
//! the same rules as every other.

use maelstrom_core::memory_plane::MemoryPlaneProfile;

#[test]
fn every_pack_memory_binding_profile_validates() {
    let games = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../games");
    let mut checked = 0;
    for entry in std::fs::read_dir(&games).expect("games dir") {
        let path = entry.expect("entry").path().join("memory-bindings.json");
        let Ok(raw) = std::fs::read_to_string(&path) else {
            continue;
        };
        let profile = MemoryPlaneProfile::from_json(&raw)
            .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        profile
            .validate()
            .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        checked += 1;
    }
    // W101 and Minecraft both ship one; a silent zero would make this test vacuous.
    assert!(checked >= 2, "only {checked} memory-bindings.json checked");
}
