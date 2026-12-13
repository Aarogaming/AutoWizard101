//! `bedrock_codex`: compiles Minecraft Bedrock's own mob definitions, read from the installed
//! game's vanilla behaviour packs, into the pack's entity codex (`games/minecraft/entities.json`),
//! and the game's soft map (dimensions, structures, biomes) into `games/minecraft/places.json`.
//!
//! Why: the codex is how Maelstrom knows, before meeting a mob, whether it attacks on sight,
//! only when hit, or never; what it targets, how hard it hits and how; what it flees from; what
//! tempts it; and how much health it has. The installed game is the best source there is (the
//! ground-truth tier of `PROP-EXTERNAL-PRIOR-TRUST-01`): these files *are* the rules the client
//! runs for the current version, so no wiki or model guess is needed for anything they state.
//! What they do not state (block hardness, which Bedrock compiles into the executable) stays
//! unknown rather than filled in from memory.
//!
//! Source format (reverse-read 2026-12-09 from `data/behavior_packs/vanilla/__brarchive/
//! entities.brarchive`, installed build): a 16-byte header (8-byte magic, `u32` entry count,
//! `u32` version 1), then one 256-byte index record per entry (`u8` name length, 247-byte name,
//! `u32` offset, `u32` length, little-endian; offsets count from the end of the index), then
//! the entries: plain UTF-8 JSON files. Packs stack the way Bedrock stacks them for the newest
//! world version: `vanilla` first, then each `vanilla_<version>` in ascending version order, a
//! later file replacing an earlier one with the same name. Experimental packs are skipped.
//!
//! Read-only: nothing here writes to the game folder. Fails closed: a malformed archive is an
//! error, not a partial codex, and a mob whose behaviours are not recognised gets the
//! `Unclassified` disposition rather than a guess.

use maelstrom_core::data_service::{CallSpec, ModuleRegistry};
use serde::Serialize;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

/// Registered so the codex compiler is an accountable capability.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[CallSpec {
        capability: "platform.knowledge.bedrock-codex",
        inputs: &["bedrock-behavior-packs", "bedrock-lang"],
        outputs: &["entity-codex"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

/// Bytes of the archive header: magic (8), entry count (4), version (4).
const HEADER_LEN: usize = 16;
/// Bytes of one index record: name length (1), name (247), offset (4), length (4).
const RECORD_LEN: usize = 256;
/// Longest name an index record holds.
const NAME_MAX: usize = 247;

/// The `(file name, file bytes)` entries of one `.brarchive`.
pub fn parse_brarchive(bytes: &[u8]) -> Result<Vec<(String, &[u8])>, String> {
    let u32_at = |at: usize| -> Option<usize> {
        let b = bytes.get(at..at + 4)?;
        Some(u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize)
    };
    let count = u32_at(8).ok_or("brarchive: shorter than its header")?;
    let version = u32_at(12).ok_or("brarchive: shorter than its header")?;
    if version != 1 {
        return Err(format!("brarchive: unknown version {version}"));
    }
    let data_start = HEADER_LEN + count * RECORD_LEN;
    if bytes.len() < data_start {
        return Err(format!(
            "brarchive: index of {count} entries runs past the file"
        ));
    }
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let rec = HEADER_LEN + i * RECORD_LEN;
        let name_len = usize::from(bytes[rec]);
        if name_len > NAME_MAX {
            return Err(format!("brarchive: entry {i} name length {name_len}"));
        }
        let name = std::str::from_utf8(&bytes[rec + 1..rec + 1 + name_len])
            .map_err(|_| format!("brarchive: entry {i} name is not UTF-8"))?;
        let off = u32_at(rec + 1 + NAME_MAX).ok_or("brarchive: truncated record")?;
        let len = u32_at(rec + 1 + NAME_MAX + 4).ok_or("brarchive: truncated record")?;
        let body = bytes
            .get(data_start + off..data_start + off + len)
            .ok_or_else(|| format!("brarchive: entry {name} runs past the file"))?;
        out.push((name.to_string(), body));
    }
    Ok(out)
}

/// Stacking order of a behaviour-pack folder name: `vanilla` is `[]`, `vanilla_1.21.10` is
/// `[1, 21, 10]`; anything else (experimental, chemistry, editor) is `None` and not stacked.
pub fn vanilla_pack_version(dir_name: &str) -> Option<Vec<u32>> {
    if dir_name == "vanilla" {
        return Some(Vec::new());
    }
    let v = dir_name.strip_prefix("vanilla_")?;
    v.split('.').map(|p| p.parse().ok()).collect()
}

/// How a mob treats the player when nothing has happened yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Disposition {
    /// Targets players on its own (zombie, skeleton, creeper).
    Hostile,
    /// Attacks only once hurt or provoked (wolf, iron golem toward players, bee, llama).
    Neutral,
    /// Never attacks; panics when hurt (cow, sheep, chicken).
    Passive,
    /// No attack and no panic: ambient or utility (bat, armour stand, items).
    Inert,
    /// Behaviours this compiler does not recognise; treat with caution.
    Unclassified,
}

/// One way a mob can hurt the player.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct HarmMode {
    /// `melee`, `ranged`, `explosion`, `effect:<name>`, `area_effect`, `knockback_roar`.
    pub kind: String,
    /// Damage per hit as the file states it (a number or a `[min, max]` range), if stated.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub damage: Option<Value>,
    /// Extra detail (explosion power, effect duration, projectile name).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

