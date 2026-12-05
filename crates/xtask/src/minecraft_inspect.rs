//! `minecraft_inspect`: tooling-only, bounded read-only decoding of Minecraft save artifacts.
//!
//! This module belongs to `cargo xtask`, not the runtime: the pure decoders take bytes and
//! the `run` command owns explicit paths. It interprets `options.txt`, `stats`/`advancements`
//! JSON and gzip NBT `level.dat`. It performs no process access, network traffic, game input
//! or save writes, is not a protocol decoder and never attaches to a live client.
//!
//! Fails closed on depth/node/string limits, unknown NBT tag ids, malformed UTF-8 and
//! trailing bytes. Thresholds are chosen to bound a single-player world file parse and are
//! documented at their definitions rather than hidden in the loop.

use std::collections::BTreeMap;
use std::io::Read;

use flate2::read::GzDecoder;
use serde_json::Value;

#[cfg(test)]
use flate2::write::GzEncoder;
#[cfg(test)]
use flate2::Compression;
#[cfg(test)]
use std::io::Write;

/// Maximum decompressed NBT bytes accepted from one gzip stream (8 MiB).
pub const MAX_NBT_BYTES: u64 = 8 * 1024 * 1024;
/// Maximum NBT recursion depth; compound/list nesting beyond this is rejected.
pub const MAX_NBT_DEPTH: u32 = 32;
/// Maximum NBT values retained from one document.
pub const MAX_NBT_NODES: usize = 10_000;
/// Maximum UTF-8 bytes in one NBT string (4096).
pub const MAX_NBT_STRING_BYTES: usize = 4096;
/// Maximum elements in one NBT array or list (65,536).
pub const MAX_NBT_ELEMENTS: usize = 65_536;
/// Maximum advancement entries retained from one JSON document.
pub const MAX_ADVANCEMENTS: usize = 10_000;
/// Maximum criteria names retained per advancement.
pub const MAX_CRITERIA: usize = 64;

const TAG_END: u8 = 0;
const TAG_BYTE: u8 = 1;
const TAG_SHORT: u8 = 2;
const TAG_INT: u8 = 3;
const TAG_LONG: u8 = 4;
const TAG_FLOAT: u8 = 5;
const TAG_DOUBLE: u8 = 6;
const TAG_BYTE_ARRAY: u8 = 7;
const TAG_STRING: u8 = 8;
const TAG_LIST: u8 = 9;
const TAG_COMPOUND: u8 = 10;
const TAG_INT_ARRAY: u8 = 11;
const TAG_LONG_ARRAY: u8 = 12;

/// One decoded NBT value. Arrays use vectors of the narrowed numeric types so callers
/// cannot accidentally treat a byte array as a string or an int array as a coordinate pair.
#[derive(Debug, Clone, PartialEq)]
pub enum NbtValue {
    Byte(i8),
    Short(i16),
    Int(i32),
    Long(i64),
    Float(f32),
    Double(f64),
    ByteArray(Vec<u8>),
    String(String),
    List(Vec<NbtValue>),
    Compound(BTreeMap<String, NbtValue>),
    IntArray(Vec<i32>),
    LongArray(Vec<i64>),
}

impl NbtValue {
    /// Returns the compound map when this value is a compound.
    pub fn as_compound(&self) -> Option<&BTreeMap<String, NbtValue>> {
        match self {
            Self::Compound(map) => Some(map),
            _ => None,
        }
    }
}

struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
    depth: u32,
    nodes: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, len: usize) -> Result<&'a [u8], String> {
        let end = self.pos.checked_add(len).ok_or("nbt-length-overflow")?;
        let slice = self.data.get(self.pos..end).ok_or("nbt-truncated")?;
        self.pos = end;
        Ok(slice)
    }

    fn u8(&mut self) -> Result<u8, String> {
        Ok(self.take(1)?[0])
    }

    fn u16(&mut self) -> Result<u16, String> {
        let b = self.take(2)?;
        Ok(u16::from_be_bytes([b[0], b[1]]))
    }

    fn i32(&mut self) -> Result<i32, String> {
        let b = self.take(4)?;
        Ok(i32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn i64(&mut self) -> Result<i64, String> {
        let b = self.take(8)?;
        Ok(i64::from_be_bytes([
            b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
        ]))
    }

    fn string(&mut self) -> Result<String, String> {
        let len = self.u16()? as usize;
        if len > MAX_NBT_STRING_BYTES {
            return Err(format!("nbt-string-too-long:{len}@{}", self.pos - 2));
        }
        let raw = self.take(len)?;
        String::from_utf8(raw.to_vec()).map_err(|_| "nbt-string-not-utf8".into())
    }

    fn node(&mut self) -> Result<(), String> {
        self.nodes += 1;
        if self.nodes > MAX_NBT_NODES {
            return Err("nbt-node-budget".into());
        }
        Ok(())
    }

    fn payload(&mut self, tag: u8) -> Result<NbtValue, String> {
        self.node()?;
        match tag {
            TAG_BYTE => Ok(NbtValue::Byte(self.take(1)?[0] as i8)),
            TAG_SHORT => Ok(NbtValue::Short(i16::from_be_bytes(
                self.take(2)?.try_into().map_err(|_| "nbt-short")?,
            ))),
            TAG_INT => Ok(NbtValue::Int(self.i32()?)),
            TAG_LONG => Ok(NbtValue::Long(self.i64()?)),
            TAG_FLOAT => {
                let bits = u32::from_be_bytes(self.take(4)?.try_into().map_err(|_| "nbt-float")?);
                Ok(NbtValue::Float(f32::from_bits(bits)))
            }
            TAG_DOUBLE => {
                let bits = u64::from_be_bytes(self.take(8)?.try_into().map_err(|_| "nbt-double")?);
                Ok(NbtValue::Double(f64::from_bits(bits)))
            }
            TAG_STRING => Ok(NbtValue::String(self.string()?)),
            TAG_BYTE_ARRAY => {
                let len = self.i32()?;
                let len = usize::try_from(len).map_err(|_| "nbt-bad-array-length")?;
                if len > MAX_NBT_ELEMENTS {
                    return Err("nbt-array-too-long".into());
                }
                Ok(NbtValue::ByteArray(self.take(len)?.to_vec()))
            }
            TAG_INT_ARRAY => {
                let len = self.array_len()?;
                let mut out = Vec::with_capacity(len.min(1024));
                for _ in 0..len {
                    out.push(self.i32()?);
                }
                Ok(NbtValue::IntArray(out))
            }
            TAG_LONG_ARRAY => {
                let len = self.array_len()?;
                let mut out = Vec::with_capacity(len.min(1024));
                for _ in 0..len {
                    out.push(self.i64()?);
                }
                Ok(NbtValue::LongArray(out))
            }
            TAG_LIST => {
                let element_tag = self.u8()?;
                let len = self.array_len()?;
                if self.depth + 1 > MAX_NBT_DEPTH {
                    return Err("nbt-depth".into());
                }
                self.depth += 1;
                let mut out = Vec::with_capacity(len.min(1024));
                for _ in 0..len {
                    if element_tag == TAG_END {
                        return Err("nbt-list-end-element".into());
                    }
                    out.push(self.payload(element_tag)?);
                }
                self.depth -= 1;
                Ok(NbtValue::List(out))
            }
            TAG_COMPOUND => {
                if self.depth + 1 > MAX_NBT_DEPTH {
                    return Err("nbt-depth".into());
                }
                self.depth += 1;
                let mut map = BTreeMap::new();
                loop {
                    let id = self.u8()?;
                    if id == TAG_END {
                        break;
                    }
                    let name = self.string()?;
                    let value = self.payload(id)?;
                    if map.insert(name, value).is_some() {
                        return Err("nbt-duplicate-key".into());
                    }
                }
                self.depth -= 1;
                Ok(NbtValue::Compound(map))
            }
            _ => Err("nbt-unknown-tag".into()),
        }
    }

    fn array_len(&mut self) -> Result<usize, String> {
        let len = self.i32()?;
        let len = usize::try_from(len).map_err(|_| "nbt-bad-array-length")?;
        if len > MAX_NBT_ELEMENTS {
            return Err("nbt-array-too-long".into());
        }
        Ok(len)
    }
}

/// Parses one uncompressed named NBT document. Rejects trailing bytes.
pub fn parse_nbt(data: &[u8]) -> Result<NbtValue, String> {
    let mut reader = Reader {
        data,
        pos: 0,
        depth: 0,
        nodes: 0,
    };
    let tag = reader.u8()?;
    let _root_name = reader.string()?;
    if tag != TAG_COMPOUND {
        return Err("nbt-root-not-compound".into());
    }
    let value = reader.payload(TAG_COMPOUND)?;
    if reader.pos != data.len() {
        return Err("nbt-trailing-bytes".into());
    }
    Ok(value)
}

/// Inflates a bounded gzip NBT payload and parses it. No path or process is opened.
pub fn decode_gzip_nbt(gz: &[u8]) -> Result<NbtValue, String> {
    let decoder = GzDecoder::new(gz);
    let mut plain = Vec::new();
    decoder
        .take(MAX_NBT_BYTES + 1)
        .read_to_end(&mut plain)
        .map_err(|_| "nbt-inflate-failed".to_string())?;
    if plain.len() as u64 > MAX_NBT_BYTES {
        return Err("nbt-inflate-budget".into());
    }
    parse_nbt(&plain)
}

/// Maps GLFW/LWJGL or symbolic tokens to Win32 virtual-key codes. This is a tooling copy of
/// the runtime importer so `xtask` does not depend on the game runtime crate; keep the tables
/// aligned when either changes.
pub fn token_to_vk(token: &str) -> Option<u32> {
    let stripped = token
        .trim()
        .strip_prefix("key.keyboard.")
        .or_else(|| token.trim().strip_prefix("key."))
        .unwrap_or(token.trim());
    if stripped.len() == 1 {
        let ch = stripped.chars().next()?.to_ascii_uppercase();
        if ch.is_ascii_alphanumeric() {
            return Some(ch as u32);
        }
    }
    match stripped.to_ascii_lowercase().as_str() {
        "space" => Some(0x20),
        "escape" | "esc" => Some(0x1B),
        "enter" | "return" => Some(0x0D),
        "tab" => Some(0x09),
        "left.shift" | "lshift" => Some(0xA0),
        "right.shift" | "rshift" => Some(0xA1),
        "left.control" | "lctrl" => Some(0xA2),
        "right.control" | "rctrl" => Some(0xA3),
        "left.alt" | "lalt" => Some(0xA4),
        "right.alt" | "ralt" => Some(0xA5),
        "up" => Some(0x26),
        "down" => Some(0x28),
        "left" => Some(0x25),
        "right" => Some(0x27),
        "17" => Some(0x57),
        "30" => Some(0x41),
        "31" => Some(0x53),
        "32" => Some(0x44),
        "57" => Some(0x20),
        "18" => Some(0x45),
        "29" => Some(0xA2),
        "42" => Some(0xA0),
        _ => None,
    }
}

/// Named player bindings read from `options.txt`.
pub fn parse_options(contents: &str) -> BTreeMap<String, u32> {
    let mut bindings = BTreeMap::new();
    for raw in contents.lines() {
        let Some((key, value)) = raw.trim().split_once(':') else {
            continue;
        };
        let logical = match key.trim() {
            "key_key.forward" => "MoveForward",
            "key_key.back" => "MoveBackward",
            "key_key.left" => "MoveLeft",
            "key_key.right" => "MoveRight",
            "key_key.jump" => "Jump",
            "key_key.sneak" => "Sneak",
            "key_key.sprint" => "Sprint",
            "key_key.inventory" => "OpenInventory",
            "key_key.drop" => "DropItem",
            _ => continue,
        };
        if let Some(vk) = token_to_vk(value) {
            bindings.insert(logical.to_string(), vk);
        }
    }
    bindings
}

/// Counts and optional `DataVersion` from a plain-JSON stats export.
#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize)]
pub struct McStats {
    pub data_version: Option<u64>,
    pub categories: BTreeMap<String, BTreeMap<String, u64>>,
}

/// Parses a Minecraft `stats/<uuid>.json` document.
pub fn parse_stats(raw: &str) -> Result<McStats, String> {
    let doc: Value = serde_json::from_str(raw).map_err(|e| format!("stats-json:{e}"))?;
    let obj = doc.as_object().ok_or("stats-not-object")?;
    let data_version = obj.get("DataVersion").and_then(Value::as_u64);
    let stats = obj
        .get("stats")
        .and_then(Value::as_object)
        .ok_or("stats-missing")?;
    let mut categories = BTreeMap::new();
    for (category, value) in stats {
        let entries = value.as_object().ok_or("stats-category-not-object")?;
        let mut counts = BTreeMap::new();
        for (name, count) in entries {
            let n = count.as_u64().ok_or("stats-count-not-integer")?;
            counts.insert(name.clone(), n);
        }
        categories.insert(category.clone(), counts);
    }
    Ok(McStats {
        data_version,
        categories,
    })
}

/// One completed advancement or recipe from a plain-JSON `advancements/<uuid>.json`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct AdvancementFact {
    pub id: String,
    pub criteria: Vec<String>,
    pub first_timestamp: Option<String>,
}