/// One mob's codex entry.
#[derive(Debug, Clone, Serialize)]
pub struct EntityCodexEntry {
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub disposition: Disposition,
    /// Why the disposition was chosen, naming the behaviours read.
    pub disposition_basis: String,
    pub families: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub spawn_category: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub health: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub movement_speed: Option<Value>,
    /// `[width, height]` in blocks.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub collision_box: Option<[f64; 2]>,
    /// Families or ids it targets unprovoked, with the furthest search distance stated.
    pub targets: Vec<String>,
    /// Families or ids it targets only once angered (an anger component group).
    pub targets_when_provoked: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target_radius: Option<f64>,
    /// Fights back when hurt.
    pub retaliates: bool,
    /// Runs when hurt.
    pub panics_when_hurt: bool,
    pub harms: Vec<HarmMode>,
    /// Families or ids it runs from.
    pub avoids: Vec<String>,
    /// Items that tempt it to follow.
    pub tempted_by: Vec<String>,
    /// Items that breed it.
    pub breed_items: Vec<String>,
    pub burns_in_daylight: bool,
    pub tameable: bool,
    pub rideable: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub loot_table: Option<String>,
    /// Pack the definition came from (`vanilla`, `vanilla_1.21.10`, ...).
    pub source_pack: String,
}

/// Every object anywhere under `v`, depth first, with its key.
fn walk<'a>(v: &'a Value, f: &mut dyn FnMut(&'a str, &'a Value)) {
    match v {
        Value::Object(m) => {
            for (k, child) in m {
                f(k, child);
                walk(child, f);
            }
        }
        Value::Array(a) => a.iter().for_each(|c| walk(c, f)),
        _ => {}
    }
}

/// The first value of `key` anywhere under `v`.
fn find<'a>(v: &'a Value, key: &str) -> Option<&'a Value> {
    let mut hit = None;
    walk(v, &mut |k, c| {
        if hit.is_none() && k == key {
            hit = Some(c);
        }
    });
    hit
}

/// Strings of an item list (`"items": ["wheat", ...]` or `[{"item": ...}]`).
fn item_names(v: &Value, out: &mut BTreeSet<String>) {
    walk(v, &mut |k, c| {
        if k == "items" || k == "breed_items" || k == "item" {
            match c {
                Value::String(s) => {
                    out.insert(s.clone());
                }
                Value::Array(a) => a.iter().filter_map(Value::as_str).for_each(|s| {
                    out.insert(s.to_string());
                }),
                _ => {}
            }
        }
    });
}

/// Family or id filter values inside a behaviour (`{"test": "is_family", "value": "player"}`),
/// skipping ones under `none_of` (exclusions).
fn filter_targets(v: &Value, out: &mut BTreeSet<String>) {
    match v {
        Value::Object(m) => {
            if let (Some(t), Some(Value::String(val))) =
                (m.get("test").and_then(Value::as_str), m.get("value"))
            {
                let negated = m.get("operator").and_then(Value::as_str) == Some("!=");
                if !negated && matches!(t, "is_family" | "is_type") {
                    out.insert(val.clone());
                }
            }
            for (k, c) in m {
                if k != "none_of" {
                    filter_targets(c, out);
                }
            }
        }
        Value::Array(a) => a.iter().for_each(|c| filter_targets(c, out)),
        _ => {}
    }
}

/// Compiles one entity file. `None` when it is not an entity definition.
pub fn compile_entity(file: &Value, source_pack: &str) -> Option<EntityCodexEntry> {
    let ent = file.get("minecraft:entity")?;
    let desc = ent.get("description")?;
    let id = desc.get("identifier")?.as_str()?.to_string();
    let mut families = BTreeSet::new();
    walk(ent, &mut |k, c| {
        if k == "minecraft:type_family" {
            if let Some(a) = c.get("family").and_then(Value::as_array) {
                a.iter().filter_map(Value::as_str).for_each(|s| {
                    families.insert(s.to_string());
                });
            }
        }
    });
    let mut targets = BTreeSet::new();
    let mut target_radius: Option<f64> = None;
    let mut avoids = BTreeSet::new();
    let mut tempted = BTreeSet::new();
    let mut breed = BTreeSet::new();
    let mut harms: Vec<HarmMode> = Vec::new();
    let (mut retaliates, mut panics, mut melee, mut ranged) = (false, false, false, false);
    let add_harm = |harms: &mut Vec<HarmMode>, h: HarmMode| {
        if !harms.iter().any(|x| x.kind == h.kind) {
            harms.push(h);
        }
    };
    walk(ent, &mut |k, c| match k {
        "minecraft:behavior.nearest_attackable_target"
        | "minecraft:behavior.nearest_prioritized_attackable_target" => {
            filter_targets(c, &mut targets);
            walk(c, &mut |kk, vv| {
                if matches!(kk, "max_dist" | "within_radius") {
                    if let Some(d) = vv.as_f64() {
                        target_radius = Some(target_radius.map_or(d, |r: f64| r.max(d)));
                    }
                }
            });
        }
        "minecraft:behavior.hurt_by_target" => retaliates = true,
        "minecraft:behavior.panic" => panics = true,
        "minecraft:behavior.avoid_mob_type" => filter_targets(c, &mut avoids),
        "minecraft:behavior.tempt" => item_names(c, &mut tempted),
        "minecraft:breedable" => item_names(c, &mut breed),
        "minecraft:behavior.melee_attack"
        | "minecraft:behavior.melee_box_attack"
        | "minecraft:behavior.delayed_attack"
        | "minecraft:behavior.leap_at_target"
        | "minecraft:behavior.slime_attack" => melee = true,
        "minecraft:behavior.ranged_attack" | "minecraft:behavior.guardian_attack" => ranged = true,
        "minecraft:behavior.summon_entity" => add_harm(
            &mut harms,
            HarmMode {
                kind: "summon".into(),
                damage: None,
                detail: None,
            },
        ),
        // Any other attack-shaped goal (charge, stomp, swoop, ocelot, dragon charge, sonic
        // boom): it can hurt, even if this compiler has no special case for how.
        other
            if other.starts_with("minecraft:behavior.")
                && (other.contains("attack")
                    || other.contains("charge")
                    || other.contains("sonic"))
                && !other.contains("attackable_target")
                && !other.contains("random_attack_pos")
                && !other.contains("charge_held_item") =>
        {
            melee = true
        }
        "minecraft:shooter" => {
            ranged = true;
            let proj = c.get("def").and_then(Value::as_str).map(str::to_string);
            add_harm(
                &mut harms,
                HarmMode {
                    kind: "ranged".into(),
                    damage: None,
                    detail: proj,
                },
            );
        }
        "minecraft:explode" => add_harm(
            &mut harms,
            HarmMode {
                kind: "explosion".into(),
                damage: None,
                detail: Some(format!(
                    "power {}, fuse {}",
                    c.get("power").map_or("?".into(), |p| p.to_string()),
                    c.get("fuse_length").map_or("?".into(), |p| p.to_string())
                )),
            },
        ),
        "minecraft:attack" => {
            if let Some(eff) = c.get("effect_name").and_then(Value::as_str) {
                add_harm(
                    &mut harms,
                    HarmMode {
                        kind: format!("effect:{eff}"),
                        damage: None,
                        detail: c.get("effect_duration").map(|d| format!("{d} s")),
                    },
                );
            }
        }
        "minecraft:area_attack" => add_harm(
            &mut harms,
            HarmMode {
                kind: "area_effect".into(),
                damage: c.get("damage_per_tick").cloned(),
                detail: c.get("cause").and_then(Value::as_str).map(str::to_string),
            },
        ),
        "minecraft:behavior.knockback_roar" => add_harm(
            &mut harms,
            HarmMode {
                kind: "knockback_roar".into(),
                damage: c.get("damage").cloned(),
                detail: None,
            },
        ),
        _ => {}
    });
    let attack_damage = find(ent, "minecraft:attack")
        .and_then(|a| a.get("damage"))
        .cloned();
    if melee || (attack_damage.is_some() && !ranged) {
        harms.insert(
            0,
            HarmMode {
                kind: "melee".into(),
                damage: attack_damage.clone(),
                detail: None,
            },
        );
    }
    if ranged && !harms.iter().any(|h| h.kind == "ranged") {
        harms.push(HarmMode {
            kind: "ranged".into(),
            damage: attack_damage,
            detail: None,
        });
    }
    // Targets split by when they apply. Bedrock switches behaviour sets with component
    // groups; a group named for anger (`minecraft:angry`, `hostile`, `aggressive`, ...) is only
    // added after a provocation event, so its targets are provoked ones (a bee or wolf hunts
    // the player only once angered). Base components and other groups are unprovoked.
    let mut unprovoked = BTreeSet::new();
    let mut provoked = BTreeSet::new();
    let collect = |scope: &Value, out: &mut BTreeSet<String>| {
        walk(scope, &mut |k, c| {
            if k.contains("attackable_target") {
                filter_targets(c, out);
            }
        })
    };
    if let Some(c) = ent.get("components") {
        collect(c, &mut unprovoked);
    }
    if let Some(Value::Object(groups)) = ent.get("component_groups") {
        for (name, g) in groups {
            let anger = ["angry", "anger", "hostile", "aggressive", "provoked"]
                .iter()
                .any(|w| name.contains(w));
            collect(
                g,
                if anger {
                    &mut provoked
                } else {
                    &mut unprovoked
                },
            );
        }
    }
    let targets_when_provoked: Vec<String> = provoked.difference(&unprovoked).cloned().collect();
    let targets = unprovoked;
    let hunts_player = targets.contains("player");
    if hunts_player && harms.is_empty() {
        harms.push(HarmMode {
            kind: "unknown".into(),
            damage: None,
            detail: Some("hunts the player by a means this compiler does not name".into()),
        });
    }
    let can_hurt = !harms.is_empty();
    let (disposition, basis) = if hunts_player {
        (
            Disposition::Hostile,
            "targets the player unprovoked (nearest_attackable_target)".to_string(),
        )
    } else if can_hurt && (retaliates || !targets.is_empty() || !targets_when_provoked.is_empty()) {
        (
            Disposition::Neutral,
            format!(
                "can attack; {}",
                if targets_when_provoked.iter().any(|t| t == "player") {
                    "targets the player only once angered"
                } else if retaliates {
                    "hurt_by_target (fights back when hit)"
                } else {
                    "targets other mobs, not the player"
                }
            ),
        )
    } else if panics {
        (Disposition::Passive, "panic, no attack".to_string())
    } else if !can_hurt {
        (Disposition::Inert, "no attack, no panic".to_string())
    } else {
        (
            Disposition::Unclassified,
            "attack behaviours without a recognised trigger".to_string(),
        )
    };
    let collision_box = find(ent, "minecraft:collision_box")
        .and_then(|b| Some([b.get("width")?.as_f64()?, b.get("height")?.as_f64()?]));
    let health = find(ent, "minecraft:health").map(|h| {
        h.get("max")
            .or(h.get("value"))
            .cloned()
            .unwrap_or(Value::Null)
    });
    Some(EntityCodexEntry {
        id,
        name: None,
        disposition,
        disposition_basis: basis,
        families: families.into_iter().collect(),
        spawn_category: desc
            .get("spawn_category")
            .and_then(Value::as_str)
            .map(str::to_string),
        health,
        movement_speed: find(ent, "minecraft:movement")
            .and_then(|m| m.get("value"))
            .cloned(),
        collision_box,
        targets: targets.into_iter().collect(),
        targets_when_provoked,
        target_radius,
        retaliates,
        panics_when_hurt: panics,
        harms,
        avoids: avoids.into_iter().collect(),
        tempted_by: tempted.into_iter().collect(),
        breed_items: breed.into_iter().collect(),
        burns_in_daylight: find(ent, "minecraft:burns_in_daylight").is_some(),
        tameable: find(ent, "minecraft:tameable").is_some(),
        rideable: find(ent, "minecraft:rideable").is_some(),
        loot_table: find(ent, "minecraft:loot")
            .and_then(|l| l.get("table"))
            .and_then(Value::as_str)
            .map(str::to_string),
        source_pack: source_pack.to_string(),
    })
}