/// Parses only `done: true` entries, sorted by id for deterministic reports.
pub fn parse_advancements(raw: &str) -> Result<Vec<AdvancementFact>, String> {
    let doc: Value = serde_json::from_str(raw).map_err(|e| format!("advancements-json:{e}"))?;
    let obj = doc.as_object().ok_or("advancements-not-object")?;
    if obj.len() > MAX_ADVANCEMENTS {
        return Err("advancements-budget".into());
    }
    let mut out = Vec::new();
    for (id, value) in obj {
        if id.len() > MAX_NBT_STRING_BYTES {
            return Err("advancement-id-too-long".into());
        }
        // Some exports carry a top-level `DataVersion` scalar; it is not an advancement.
        let Some(entry) = value.as_object() else {
            continue;
        };
        if !entry.get("done").and_then(Value::as_bool).unwrap_or(false) {
            continue;
        }
        let mut criteria = Vec::new();
        if let Some(map) = entry.get("criteria").and_then(Value::as_object) {
            if map.len() > MAX_CRITERIA {
                return Err("advancement-criteria-budget".into());
            }
            criteria = map.keys().cloned().collect();
            criteria.sort();
        }
        let first_timestamp = criteria
            .first()
            .and_then(|key| map_string(entry, "criteria", key));
        out.push(AdvancementFact {
            id: id.clone(),
            criteria,
            first_timestamp,
        });
    }
    out.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(out)
}