/// Display names from a `.lang` file: `entity.<short id>.name=<Name>`.
pub fn entity_names(lang: &str) -> BTreeMap<String, String> {
    lang.lines()
        .filter_map(|l| {
            let (k, v) = l.split_once('=')?;
            let short = k.strip_prefix("entity.")?.strip_suffix(".name")?;
            Some((
                format!("minecraft:{short}"),
                v.split('\t').next()?.trim().to_string(),
            ))
        })
        .collect()
}

/// Stacks `(pack name, entities.brarchive bytes)` in Bedrock order and compiles the codex.
/// Packs that are not vanilla are ignored; the result is sorted by id.
pub fn compile_codex(
    packs: &[(String, Vec<u8>)],
    lang: Option<&str>,
) -> Result<Vec<EntityCodexEntry>, String> {
    let mut ordered: Vec<(Vec<u32>, &str, &[u8])> = packs
        .iter()
        .filter_map(|(n, b)| Some((vanilla_pack_version(n)?, n.as_str(), b.as_slice())))
        .collect();
    ordered.sort_by(|a, b| a.0.cmp(&b.0));
    let mut by_file: BTreeMap<String, (&str, &[u8])> = BTreeMap::new();
    for (_, pack, bytes) in ordered {
        for (name, body) in parse_brarchive(bytes).map_err(|e| format!("{pack}: {e}"))? {
            by_file.insert(name, (pack, body));
        }
    }
    let names = lang.map(entity_names).unwrap_or_default();
    let mut out: BTreeMap<String, EntityCodexEntry> = BTreeMap::new();
    for (file, (pack, body)) in by_file {
        let json: Value =
            serde_json::from_slice(body).map_err(|e| format!("{pack}/{file}: not JSON: {e}"))?;
        if let Some(mut e) = compile_entity(&json, pack) {
            e.name = names.get(&e.id).cloned();
            out.insert(e.id.clone(), e);
        }
    }
    Ok(out.into_values().collect())
}

/// The executable of the process that owns `hwnd`, by `QueryFullProcessImageNameW` with only
/// `PROCESS_QUERY_LIMITED_INFORMATION` (no memory read, no write). This is how the codex finds
/// the install without being told where it is: the attached game window names its own folder.
#[cfg(windows)]
pub fn process_image_for_hwnd(hwnd: u64) -> Option<std::path::PathBuf> {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use windows::core::PWSTR;
    use windows::Win32::Foundation::{CloseHandle, HWND};
    use windows::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_FORMAT,
        PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId;
    if hwnd == 0 {
        return None;
    }
    let mut pid = 0u32;
    // SAFETY: `pid` is a stack out-pointer; a stale handle value only yields pid 0.
    unsafe {
        let _ =
            GetWindowThreadProcessId(HWND(hwnd as isize as *mut std::ffi::c_void), Some(&mut pid));
    }
    if pid == 0 {
        return None;
    }
    // SAFETY: query-only handle, closed before returning on every path below.
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()? };
    let mut buf = vec![0u16; 1024];
    let mut size = buf.len() as u32;
    // SAFETY: `buf` holds `size` u16s; the call writes at most that many and updates `size`.
    let ok = unsafe {
        QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_FORMAT(0),
            PWSTR(buf.as_mut_ptr()),
            &mut size,
        )
        .is_ok()
    };
    // SAFETY: `handle` came from OpenProcess above and is closed exactly once.
    unsafe {
        let _ = CloseHandle(handle);
    }
    ok.then(|| OsString::from_wide(&buf[..size as usize]).into())
}

/// Not available off Windows.
#[cfg(not(windows))]
pub fn process_image_for_hwnd(_hwnd: u64) -> Option<std::path::PathBuf> {
    None
}

/// The game's `data` folder: the nearest ancestor of `exe` holding
/// `data/behavior_packs/vanilla` (the installed client sits at `Content/Minecraft.Windows.exe`
/// beside `Content/data`). `None` when the executable is not a Bedrock install.
pub fn bedrock_data_root(exe: &std::path::Path) -> Option<std::path::PathBuf> {
    exe.ancestors()
        .map(|a| a.join("data"))
        .find(|d| d.join("behavior_packs").join("vanilla").is_dir())
}

/// What a codex was compiled from, for the file's provenance block.
#[derive(Debug, Clone, Serialize)]
pub struct CodexSource {
    pub data_root: String,
    /// `(pack, sha256 of its entities.brarchive)`, in stacking order.
    pub packs: Vec<(String, String)>,
    pub lang: Option<String>,
}

/// Reads every vanilla pack's `entities.brarchive` and the English names under `data_root`
/// (read-only) and compiles the codex.
pub fn compile_codex_from_install(
    data_root: &std::path::Path,
) -> Result<(Vec<EntityCodexEntry>, CodexSource), String> {
    let bp = data_root.join("behavior_packs");
    let mut packs = Vec::new();
    for dir in std::fs::read_dir(&bp).map_err(|e| format!("{}: {e}", bp.display()))? {
        let dir = dir.map_err(|e| e.to_string())?;
        let name = dir.file_name().to_string_lossy().to_string();
        if vanilla_pack_version(&name).is_none() {
            continue;
        }
        let f = dir.path().join("__brarchive").join("entities.brarchive");
        if let Ok(bytes) = std::fs::read(&f) {
            packs.push((name, bytes));
        }
    }
    if packs.is_empty() {
        return Err(format!(
            "no vanilla entities.brarchive under {}",
            bp.display()
        ));
    }
    packs.sort_by_key(|(n, _)| vanilla_pack_version(n));
    let lang_path = data_root
        .join("resource_packs")
        .join("vanilla")
        .join("texts")
        .join("en_US.lang");
    let lang = std::fs::read_to_string(&lang_path).ok();
    let codex = compile_codex(&packs, lang.as_deref())?;
    let source = CodexSource {
        data_root: data_root.display().to_string(),
        packs: packs
            .iter()
            .map(|(n, b)| (n.clone(), crate::client_preflight::sha256_hex(b)))
            .collect(),
        lang: lang.is_some().then(|| lang_path.display().to_string()),
    };
    Ok((codex, source))
}

/// Dimension tags Bedrock's own biome definitions carry, matched to the dimension names in
/// `en_US.lang` (`dimension.dimensionName0..2`) by snake-casing the name.
const DIMENSION_TAGS: &[&str] = &["overworld", "nether", "the_end"];

/// `"The End"` -> `"the_end"`.
fn snake(name: &str) -> String {
    name.split_whitespace()
        .map(str::to_lowercase)
        .collect::<Vec<_>>()
        .join("_")
}

/// Compiles the game's soft map from its own files: dimensions and locatable structures from
/// `en_US.lang`, and each biome's dimension from its tags in the stacked `biomes.brarchive`
/// packs. Minecraft has no fixed places, so these are kinds (any village, the Nether), not
/// instances; a found village is an observation of the kind. A biome without exactly one
/// dimension tag keeps no dimension rather than a guessed one. `feature.missingno` is the
/// game's own "Unknown Feature" and is left out.
pub fn compile_places(biome_packs: &[(String, Vec<u8>)], lang: &str) -> Result<Value, String> {
    let mut dimensions = Vec::new();
    let mut structures = Vec::new();
    for line in lang.lines() {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let name = value.split('\t').next().unwrap_or("").trim();
        if key.starts_with("dimension.dimensionName") {
            dimensions.push(serde_json::json!({
                "id": snake(name), "display_name": name, "category": "dimension" }));
        } else if let Some(id) = key.strip_prefix("feature.") {
            if id != "missingno" {
                structures.push(serde_json::json!({
                    "id": id, "display_name": name, "category": "structure" }));
            }
        }
    }
    if dimensions.is_empty() || structures.is_empty() {
        return Err("en_US.lang names no dimensions or no features".into());
    }
    let mut ordered: Vec<(Vec<u32>, &str, &[u8])> = biome_packs
        .iter()
        .filter_map(|(n, b)| Some((vanilla_pack_version(n)?, n.as_str(), b.as_slice())))
        .collect();
    ordered.sort_by(|a, b| a.0.cmp(&b.0));
    let mut by_file: BTreeMap<String, (&str, &[u8])> = BTreeMap::new();
    for (_, pack, bytes) in ordered {
        for (name, body) in parse_brarchive(bytes).map_err(|e| format!("{pack}: {e}"))? {
            by_file.insert(name, (pack, body));
        }
    }
    let known: BTreeSet<String> = dimensions
        .iter()
        .filter_map(|d| d["id"].as_str().map(str::to_string))
        .collect();
    let mut biomes = BTreeMap::new();
    for (file, (pack, body)) in by_file {
        let json: Value =
            serde_json::from_slice(body).map_err(|e| format!("{pack}/{file}: not JSON: {e}"))?;
        let biome = &json["minecraft:biome"];
        let Some(id) = biome["description"]["identifier"].as_str() else {
            continue;
        };
        let components = biome["components"].as_object();
        let mut tags: BTreeSet<&str> = components
            .map(|c| {
                c.keys()
                    .filter(|k| !k.starts_with("minecraft:"))
                    .map(String::as_str)
                    .collect()
            })
            .unwrap_or_default();
        if let Some(t) = biome["components"]["minecraft:tags"]["tags"].as_array() {
            tags.extend(t.iter().filter_map(Value::as_str));
        }
        let dims: Vec<&str> = DIMENSION_TAGS
            .iter()
            .copied()
            .filter(|d| tags.contains(d) && known.contains(*d))
            .collect();
        let mut entry = serde_json::json!({ "id": id, "category": "biome" });
        if let [one] = dims.as_slice() {
            entry["dimension"] = Value::from(*one);
        }
        biomes.insert(id.to_string(), entry);
    }
    Ok(serde_json::json!({
        "dimensions": dimensions,
        "structures": structures,
        "biomes": biomes.into_values().collect::<Vec<_>>(),
    }))
}