fn map_string(entry: &serde_json::Map<String, Value>, section: &str, key: &str) -> Option<String> {
    entry
        .get(section)?
        .as_object()?
        .get(key)?
        .as_str()
        .map(str::to_owned)
}

/// Level identity read from `level.dat` NBT. Unknown fields stay `None`.
#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize)]
pub struct LevelSummary {
    pub level_name: Option<String>,
    pub seed: Option<i64>,
    pub spawn: Option<(i32, i32, i32)>,
    pub version_name: Option<String>,
    pub version_id: Option<i32>,
}

/// Reads the reviewed `Data` fields from a level NBT document.
pub fn level_summary(nbt: &NbtValue) -> Result<LevelSummary, String> {
    let root = nbt.as_compound().ok_or("level-root-not-compound")?;
    let data = root
        .get("Data")
        .and_then(NbtValue::as_compound)
        .ok_or("level-data-missing")?;
    let level_name = match data.get("LevelName") {
        Some(NbtValue::String(s)) => Some(s.clone()),
        None => None,
        _ => return Err("level-name-type".into()),
    };
    let seed = match data.get("RandomSeed") {
        Some(NbtValue::Long(v)) => Some(*v),
        None => None,
        _ => return Err("level-seed-type".into()),
    };
    let spawn = match (data.get("SpawnX"), data.get("SpawnY"), data.get("SpawnZ")) {
        (Some(NbtValue::Int(x)), Some(NbtValue::Int(y)), Some(NbtValue::Int(z))) => {
            Some((*x, *y, *z))
        }
        (None, None, None) => None,
        _ => return Err("level-spawn-type".into()),
    };
    let (version_name, version_id) = match data.get("Version").and_then(NbtValue::as_compound) {
        Some(version) => {
            let name = match version.get("Name") {
                Some(NbtValue::String(s)) => Some(s.clone()),
                None => None,
                _ => return Err("level-version-name-type".into()),
            };
            let id = match version.get("Id") {
                Some(NbtValue::Int(v)) => Some(*v),
                None => None,
                _ => return Err("level-version-id-type".into()),
            };
            (name, id)
        }
        None => (None, None),
    };
    Ok(LevelSummary {
        level_name,
        seed,
        spawn,
        version_name,
        version_id,
    })
}

/// `cargo xtask minecraft-inspect <SAVE_DIR> [--options <PATH>] [--output <JSON>]`.
///
/// Explicit paths only; never infers a Minecraft directory, opens a process or writes to the
/// save directory. The only optional write is the requested report path.
pub fn run(args: &[String]) -> Result<(), String> {
    use maelstrom_core::virtual_patch::sha256_hex;
    use std::fs;
    use std::path::Path;

    const MAX_ARTIFACT_BYTES: u64 = 1024 * 1024;

    let position = args.iter().position(|a| a == "minecraft-inspect").unwrap_or(0);
    let save_dir = args
        .get(position + 1)
        .ok_or("missing <SAVE_DIR> for minecraft-inspect")?;
    let save_dir = Path::new(save_dir);
    if !save_dir.is_dir() {
        return Err("save directory does not exist".into());
    }
    let option_arg = args
        .iter()
        .position(|a| a == "--options")
        .and_then(|index| args.get(index + 1));
    let output_arg = args
        .iter()
        .position(|a| a == "--output")
        .and_then(|index| args.get(index + 1));

    let read_bounded = |path: &Path| -> Result<Vec<u8>, String> {
        let bytes = fs::read(path).map_err(|e| format!("read failed: {e}"))?;
        if bytes.len() as u64 > MAX_ARTIFACT_BYTES {
            return Err(format!("artifact exceeds {MAX_ARTIFACT_BYTES} bytes: {}", path.display()));
        }
        Ok(bytes)
    };

    let mut sources = serde_json::Map::new();
    let mut report = serde_json::json!({
        "schemaVersion": 1,
        "kind": "minecraft.save.inspect",
        "readOnly": true,
        "noLiveProcess": true,
        "noNetwork": true,
        "noSaveWrite": true,
    });

    if let Some(path) = option_arg {
        let bytes = read_bounded(Path::new(path))?;
        let text = String::from_utf8(bytes.clone()).map_err(|_| "options-not-utf8".to_string())?;
        sources.insert(
            "options".into(),
            serde_json::json!({ "path": path, "sha256": sha256_hex(&bytes) }),
        );
        report["bindings"] = serde_json::json!(parse_options(&text));
    }

    let level_path = save_dir.join("level.dat");
    if level_path.is_file() {
        let bytes = read_bounded(&level_path)?;
        let summary = level_summary(&decode_gzip_nbt(&bytes)?)?;
        sources.insert(
            "level".into(),
            serde_json::json!({ "path": "level.dat", "sha256": sha256_hex(&bytes) }),
        );
        report["level"] = serde_json::json!(summary);
    }

    for folder in ["stats", "advancements"] {
        let dir = save_dir.join(folder);
        if !dir.is_dir() {
            continue;
        }
        let mut files: Vec<_> = fs::read_dir(&dir)
            .map_err(|e| format!("read dir failed: {e}"))?
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| path.extension().and_then(|e| e.to_str()) == Some("json"))
            .collect();
        files.sort();
        let mut parsed = Vec::new();
        for path in files {
            let bytes = read_bounded(&path)?;
            let text = String::from_utf8(bytes.clone()).map_err(|_| "artifact-not-utf8".to_string())?;
            let value = if folder == "stats" {
                serde_json::to_value(parse_stats(&text)?).map_err(|e| e.to_string())?
            } else {
                serde_json::to_value(parse_advancements(&text)?).map_err(|e| e.to_string())?
            };
            sources.insert(
                format!("{folder}:{}", path.file_name().unwrap_or_default().to_string_lossy()),
                serde_json::json!({ "sha256": sha256_hex(&bytes) }),
            );
            parsed.push(value);
        }
        report[folder] = serde_json::json!(parsed);
    }

    report["sources"] = serde_json::Value::Object(sources);
    let text = serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?;
    match output_arg {
        Some(path) => {
            fs::write(path, format!("{text}\n")).map_err(|e| format!("write failed: {e}"))?;
            println!("minecraft inspect report written: {path}");
        }
        None => println!("{text}"),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(tag: u8, name: &str, payload: &[u8]) -> Vec<u8> {
        let mut out = vec![tag];
        out.extend_from_slice(&(name.len() as u16).to_be_bytes());
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(payload);
        out
    }

    fn nbt_document() -> Vec<u8> {
        let mut version_payload = named(
            TAG_STRING,
            "Name",
            &[0, 7, b'1', b'.', b'2', b'1', b'.', b'4', b'x'],
        );
        version_payload.extend_from_slice(&named(TAG_INT, "Id", &1234i32.to_be_bytes()));
        version_payload.push(TAG_END);
        let mut data_payload = Vec::new();
        data_payload.extend_from_slice(&named(
            TAG_STRING,
            "LevelName",
            &[0, 4, b'T', b'e', b's', b't'],
        ));
        data_payload.extend_from_slice(&named(TAG_LONG, "RandomSeed", &7i64.to_be_bytes()));
        data_payload.extend_from_slice(&named(TAG_INT, "SpawnX", &10i32.to_be_bytes()));
        data_payload.extend_from_slice(&named(TAG_INT, "SpawnY", &64i32.to_be_bytes()));
        data_payload.extend_from_slice(&named(TAG_INT, "SpawnZ", &(-4i32).to_be_bytes()));
        data_payload.extend_from_slice(&named(TAG_COMPOUND, "Version", &version_payload));
        data_payload.push(TAG_END);
        let mut root_payload = named(TAG_COMPOUND, "Data", &data_payload);
        root_payload.push(TAG_END);
        named(TAG_COMPOUND, "", &root_payload)
    }

    #[test]
    fn parses_synthetic_nbt_and_level_summary() {
        let doc = nbt_document();
        let nbt = parse_nbt(&doc).expect("nbt");
        let summary = level_summary(&nbt).expect("summary");
        assert_eq!(summary.level_name.as_deref(), Some("Test"));
        assert_eq!(summary.seed, Some(7));
        assert_eq!(summary.spawn, Some((10, 64, -4)));
        assert_eq!(summary.version_id, Some(1234));
    }

    #[test]
    fn gzip_round_trip_and_budget() {
        let doc = nbt_document();
        let mut encoder = GzEncoder::new(Vec::new(), Compression::fast());
        encoder.write_all(&doc).expect("encode");
        let gz = encoder.finish().expect("finish");
        assert!(decode_gzip_nbt(&gz).is_ok());
        assert_eq!(
            parse_nbt(&[TAG_COMPOUND, 0, 99]).err().as_deref(),
            Some("nbt-truncated")
        );
    }

    #[test]
    fn stats_and_advancements_are_read_only_facts() {
        let stats = parse_stats(
            r#"{"DataVersion":123,"stats":{"minecraft:crafted":{"minecraft:crafting_table":2}}}"#,
        )
        .expect("stats");
        assert_eq!(stats.data_version, Some(123));
        assert_eq!(
            stats.categories["minecraft:crafted"]["minecraft:crafting_table"],
            2
        );
        let adv = parse_advancements(
            r#"{"minecraft:recipes/tools/flint_and_steel":{"done":true,"criteria":{" crafting ":"2026-01-01"}},"minecraft:story/enter_the_nether":{"done":false}}"#,
        )
        .expect("adv");
        assert_eq!(adv.len(), 1);
        assert_eq!(adv[0].id, "minecraft:recipes/tools/flint_and_steel");
        assert_eq!(adv[0].criteria, vec![" crafting "]);
    }

    #[test]
    fn options_parser_maps_bindings() {
        let map =
            parse_options("key_key.forward:key.keyboard.w\nkey_key.jump:key.keyboard.space\n");
        assert_eq!(map.get("MoveForward"), Some(&0x57));
        assert_eq!(map.get("Jump"), Some(&0x20));
    }
}