/// Reads every vanilla pack's `biomes.brarchive` and `en_US.lang` under `data_root`
/// (read-only) and compiles [`compile_places`], with the source hashes.
pub fn compile_places_from_install(data_root: &std::path::Path) -> Result<Value, String> {
    let bp = data_root.join("behavior_packs");
    let mut packs = Vec::new();
    for dir in std::fs::read_dir(&bp).map_err(|e| format!("{}: {e}", bp.display()))? {
        let dir = dir.map_err(|e| e.to_string())?;
        let name = dir.file_name().to_string_lossy().to_string();
        if vanilla_pack_version(&name).is_none() {
            continue;
        }
        if let Ok(bytes) = std::fs::read(dir.path().join("__brarchive").join("biomes.brarchive")) {
            packs.push((name, bytes));
        }
    }
    let lang_path = data_root.join("resource_packs/vanilla/texts/en_US.lang");
    let lang =
        std::fs::read_to_string(&lang_path).map_err(|e| format!("{}: {e}", lang_path.display()))?;
    let mut places = compile_places(&packs, &lang)?;
    packs.sort_by_key(|(n, _)| vanilla_pack_version(n));
    places["schema_version"] = Value::from(1);
    places["kind"] = Value::from("minecraft.places.v1");
    places["status"] = Value::from("Candidate");
    places["provenance"] = serde_json::json!({
        "via": "bedrock_codex::compile_places_from_install",
        "lang": lang_path.display().to_string(),
        "lang_sha256": crate::client_preflight::sha256_hex(lang.as_bytes()),
        "biome_packs": packs.iter()
            .map(|(n, b)| (n.clone(), crate::client_preflight::sha256_hex(b)))
            .collect::<Vec<_>>(),
    });
    Ok(places)
}

/// A number from a Bedrock value that is a number, a `[min, max]` pair or a
/// `{range_min, range_max}` object: the largest stated (the worst case for damage, the fastest
/// for speed).
fn top_number(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64(),
        Value::Array(a) => a.iter().filter_map(Value::as_f64).reduce(f64::max),
        Value::Object(m) => m.get("range_max").or(m.get("max")).and_then(Value::as_f64),
        _ => None,
    }
}

impl EntityCodexEntry {
    /// The game-neutral entry the lexicon skeleton takes (`maelstrom_core::entity_codex`).
    pub fn to_codex_entry(&self) -> maelstrom_core::entity_codex::CodexEntry {
        use maelstrom_core::entity_codex::{CodexDisposition as D, CodexEntry};
        CodexEntry {
            id: self.id.clone(),
            display_name: self.name.clone(),
            disposition: match self.disposition {
                Disposition::Hostile => D::Hostile,
                Disposition::Neutral => D::Neutral,
                Disposition::Passive => D::Passive,
                Disposition::Inert => D::Inert,
                Disposition::Unclassified => D::Unclassified,
            },
            health_max: self.health.as_ref().and_then(top_number),
            hitbox: self.collision_box,
            move_speed: self.movement_speed.as_ref().and_then(top_number),
            aggro_radius: self.target_radius,
            attack_damage: self
                .harms
                .iter()
                .filter_map(|h| h.damage.as_ref().and_then(top_number))
                .reduce(f64::max),
            harm_modes: self.harms.iter().map(|h| h.kind.clone()).collect(),
            targets: self.targets.clone(),
            targets_when_provoked: self.targets_when_provoked.clone(),
            avoids: self.avoids.clone(),
            tempted_by: self.tempted_by.clone(),
        }
    }
}

/// Finds the install (from `data_root`, else from the window `hwnd`'s own executable),
/// compiles the codex and the soft map, writes `<ws_dir>/entities.json` and `places.json`, and hangs the same facts on
/// `<ws_dir>/lexicon.json` as Candidate archetypes (hand-seeded archetypes kept). Returns a
/// JSON summary. Read-only toward the game; writes only the two workspace files.
pub fn compile_into_workspace(
    hwnd: Option<u64>,
    data_root: Option<&std::path::Path>,
    ws_dir: &std::path::Path,
) -> Result<Value, String> {
    let data_root = match (data_root, hwnd) {
        (Some(d), _) => d.to_path_buf(),
        (None, Some(h)) => {
            let exe = process_image_for_hwnd(h)
                .ok_or_else(|| format!("window {h}: no owning process image"))?;
            bedrock_data_root(&exe)
                .ok_or_else(|| format!("{}: not beside a Bedrock data folder", exe.display()))?
        }
        (None, None) => return Err("compile-codex needs a window or a data root".into()),
    };
    let (codex, source) = compile_codex_from_install(&data_root)?;
    let mut counts = BTreeMap::new();
    for e in &codex {
        *counts.entry(format!("{:?}", e.disposition)).or_insert(0u32) += 1;
    }
    let doc = serde_json::json!({
        "schema_version": 2,
        "kind": "minecraft.entities.v2",
        "status": "Candidate",
        "trust": "ground truth for what the files state (installed game's own definitions); behaviour still verified live before a Verified claim",
        "provenance": {
            "via": "bedrock_codex::compile_into_workspace",
            "source": source,
            "stacking": "vanilla, then vanilla_<version> ascending; later replaces earlier",
        },
        "disposition_counts": counts,
        "entries": codex,
        "unknown": {
            "block_properties": "Bedrock compiles vanilla block hardness and tool rules into the executable; no data file states them.",
        },
    });
    let places = compile_places_from_install(&data_root)?;
    let places_path = ws_dir.join("places.json");
    let text = serde_json::to_string_pretty(&places).map_err(|e| e.to_string())? + "\n";
    std::fs::write(&places_path, text).map_err(|e| format!("{}: {e}", places_path.display()))?;
    let entities_path = ws_dir.join("entities.json");
    let text = serde_json::to_string_pretty(&doc).map_err(|e| e.to_string())? + "\n";
    std::fs::write(&entities_path, text)
        .map_err(|e| format!("{}: {e}", entities_path.display()))?;
    let lexicon_path = ws_dir.join("lexicon.json");
    let raw = std::fs::read_to_string(&lexicon_path)
        .map_err(|e| format!("{}: {e}", lexicon_path.display()))?;
    let mut pack = maelstrom_core::native_lexicon::GameLexiconPack::from_json(&raw)?;
    let neutral: Vec<_> = codex.iter().map(EntityCodexEntry::to_codex_entry).collect();
    let (added, kept) =
        maelstrom_core::entity_codex::merge_archetypes(&mut pack.archetypes, &neutral)?;
    let text = serde_json::to_string_pretty(&pack).map_err(|e| e.to_string())? + "\n";
    std::fs::write(&lexicon_path, text).map_err(|e| format!("{}: {e}", lexicon_path.display()))?;
    Ok(serde_json::json!({
        "ok": true,
        "entities": codex.len(),
        "disposition_counts": counts,
        "data_root": data_root.display().to_string(),
        "archetypes_added": added,
        "archetypes_kept_hand_seeded": kept,
        "entities_path": entities_path.display().to_string(),
        "places_path": places_path.display().to_string(),
        "places": {
            "dimensions": places["dimensions"].as_array().map_or(0, Vec::len),
            "structures": places["structures"].as_array().map_or(0, Vec::len),
            "biomes": places["biomes"].as_array().map_or(0, Vec::len),
        },
        "lexicon_path": lexicon_path.display().to_string(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn archive(files: &[(&str, &str)]) -> Vec<u8> {
        let mut b = vec![0x7d, 0x27, 0x25, 0xb1, 0xa0, 0x52, 0x70, 0x26];
        b.extend((files.len() as u32).to_le_bytes());
        b.extend(1u32.to_le_bytes());
        let mut off = 0u32;
        for (n, body) in files {
            let mut rec = vec![0u8; RECORD_LEN];
            rec[0] = n.len() as u8;
            rec[1..1 + n.len()].copy_from_slice(n.as_bytes());
            rec[248..252].copy_from_slice(&off.to_le_bytes());
            rec[252..256].copy_from_slice(&(body.len() as u32).to_le_bytes());
            off += body.len() as u32;
            b.extend(rec);
        }
        for (_, body) in files {
            b.extend(body.as_bytes());
        }
        b
    }

    const ZOMBIE: &str = r#"{"minecraft:entity":{"description":{"identifier":"minecraft:zombie","spawn_category":"monster"},
      "components":{"minecraft:type_family":{"family":["zombie","undead","monster","mob"]},
        "minecraft:health":{"value":20,"max":20},"minecraft:attack":{"damage":3},
        "minecraft:movement":{"value":0.23},"minecraft:collision_box":{"width":0.6,"height":1.9},
        "minecraft:burns_in_daylight":{},
        "minecraft:behavior.melee_attack":{"priority":3},
        "minecraft:behavior.hurt_by_target":{"priority":1},
        "minecraft:behavior.nearest_attackable_target":{"priority":2,"within_radius":25,
          "entity_types":[{"filters":{"any_of":[{"test":"is_family","subject":"other","value":"player"},
            {"test":"is_family","subject":"other","value":"snowgolem"}]},"max_dist":35}]}}}}"#;
    const COW: &str = r#"{"minecraft:entity":{"description":{"identifier":"minecraft:cow"},
      "components":{"minecraft:type_family":{"family":["cow","mob"]},"minecraft:health":{"value":10},
        "minecraft:behavior.panic":{"speed_multiplier":1.25},
        "minecraft:behavior.tempt":{"items":["wheat"]},
        "minecraft:breedable":{"breed_items":["wheat"]},"minecraft:loot":{"table":"loot_tables/entities/cow.json"}}}}"#;
    const WOLF: &str = r#"{"minecraft:entity":{"description":{"identifier":"minecraft:wolf"},
      "components":{"minecraft:attack":{"damage":4},"minecraft:behavior.hurt_by_target":{},
        "minecraft:behavior.melee_attack":{},
        "minecraft:behavior.avoid_mob_type":{"entity_types":[{"filters":{"test":"is_family","subject":"other","value":"llama"}}]},
        "minecraft:behavior.nearest_attackable_target":{"entity_types":[{"filters":{"all_of":[
          {"test":"is_family","subject":"other","value":"skeleton"}],"none_of":[{"test":"is_family","value":"player"}]}}]}}}}"#;

    /// An archive round-trips; the stack lets a later version replace an earlier file; the
    /// zombie is hostile, the cow passive, the wolf neutral, each for the stated reason.
    #[test]
    fn bedrock_entities_compile_with_dispositions_from_their_behaviours() {
        let old_cow = COW.replace("\"value\":10", "\"value\":8");
        let packs = vec![
            (
                "vanilla_1.21.0".to_string(),
                archive(&[("cow.json", COW), ("wolf.json", WOLF)]),
            ),
            (
                "vanilla".to_string(),
                archive(&[("zombie.json", ZOMBIE), ("cow.json", &old_cow)]),
            ),
            ("experimental_x".to_string(), vec![1, 2, 3]),
        ];
        let lang = "entity.zombie.name=Zombie\nentity.cow.name=Cow\t#\n";
        let codex = compile_codex(&packs, Some(lang)).unwrap();
        let get = |id: &str| codex.iter().find(|e| e.id == id).unwrap();
        let z = get("minecraft:zombie");
        assert_eq!(z.disposition, Disposition::Hostile);
        assert_eq!(z.name.as_deref(), Some("Zombie"));
        assert_eq!(z.targets, vec!["player", "snowgolem"]);
        assert_eq!(z.target_radius, Some(35.0));
        assert!(z.burns_in_daylight && z.retaliates);
        assert_eq!(z.harms[0].kind, "melee");
        assert_eq!(z.harms[0].damage, Some(serde_json::json!(3)));
        assert_eq!(z.collision_box, Some([0.6, 1.9]));
        let c = get("minecraft:cow");
        assert_eq!(c.disposition, Disposition::Passive);
        assert_eq!(c.health, Some(serde_json::json!(10)), "newer pack wins");
        assert_eq!(c.source_pack, "vanilla_1.21.0");
        assert_eq!(c.tempted_by, vec!["wheat"]);
        assert_eq!(c.name.as_deref(), Some("Cow"));
        let w = get("minecraft:wolf");
        assert_eq!(w.disposition, Disposition::Neutral);
        assert_eq!(
            w.targets,
            vec!["skeleton"],
            "none_of exclusions are not targets"
        );
        assert_eq!(w.avoids, vec!["llama"]);
    }

    /// A mob that hunts the player only from an anger group is neutral, with the player as a
    /// provoked target; one that hunts the player by an unnamed attack goal is still hostile.
    #[test]
    fn anger_groups_are_provoked_and_unnamed_attacks_still_count() {
        let bee = serde_json::json!({"minecraft:entity":{"description":{"identifier":"minecraft:bee"},
            "components":{"minecraft:attack":{"damage":2},"minecraft:behavior.panic":{}},
            "component_groups":{"angry_bee":{"minecraft:behavior.melee_attack":{},
              "minecraft:behavior.nearest_attackable_target":{"entity_types":[{"filters":
                {"test":"is_family","subject":"other","value":"player"}}]}}}}});
        let b = compile_entity(&bee, "vanilla").unwrap();
        assert_eq!(
            b.disposition,
            Disposition::Neutral,
            "{}",
            b.disposition_basis
        );
        assert!(b.targets.is_empty());
        assert_eq!(b.targets_when_provoked, vec!["player"]);
        let breeze = serde_json::json!({"minecraft:entity":{"description":{"identifier":"minecraft:breeze"},
            "components":{"minecraft:behavior.nearest_attackable_target":{"entity_types":[{"filters":
                {"test":"is_family","subject":"other","value":"player"}}]}}}});
        let z = compile_entity(&breeze, "vanilla").unwrap();
        assert_eq!(z.disposition, Disposition::Hostile);
        assert_eq!(z.harms[0].kind, "unknown");
    }

    /// A truncated archive is an error, never a partial codex.
    #[test]
    fn a_truncated_archive_fails_closed() {
        let mut a = archive(&[("cow.json", COW)]);
        a.truncate(a.len() - 5);
        assert!(parse_brarchive(&a).is_err());
        assert!(parse_brarchive(&a[..10]).is_err());
        assert_eq!(
            vanilla_pack_version("vanilla_1.21.10"),
            Some(vec![1, 21, 10])
        );
        assert_eq!(vanilla_pack_version("experimental_poi"), None);
    }

    #[test]
    fn places_come_from_the_lang_file_and_biome_tags() {
        let lang = "dimension.dimensionName0=Overworld\ndimension.dimensionName1=Nether\n\
                    dimension.dimensionName2=The End\nfeature.village=Village\n\
                    feature.ancient_city=Ancient City\nfeature.missingno=Unknown Feature\n";
        let hell = r#"{"minecraft:biome":{"description":{"identifier":"minecraft:hell"},
            "components":{"nether":{},"spawn_ghast":{}}}}"#;
        let plains = r#"{"minecraft:biome":{"description":{"identifier":"minecraft:plains"},
            "components":{"minecraft:tags":{"tags":["overworld","animal"]}}}}"#;
        let odd = r#"{"minecraft:biome":{"description":{"identifier":"minecraft:odd"},
            "components":{"overworld":{},"nether":{}}}}"#;
        let packs = vec![(
            "vanilla".to_string(),
            archive(&[
                ("hell.json", hell),
                ("plains.json", plains),
                ("odd.json", odd),
            ]),
        )];
        let places = compile_places(&packs, lang).expect("places");
        let ids = |k: &str| -> Vec<String> {
            places[k]
                .as_array()
                .unwrap()
                .iter()
                .map(|e| e["id"].as_str().unwrap().to_string())
                .collect()
        };
        assert_eq!(ids("dimensions"), ["overworld", "nether", "the_end"]);
        assert_eq!(ids("structures"), ["village", "ancient_city"]);
        let biome = |id: &str| {
            places["biomes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|b| b["id"] == id)
                .cloned()
                .unwrap()
        };
        assert_eq!(biome("minecraft:hell")["dimension"], "nether");
        assert_eq!(biome("minecraft:plains")["dimension"], "overworld");
        assert!(
            biome("minecraft:odd").get("dimension").is_none(),
            "two tags: no guess"
        );
        assert!(compile_places(&packs, "feature.village=Village\n").is_err());
    }
}
