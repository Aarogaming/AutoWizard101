//! `legacy_asset_catalog`: Pure-Rust loaders, query engine, and KnowledgeDb importer for
//! retained `ProjectMaelstrom/` Wizard101 data assets.
//!
//! Replaces retired C# loaders for:
//! - `ProjectMaelstrom/ProjectMaelstrom/Resources/ui_anchors.v1.json` (normalized UI anchor rects
//!   and Bazaar table grid geometry)
//! - `ProjectMaelstrom/ProjectMaelstrom/Resources/1280x720/rois.json` (normalized HUD gauge ROIs)
//! - `ProjectMaelstrom/ProjectMaelstrom/Resources/W101GoalCards.json` (19 Wizard101 goal cards)
//! - `ProjectMaelstrom/ProjectMaelstrom/Scripts/Data/WizWiki/wizwiki_companion.json` (bosses,
//!   zones, schools, health, and structured cheat triggers, importable directly into SQLite
//!   `KnowledgeDb` under `uncertainty = 'documented'` and `authored_by = 'import'`)
//!
//! # Safety & Fail-Closed Boundaries
//! - Read-only offline parsing and optional transactional SQLite import: sends zero input, opens
//!   zero client windows, and makes zero network requests.
//! - Every file read is size-bounded (`2 MiB` small catalogs, `16 MiB` WizWiki JSON) and rejects
//!   symlinks and non-regular files.
//! - Normalized coordinates are validated finite within `[0.0, 1.0]` before resolving pixel rects.
//! - WizWiki imports run inside one SQLite transaction with `PRAGMA foreign_keys = ON` and pass
//!   both `PRAGMA foreign_key_check` and `PRAGMA integrity_check` before returning success.

use crate::adapter_sensors::SensorRoiRect;
use crate::client_preflight::sha256_hex;
use crate::knowledge_db::build_knowledge_db;
use maelstrom_core::data_service::{
    CallSpec, Capability, CapabilityProvider, MasterRegistry, ModuleRegistry,
};
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[CallSpec {
        capability: "platform.assets.legacy-catalog",
        inputs: &["legacy-asset-json", "query"],
        outputs: &["asset-catalog-report", "knowledge-db-import-summary"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &["platform.knowledge.compile-query"],
};

/// Maximum file size for small legacy JSON catalogs (`ui_anchors`, `rois`, `W101GoalCards`: 2 MiB).
const MAX_CATALOG_BYTES: u64 = 2 * 1_048_576;
/// Maximum file size for `wizwiki_companion.json` (`16 MiB`; checked-in dataset is ~1.94 MiB).
const MAX_WIZWIKI_BYTES: u64 = 16 * 1_048_576;
/// Maximum query result limit returned by `--legacy-assets wizwiki`.
const MAX_SEARCH_LIMIT: usize = 500;
/// Default query result limit returned by `--legacy-assets wizwiki`.
const DEFAULT_SEARCH_LIMIT: usize = 25;
/// Canonical game ID used in `research/game_knowledge_schema.sql` for Wizard101 imports.
const W101_GAME_ID: &str = "maelstrom.game.w101";
/// Canonical domain ID for imported WizWiki creatures and boss cheats.
const WIZWIKI_DOMAIN_ID: &str = "wizwiki-creatures";
/// Canonical source ID for the bundled WizWiki companion JSON artifact.
const WIZWIKI_SOURCE_ID: &str = "maelstrom.source.w101.wizwiki-companion";
/// Canonical source revision ID for revision 1 of the bundled WizWiki companion JSON artifact.
const WIZWIKI_SOURCE_REV_ID: &str = "maelstrom.source-revision.w101.wizwiki-companion.1";
/// Fallback ISO retrieval date when `SourceUpdatedAt` is absent or out of range.
const FALLBACK_RETRIEVED_ON: &str = "2026-03-21";

/// Normalized UI anchor entry loaded from `Resources/ui_anchors.v1.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UiAnchorEntry {
    /// Normalized bounding box `[x, y, width, height]` in `0.0..=1.0`.
    pub rect: [f64; 4],
    /// Optional literal OCR string expected inside this anchor.
    #[serde(default)]
    pub expected_ocr: String,
    /// Optional SHA-256 fallback image digest.
    #[serde(default)]
    pub fallback_image_hash: Option<String>,
    /// Human-readable description of the UI region.
    #[serde(default)]
    pub description: String,
    /// Optional row count for table anchors (e.g. Bazaar item listing table).
    #[serde(default)]
    pub row_count: Option<u32>,
    /// Optional normalized vertical stride between table rows.
    #[serde(default)]
    pub row_stride_y: Option<f64>,
    /// Optional normalized horizontal `[start, end]` column ranges inside a table anchor.
    #[serde(default)]
    pub columns: BTreeMap<String, [f64; 2]>,
}

impl UiAnchorEntry {
    /// Validates finite normalized bounds (`0.0..=1.0`, positive width/height).
    pub fn validate(&self, name: &str) -> Result<(), String> {
        validate_normalized_rect(self.rect, name)?;
        if let Some(stride) = self.row_stride_y {
            if !stride.is_finite() || stride <= 0.0 || stride > 1.0 {
                return Err(format!("anchor '{name}' has invalid row_stride_y {stride}"));
            }
        }
        for (col, &[start, end]) in &self.columns {
            if !start.is_finite()
                || !end.is_finite()
                || !(0.0..=1.0).contains(&start)
                || !(0.0..=1.0).contains(&end)
                || end <= start
            {
                return Err(format!(
                    "anchor '{name}' column '{col}' range [{start}, {end}] is invalid"
                ));
            }
        }
        Ok(())
    }

    /// Resolves this anchor's normalized rectangle onto a `(frame_w, frame_h)` pixel frame.
    pub fn resolve_to_frame(&self, frame_w: u32, frame_h: u32) -> Result<SensorRoiRect, String> {
        normalized_to_sensor_roi(self.rect, frame_w, frame_h)
    }
}

/// Top-level `Resources/ui_anchors.v1.json` document.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UiAnchorTable {
    /// Client version tag recorded in the anchor table.
    #[serde(default)]
    pub client_version: String,
    /// Aspect ratio tag (e.g. `"16:9"`).
    #[serde(default)]
    pub aspect_ratio: String,
    /// Named normalized UI anchors.
    pub anchors: BTreeMap<String, UiAnchorEntry>,
}

/// One normalized HUD gauge ROI loaded from `Resources/1280x720/rois.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LegacyHudRoi {
    /// Logical gauge name (e.g. `"health"`, `"mana"`, `"energy"`, `"gold"`, `"potions"`).
    pub name: String,
    /// Normalized left coordinate in `0.0..=1.0`.
    pub x: f64,
    /// Normalized top coordinate in `0.0..=1.0`.
    pub y: f64,
    /// Normalized width in `0.0..=1.0`.
    pub width: f64,
    /// Normalized height in `0.0..=1.0`.
    pub height: f64,
}

impl LegacyHudRoi {
    /// Resolves this ROI onto a `(frame_w, frame_h)` pixel frame.
    pub fn resolve_to_frame(&self, frame_w: u32, frame_h: u32) -> Result<SensorRoiRect, String> {
        normalized_to_sensor_roi([self.x, self.y, self.width, self.height], frame_w, frame_h)
    }
}

/// One Wizard101 goal card loaded from `Resources/W101GoalCards.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct W101GoalCard {
    /// Stable goal identifier (e.g. `"w101.goal.amber"`).
    pub id: String,
    /// Goal intent name (e.g. `"CollectAmber"`).
    pub intent: String,
    /// Human-readable card title.
    pub title: String,
    /// Icon slug.
    #[serde(default)]
    pub icon: String,
    /// Operator-facing goal summary.
    #[serde(default)]
    pub description: String,
    /// Optional parameter input label (e.g. `"Boss name"`, `"Reagent name"`).
    #[serde(default, rename = "parameterLabel")]
    pub parameter_label: Option<String>,
    /// Optional fixed choice list (e.g. Archmastery schools).
    #[serde(default)]
    pub choices: Vec<String>,
}

/// One structured boss cheat trigger inside a [`WizWikiCreature`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WizWikiCheat {
    /// Primary cheat description text.
    #[serde(default)]
    pub text: String,
    /// Trigger timing classification (e.g. `"start_of_battle"`, `"conditional"`, `"passive"`).
    #[serde(default, rename = "type")]
    pub cheat_type: String,
    /// Additional bulleted sub-points clarifying the cheat rule.
    #[serde(default)]
    pub sub_points: Vec<String>,
}

/// One Wizard101 creature/boss record loaded from `Scripts/Data/WizWiki/wizwiki_companion.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WizWikiCreature {
    /// Creature display name.
    #[serde(default, rename = "Name")]
    pub name: String,
    /// Hierarchical world/area zone path (e.g. `"Karamelle > Karamelle City > ..."`).
    #[serde(default, rename = "Zone")]
    pub zone: String,
    /// Magic school (e.g. `"Shadow"`, `"Fire"`, `"Death"`).
    #[serde(default, rename = "School")]
    pub school: String,
    /// Creature rank/category (e.g. `"Boss"`, `"Mob"`).
    #[serde(default, rename = "Type")]
    pub creature_type: String,
    /// Upstream source tag (e.g. `"wizard101-companion"`).
    #[serde(default, rename = "Source")]
    pub source: String,
    /// Display health string or number normalized to string.
    #[serde(default, rename = "Health", deserialize_with = "de_string_or_number")]
    pub health: String,
    /// Canonical Wiki page URL for provenance.
    #[serde(default, rename = "SourceUrl")]
    pub source_url: String,
    /// Strategy/context note from the Wiki entry.
    #[serde(default, rename = "Description")]
    pub description: String,
    /// Optional Unix timestamp (seconds) when the companion record was refreshed.
    #[serde(default, rename = "SourceUpdatedAt")]
    pub source_updated_at: Option<f64>,
    /// Structured cheat mechanics for this creature.
    #[serde(default, rename = "Cheats")]
    pub cheats: Vec<WizWikiCheat>,
}

/// Summary returned after importing `wizwiki_companion.json` into SQLite `KnowledgeDb`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WizWikiImportSummary {
    /// Target SQLite database path.
    pub db_path: String,
    /// Total creature entities processed and ensured in `entities`.
    pub entities_imported: usize,
    /// Number of creatures that carried at least one cheat entry.
    pub creatures_with_cheats: usize,
    /// Total boss-cheat claims ensured in `claims`.
    pub cheat_claims_imported: usize,
    /// SHA-256 hex digest of the raw `wizwiki_companion.json` bytes.
    pub source_sha256: String,
    /// ISO `YYYY-MM-DD` retrieval date stamped on the source revision.
    pub retrieved_on: String,
    /// SQLite `PRAGMA integrity_check` result (`"ok"`).
    pub integrity: String,
}

/// One WAD-derived placement area for a Wizard101 quest item (`W101FindPlacements.json`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FindPlacementArea {
    /// Area display name (e.g. `"Crescent Beach"`).
    #[serde(default)]
    pub name: String,
    /// Optional alternate area aliases.
    #[serde(default)]
    pub aliases: Vec<String>,
    /// Canonical W101 zone path.
    #[serde(default)]
    pub zone: String,
    /// Optional detail string.
    #[serde(default)]
    pub detail: Option<String>,
    /// Candidate `[x, y, z]` coordinates extracted from WAD `gamedata.bin`.
    #[serde(default)]
    pub position: [f64; 3],
    /// Source WAD/nav provenance fields (passthrough JSON).
    #[serde(default)]
    pub source: Value,
}

/// One Wizard101 quest item placement record (`W101FindPlacements.json`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FindPlacementQuest {
    /// Quest title.
    pub title: String,
    /// Collectible item name.
    #[serde(default)]
    pub item: String,
    /// Quest objective aliases.
    #[serde(default)]
    pub aliases: Vec<String>,
    /// Candidate areas where this item was located.
    #[serde(default)]
    pub areas: Vec<FindPlacementArea>,
    /// Journal locale provenance.
    #[serde(default)]
    pub journal: Value,
}

/// Top-level `Resources/W101FindPlacements.json` document.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct W101FindPlacementsDoc {
    /// Document schema version.
    #[serde(rename = "schemaVersion")]
    pub schema_version: u32,
    /// Indexed quest placement entries.
    pub quests: Vec<FindPlacementQuest>,
}

/// Validation summary for one retained routine graph JSON in `Resources/Routines/`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LegacyRoutineSummary {
    /// Filename inside the routines directory.
    pub file: String,
    /// Routine ID declared in the graph JSON.
    pub id: String,
    /// Game identifier declared in the graph JSON.
    pub game_id: String,
    /// Entry node ID.
    pub start_node: String,
    /// Number of nodes in the graph.
    pub node_count: usize,
    /// Total directed edges across all nodes.
    pub edge_count: usize,
    /// Whether `RoutineGraph::validate_structure` succeeded.
    pub valid: bool,
    /// Validation error message when `valid == false`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// Filter parameters for offline queries against [`WizWikiCreature`] records.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WizWikiSearchFilter {
    /// Case-insensitive substring matched against name, zone, description, or cheat text.
    pub query: Option<String>,
    /// Case-insensitive exact school filter (e.g. `"Shadow"`).
    pub school: Option<String>,
    /// When `true`, keep only entries whose `creature_type` contains `"boss"`.
    pub boss_only: bool,
    /// When `true`, keep only entries with at least one cheat rule.
    pub cheats_only: bool,
    /// Maximum returned rows (`1..=500`).
    pub limit: usize,
}

/// Parsed CLI command for `maelstrom-runner --legacy-assets ...`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LegacyAssetCommand {
    /// Load and validate `ui_anchors.v1.json`, optionally resolving pixel rects for `(w, h)`.
    Anchors {
        /// Path to `ui_anchors.v1.json`.
        path: PathBuf,
        /// Optional target frame dimensions `(width, height)`.
        frame_size: Option<(u32, u32)>,
    },
    /// Load and validate `1280x720/rois.json`, optionally resolving pixel rects for `(w, h)`.
    Rois {
        /// Path to `rois.json`.
        path: PathBuf,
        /// Optional target frame dimensions `(width, height)`.
        frame_size: Option<(u32, u32)>,
    },
    /// Load and search `W101GoalCards.json`.
    Goals {
        /// Path to `W101GoalCards.json`.
        path: PathBuf,
        /// Optional case-insensitive filter across id/intent/title/description.
        search: Option<String>,
    },
    /// Load and search `wizwiki_companion.json`.
    WizWiki {
        /// Path to `wizwiki_companion.json`.
        path: PathBuf,
        /// Filter options.
        filter: WizWikiSearchFilter,
    },
    /// Import `wizwiki_companion.json` into a `KnowledgeDb` SQLite database.
    ImportWizWiki {
        /// Path to `wizwiki_companion.json`.
        path: PathBuf,
        /// Target SQLite DB path (compiled from `schema` first if missing).
        db: PathBuf,
        /// Optional `game_knowledge_schema.sql` path used when creating a new DB.
        schema: Option<PathBuf>,
    },
    /// Load and search `W101FindPlacements.json`.
    Placements {
        /// Path to `W101FindPlacements.json`.
        path: PathBuf,
        /// Optional case-insensitive filter across quest title, item, aliases, or zone.
        search: Option<String>,
    },
    /// Load and structurally validate every `*.json` routine graph in a directory.
    Routines {
        /// Directory containing `RoutineGraph` JSON files (e.g. `Resources/Routines`).
        dir: PathBuf,
    },
}

/// Data-service capability contract for `platform.assets.legacy-catalog`.
pub struct InspectLegacyAssets;

impl Capability for InspectLegacyAssets {
    const ID: &'static str = "platform.assets.legacy-catalog";
    type Request<'a> = (&'a LegacyAssetCommand, &'a MasterRegistry);
    type Response = Result<Value, String>;
}

/// Data-service provider executing [`LegacyAssetCommand`].
pub struct LegacyAssetProvider;

impl CapabilityProvider<InspectLegacyAssets> for LegacyAssetProvider {
    const REGISTRY: &'static ModuleRegistry = &REGISTRY;

    fn invoke(
        &self,
        (cmd, registry): (&LegacyAssetCommand, &MasterRegistry),
    ) -> Result<Value, String> {
        execute_legacy_asset_command(cmd, registry)
    }
}

/// Runs `--legacy-assets ...` through the data-service registry, or returns `None` when not asked.
pub fn run(args: &[String], registry: &MasterRegistry) -> Option<Result<Value, String>> {
    if !args.iter().any(|a| a == "--legacy-assets") {
        return None;
    }
    Some(parse_legacy_asset_args(args).and_then(|cmd| {
        registry
            .call::<InspectLegacyAssets, _>(&LegacyAssetProvider, (&cmd, registry))
            .map_err(|e| format!("legacy-assets refused: {e:?}"))?
    }))
}

/// Strictly parses `maelstrom-runner --legacy-assets <anchors|rois|goals|wizwiki|import-wizwiki> ...`.
pub fn parse_legacy_asset_args(args: &[String]) -> Result<LegacyAssetCommand, String> {
    if args.first().map(String::as_str) != Some("--legacy-assets") {
        return Err(String::from("--legacy-assets must be the first argument"));
    }
    let Some(sub) = args.get(1).map(String::as_str) else {
        return Err(String::from(
            "--legacy-assets requires a subcommand: anchors | rois | goals | wizwiki | import-wizwiki | placements | routines",
        ));
    };
    let rest = &args[2..];
    match sub {
        "anchors" | "rois" => {
            let mut path: Option<PathBuf> = None;
            let mut frame_size: Option<(u32, u32)> = None;
            let mut i = 0;
            while i < rest.len() {
                match rest[i].as_str() {
                    "--frame" => {
                        if frame_size.is_some() {
                            return Err(String::from("duplicate --frame argument"));
                        }
                        let val = take_val(rest, i, "--frame")?;
                        frame_size = Some(parse_frame_size(val)?);
                        i += 2;
                    }
                    other if other.starts_with("--") => {
                        return Err(format!("unexpected option '{other}' for --legacy-assets {sub}"));
                    }
                    pos => {
                        if path.is_some() {
                            return Err(format!(
                                "unexpected extra argument '{pos}' for --legacy-assets {sub}"
                            ));
                        }
                        path = Some(PathBuf::from(pos));
                        i += 1;
                    }
                }
            }
            let path = path.ok_or_else(|| {
                format!("--legacy-assets {sub} requires <JSON_PATH> [--frame WxH]")
            })?;
            Ok(if sub == "anchors" {
                LegacyAssetCommand::Anchors { path, frame_size }
            } else {
                LegacyAssetCommand::Rois { path, frame_size }
            })
        }
        "goals" => {
            let mut path: Option<PathBuf> = None;
            let mut search: Option<String> = None;
            let mut i = 0;
            while i < rest.len() {
                match rest[i].as_str() {
                    "--search" => {
                        if search.is_some() {
                            return Err(String::from("duplicate --search argument"));
                        }
                        search = Some(take_val(rest, i, "--search")?.to_string());
                        i += 2;
                    }
                    other if other.starts_with("--") => {
                        return Err(format!("unexpected option '{other}' for --legacy-assets goals"));
                    }
                    pos => {
                        if path.is_some() {
                            return Err(format!(
                                "unexpected extra argument '{pos}' for --legacy-assets goals"
                            ));
                        }
                        path = Some(PathBuf::from(pos));
                        i += 1;
                    }
                }
            }
            let path = path.ok_or_else(|| {
                String::from("--legacy-assets goals requires <W101GoalCards.json> [--search <TEXT>]")
            })?;
            Ok(LegacyAssetCommand::Goals { path, search })
        }
        "wizwiki" => {
            let mut path: Option<PathBuf> = None;
            let mut query: Option<String> = None;
            let mut school: Option<String> = None;
            let mut boss_only = false;
            let mut cheats_only = false;
            let mut limit: Option<usize> = None;
            let mut i = 0;
            while i < rest.len() {
                match rest[i].as_str() {
                    "--search" => {
                        if query.is_some() {
                            return Err(String::from("duplicate --search argument"));
                        }
                        query = Some(take_val(rest, i, "--search")?.to_string());
                        i += 2;
                    }
                    "--school" => {
                        if school.is_some() {
                            return Err(String::from("duplicate --school argument"));
                        }
                        school = Some(take_val(rest, i, "--school")?.to_string());
                        i += 2;
                    }
                    "--boss-only" => {
                        if boss_only {
                            return Err(String::from("duplicate --boss-only argument"));
                        }
                        boss_only = true;
                        i += 1;
                    }
                    "--cheats-only" => {
                        if cheats_only {
                            return Err(String::from("duplicate --cheats-only argument"));
                        }
                        cheats_only = true;
                        i += 1;
                    }
                    "--limit" => {
                        if limit.is_some() {
                            return Err(String::from("duplicate --limit argument"));
                        }
                        let raw = take_val(rest, i, "--limit")?;
                        let n: usize = raw
                            .parse()
                            .map_err(|_| format!("invalid --limit '{raw}'"))?;
                        if n == 0 || n > MAX_SEARCH_LIMIT {
                            return Err(format!(
                                "--limit must be between 1 and {MAX_SEARCH_LIMIT}"
                            ));
                        }
                        limit = Some(n);
                        i += 2;
                    }
                    other if other.starts_with("--") => {
                        return Err(format!(
                            "unexpected option '{other}' for --legacy-assets wizwiki"
                        ));
                    }
                    pos => {
                        if path.is_some() {
                            return Err(format!(
                                "unexpected extra argument '{pos}' for --legacy-assets wizwiki"
                            ));
                        }
                        path = Some(PathBuf::from(pos));
                        i += 1;
                    }
                }
            }
            let path = path.ok_or_else(|| {
                String::from(
                    "--legacy-assets wizwiki requires <wizwiki_companion.json> [--search <Q>] [--school <S>] [--boss-only] [--cheats-only] [--limit <N>]",
                )
            })?;
            Ok(LegacyAssetCommand::WizWiki {
                path,
                filter: WizWikiSearchFilter {
                    query,
                    school,
                    boss_only,
                    cheats_only,
                    limit: limit.unwrap_or(DEFAULT_SEARCH_LIMIT),
                },
            })
        }
        "import-wizwiki" => {
            let mut path: Option<PathBuf> = None;
            let mut db: Option<PathBuf> = None;
            let mut schema: Option<PathBuf> = None;
            let mut i = 0;
            while i < rest.len() {
                match rest[i].as_str() {
                    "--db" => {
                        if db.is_some() {
                            return Err(String::from("duplicate --db argument"));
                        }
                        db = Some(PathBuf::from(take_val(rest, i, "--db")?));
                        i += 2;
                    }
                    "--schema" => {
                        if schema.is_some() {
                            return Err(String::from("duplicate --schema argument"));
                        }
                        schema = Some(PathBuf::from(take_val(rest, i, "--schema")?));
                        i += 2;
                    }
                    other if other.starts_with("--") => {
                        return Err(format!(
                            "unexpected option '{other}' for --legacy-assets import-wizwiki"
                        ));
                    }
                    pos => {
                        if path.is_some() {
                            return Err(format!(
                                "unexpected extra argument '{pos}' for --legacy-assets import-wizwiki"
                            ));
                        }
                        path = Some(PathBuf::from(pos));
                        i += 1;
                    }
                }
            }
            let path = path.ok_or_else(|| {
                String::from(
                    "--legacy-assets import-wizwiki requires <wizwiki_companion.json> --db <OUT_DB> [--schema <SQL>]",
                )
            })?;
            let db = db.ok_or_else(|| {
                String::from("--legacy-assets import-wizwiki requires --db <OUT_DB>")
            })?;
            Ok(LegacyAssetCommand::ImportWizWiki { path, db, schema })
        }
        "placements" => {
            let mut path: Option<PathBuf> = None;
            let mut search: Option<String> = None;
            let mut i = 0;
            while i < rest.len() {
                match rest[i].as_str() {
                    "--search" => {
                        if search.is_some() {
                            return Err(String::from("duplicate --search argument"));
                        }
                        search = Some(take_val(rest, i, "--search")?.to_string());
                        i += 2;
                    }
                    other if other.starts_with("--") => {
                        return Err(format!(
                            "unexpected option '{other}' for --legacy-assets placements"
                        ));
                    }
                    pos => {
                        if path.is_some() {
                            return Err(format!(
                                "unexpected extra argument '{pos}' for --legacy-assets placements"
                            ));
                        }
                        path = Some(PathBuf::from(pos));
                        i += 1;
                    }
                }
            }
            let path = path.ok_or_else(|| {
                String::from(
                    "--legacy-assets placements requires <W101FindPlacements.json> [--search <TEXT>]",
                )
            })?;
            Ok(LegacyAssetCommand::Placements { path, search })
        }
        "routines" => {
            if rest.len() != 1 || rest[0].starts_with("--") {
                return Err(String::from(
                    "--legacy-assets routines requires <ROUTINES_DIR>",
                ));
            }
            Ok(LegacyAssetCommand::Routines {
                dir: PathBuf::from(&rest[0]),
            })
        }
        other => Err(format!(
            "unknown --legacy-assets subcommand '{other}' (expected anchors | rois | goals | wizwiki | import-wizwiki | placements | routines)"
        )),
    }
}

/// Executes a parsed [`LegacyAssetCommand`].
pub fn execute_legacy_asset_command(
    cmd: &LegacyAssetCommand,
    registry: &MasterRegistry,
) -> Result<Value, String> {
    match cmd {
        LegacyAssetCommand::Anchors { path, frame_size } => {
            let table = load_ui_anchors(path)?;
            let mut resolved = BTreeMap::new();
            if let Some((w, h)) = frame_size {
                for (name, entry) in &table.anchors {
                    resolved.insert(name.clone(), entry.resolve_to_frame(*w, *h)?);
                }
            }
            Ok(json!({
                "kind": "ui_anchors",
                "client_version": table.client_version,
                "aspect_ratio": table.aspect_ratio,
                "anchor_count": table.anchors.len(),
                "anchors": table.anchors,
                "resolved_frame_rois": if frame_size.is_some() { json!(resolved) } else { Value::Null },
            }))
        }
        LegacyAssetCommand::Rois { path, frame_size } => {
            let rois = load_legacy_hud_rois(path)?;
            let mut resolved = BTreeMap::new();
            if let Some((w, h)) = frame_size {
                for roi in &rois {
                    resolved.insert(roi.name.clone(), roi.resolve_to_frame(*w, *h)?);
                }
            }
            Ok(json!({
                "kind": "legacy_hud_rois",
                "roi_count": rois.len(),
                "rois": rois,
                "resolved_frame_rois": if frame_size.is_some() { json!(resolved) } else { Value::Null },
            }))
        }
        LegacyAssetCommand::Goals { path, search } => {
            let cards = load_w101_goal_cards(path)?;
            let total = cards.len();
            let filtered: Vec<&W101GoalCard> = match search.as_deref() {
                Some(q) if !q.trim().is_empty() => {
                    let needle = q.trim().to_ascii_lowercase();
                    cards
                        .iter()
                        .filter(|c| {
                            c.id.to_ascii_lowercase().contains(&needle)
                                || c.intent.to_ascii_lowercase().contains(&needle)
                                || c.title.to_ascii_lowercase().contains(&needle)
                                || c.description.to_ascii_lowercase().contains(&needle)
                        })
                        .collect()
                }
                _ => cards.iter().collect(),
            };
            Ok(json!({
                "kind": "w101_goal_cards",
                "total_cards": total,
                "matched_cards": filtered.len(),
                "cards": filtered,
            }))
        }
        LegacyAssetCommand::WizWiki { path, filter } => {
            let entries = load_wizwiki_companion(path)?;
            let total = entries.len();
            let with_cheats = entries.iter().filter(|e| !e.cheats.is_empty()).count();
            let matches = search_wizwiki(&entries, filter);
            Ok(json!({
                "kind": "wizwiki_companion",
                "total_entries": total,
                "entries_with_cheats": with_cheats,
                "returned": matches.len(),
                "entries": matches,
            }))
        }
        LegacyAssetCommand::ImportWizWiki { path, db, schema } => {
            if registry
                .resolve("platform.knowledge.compile-query")
                .is_none()
            {
                return Err(String::from(
                    "platform.knowledge.compile-query capability is not registered",
                ));
            }
            let summary = import_wizwiki_into_knowledge_db(path, db, schema.as_deref())?;
            serde_json::to_value(summary).map_err(|e| format!("serialize import summary: {e}"))
        }
        LegacyAssetCommand::Placements { path, search } => {
            let doc = load_w101_find_placements(path)?;
            let total = doc.quests.len();
            let filtered: Vec<&FindPlacementQuest> = match search.as_deref() {
                Some(q) if !q.trim().is_empty() => {
                    let needle = q.trim().to_ascii_lowercase();
                    doc.quests
                        .iter()
                        .filter(|quest| {
                            quest.title.to_ascii_lowercase().contains(&needle)
                                || quest.item.to_ascii_lowercase().contains(&needle)
                                || quest
                                    .aliases
                                    .iter()
                                    .any(|a| a.to_ascii_lowercase().contains(&needle))
                                || quest.areas.iter().any(|a| {
                                    a.name.to_ascii_lowercase().contains(&needle)
                                        || a.zone.to_ascii_lowercase().contains(&needle)
                                })
                        })
                        .collect()
                }
                _ => doc.quests.iter().collect(),
            };
            Ok(json!({
                "kind": "w101_find_placements",
                "schema_version": doc.schema_version,
                "total_quests": total,
                "matched_quests": filtered.len(),
                "quests": filtered,
            }))
        }
        LegacyAssetCommand::Routines { dir } => {
            let summaries = inspect_legacy_routines_dir(dir)?;
            let valid_count = summaries.iter().filter(|s| s.valid).count();
            Ok(json!({
                "kind": "legacy_routines",
                "total_files": summaries.len(),
                "valid_count": valid_count,
                "routines": summaries,
            }))
        }
    }
}

/// Loads and validates `Resources/W101FindPlacements.json`.
pub fn load_w101_find_placements(path: &Path) -> Result<W101FindPlacementsDoc, String> {
    let raw = read_bounded_non_symlink(path, MAX_CATALOG_BYTES)?;
    let doc: W101FindPlacementsDoc = serde_json::from_slice(&raw)
        .map_err(|e| format!("parse W101FindPlacements '{}': {e}", path.display()))?;
    if doc.quests.is_empty() {
        return Err(format!(
            "W101FindPlacements '{}' has no quests",
            path.display()
        ));
    }
    Ok(doc)
}

/// Loads and validates every non-symlink `.json` routine graph under `dir`.
pub fn inspect_legacy_routines_dir(dir: &Path) -> Result<Vec<LegacyRoutineSummary>, String> {
    let mut files = Vec::new();
    for entry in fs::read_dir(dir).map_err(|e| format!("read dir '{}': {e}", dir.display()))? {
        let entry = entry.map_err(|e| format!("dir entry: {e}"))?;
        let path = entry.path();
        let meta = fs::symlink_metadata(&path)
            .map_err(|e| format!("inspect '{}': {e}", path.display()))?;
        if meta.file_type().is_symlink() || !meta.is_file() {
            continue;
        }
        if path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("json"))
        {
            files.push(path);
        }
    }
    files.sort();
    if files.is_empty() {
        return Err(format!(
            "no routine JSON files found in '{}'",
            dir.display()
        ));
    }
    let mut summaries = Vec::with_capacity(files.len());
    for path in files {
        let file_name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_string();
        let raw = read_bounded_non_symlink(&path, MAX_CATALOG_BYTES)?;
        let text = String::from_utf8(raw)
            .map_err(|_| format!("routine '{file_name}' is not valid UTF-8"))?;
        match maelstrom_core::routine_graph::RoutineGraph::from_json(&text) {
            Ok(graph) => {
                let edge_count = graph.nodes.iter().map(|n| n.edges.len()).sum();
                let validation = graph.validate();
                summaries.push(LegacyRoutineSummary {
                    file: file_name,
                    id: graph.id,
                    game_id: graph.game_id,
                    start_node: graph.start_node,
                    node_count: graph.nodes.len(),
                    edge_count,
                    valid: validation.is_ok(),
                    error: validation.err().map(|e| e.to_string()),
                });
            }
            Err(err) => {
                summaries.push(LegacyRoutineSummary {
                    file: file_name,
                    id: String::new(),
                    game_id: String::new(),
                    start_node: String::new(),
                    node_count: 0,
                    edge_count: 0,
                    valid: false,
                    error: Some(err.to_string()),
                });
            }
        }
    }
    Ok(summaries)
}

/// Loads and validates `Resources/ui_anchors.v1.json`.
pub fn load_ui_anchors(path: &Path) -> Result<UiAnchorTable, String> {
    let raw = read_bounded_non_symlink(path, MAX_CATALOG_BYTES)?;
    let table: UiAnchorTable = serde_json::from_slice(&raw)
        .map_err(|e| format!("parse ui_anchors '{}': {e}", path.display()))?;
    if table.anchors.is_empty() {
        return Err(format!(
            "ui_anchors '{}' defines no anchors",
            path.display()
        ));
    }
    for (name, entry) in &table.anchors {
        if name.trim().is_empty() {
            return Err(String::from("ui_anchors contains an empty anchor key"));
        }
        entry.validate(name)?;
    }
    Ok(table)
}

/// Loads and validates `Resources/1280x720/rois.json`.
pub fn load_legacy_hud_rois(path: &Path) -> Result<Vec<LegacyHudRoi>, String> {
    let raw = read_bounded_non_symlink(path, MAX_CATALOG_BYTES)?;
    let rois: Vec<LegacyHudRoi> = serde_json::from_slice(&raw)
        .map_err(|e| format!("parse legacy ROIs '{}': {e}", path.display()))?;
    if rois.is_empty() {
        return Err(format!("legacy ROIs '{}' is empty", path.display()));
    }
    let mut seen = BTreeSet::new();
    for roi in &rois {
        if roi.name.trim().is_empty() {
            return Err(String::from("legacy ROI entry has empty name"));
        }
        if !seen.insert(roi.name.clone()) {
            return Err(format!("duplicate legacy ROI name '{}'", roi.name));
        }
        validate_normalized_rect([roi.x, roi.y, roi.width, roi.height], &roi.name)?;
    }
    Ok(rois)
}

/// Loads and validates `Resources/W101GoalCards.json`.
pub fn load_w101_goal_cards(path: &Path) -> Result<Vec<W101GoalCard>, String> {
    let raw = read_bounded_non_symlink(path, MAX_CATALOG_BYTES)?;
    let cards: Vec<W101GoalCard> = serde_json::from_slice(&raw)
        .map_err(|e| format!("parse W101GoalCards '{}': {e}", path.display()))?;
    if cards.is_empty() {
        return Err(format!("W101GoalCards '{}' is empty", path.display()));
    }
    let mut seen = BTreeSet::new();
    for card in &cards {
        if card.id.trim().is_empty()
            || card.intent.trim().is_empty()
            || card.title.trim().is_empty()
        {
            return Err(format!("invalid W101GoalCard entry: '{}'", card.id));
        }
        if !seen.insert(card.id.clone()) {
            return Err(format!("duplicate W101GoalCard id '{}'", card.id));
        }
    }
    Ok(cards)
}

/// Loads `Scripts/Data/WizWiki/wizwiki_companion.json` with bounded non-symlink I/O.
pub fn load_wizwiki_companion(path: &Path) -> Result<Vec<WizWikiCreature>, String> {
    let raw = read_bounded_non_symlink(path, MAX_WIZWIKI_BYTES)?;
    let entries: Vec<WizWikiCreature> = serde_json::from_slice(&raw)
        .map_err(|e| format!("parse wizwiki_companion '{}': {e}", path.display()))?;
    if entries.is_empty() {
        return Err(format!("wizwiki_companion '{}' is empty", path.display()));
    }
    Ok(entries)
}

/// Filters loaded [`WizWikiCreature`] records offline without network or client access.
pub fn search_wizwiki<'a>(
    entries: &'a [WizWikiCreature],
    filter: &WizWikiSearchFilter,
) -> Vec<&'a WizWikiCreature> {
    let needle = filter
        .query
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_ascii_lowercase);
    let school_lc = filter
        .school
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_ascii_lowercase);
    let limit = if filter.limit == 0 {
        DEFAULT_SEARCH_LIMIT
    } else {
        filter.limit.min(MAX_SEARCH_LIMIT)
    };

    entries
        .iter()
        .filter(|entry| {
            if filter.boss_only && !entry.creature_type.to_ascii_lowercase().contains("boss") {
                return false;
            }
            if filter.cheats_only && entry.cheats.is_empty() {
                return false;
            }
            if let Some(ref sc) = school_lc {
                if entry.school.trim().to_ascii_lowercase() != *sc {
                    return false;
                }
            }
            if let Some(ref q) = needle {
                let in_meta = entry.name.to_ascii_lowercase().contains(q)
                    || entry.zone.to_ascii_lowercase().contains(q)
                    || entry.description.to_ascii_lowercase().contains(q);
                let in_cheats = entry.cheats.iter().any(|c| {
                    c.text.to_ascii_lowercase().contains(q)
                        || c.sub_points
                            .iter()
                            .any(|sp| sp.to_ascii_lowercase().contains(q))
                });
                if !in_meta && !in_cheats {
                    return false;
                }
            }
            true
        })
        .take(limit)
        .collect()
}

/// Transactionally imports `wizwiki_companion.json` creature entities and boss cheat claims into
/// a `KnowledgeDb` SQLite database conforming to `research/game_knowledge_schema.sql`.
///
/// If `db_path` does not exist yet and `schema_path` is provided, the database is first compiled
/// cleanly via [`build_knowledge_db`]. All imported claims are marked `uncertainty = 'documented'`
/// and `authored_by = 'import'` with SHA-256 source provenance; they never grant execution
/// authority.
pub fn import_wizwiki_into_knowledge_db(
    wizwiki_path: &Path,
    db_path: &Path,
    schema_path: Option<&Path>,
) -> Result<WizWikiImportSummary, String> {
    let raw = read_bounded_non_symlink(wizwiki_path, MAX_WIZWIKI_BYTES)?;
    let source_sha256 = sha256_hex(&raw);
    let entries: Vec<WizWikiCreature> = serde_json::from_slice(&raw)
        .map_err(|e| format!("parse wizwiki_companion '{}': {e}", wizwiki_path.display()))?;
    if entries.is_empty() {
        return Err(format!(
            "wizwiki_companion '{}' has no entries",
            wizwiki_path.display()
        ));
    }

    if !db_path.exists() {
        let Some(schema) = schema_path else {
            return Err(format!(
                "database '{}' does not exist and no --schema was provided",
                db_path.display()
            ));
        };
        build_knowledge_db(db_path, schema)?;
    }

    let retrieved_on = derive_retrieved_date(&entries);
    let locator = wizwiki_path.display().to_string();

    let mut conn = Connection::open(db_path)
        .map_err(|e| format!("open knowledge db '{}': {e}", db_path.display()))?;
    conn.execute_batch("PRAGMA foreign_keys = ON;")
        .map_err(|e| format!("enable foreign_keys: {e}"))?;

    let tx = conn
        .transaction()
        .map_err(|e| format!("begin sqlite transaction: {e}"))?;

    tx.execute(
        "INSERT OR IGNORE INTO games(game_id, title, identity_note) VALUES (?1, ?2, ?3);",
        params![
            W101_GAME_ID,
            "Wizard101",
            "Imported from bundled legacy ProjectMaelstrom WizWiki companion catalog."
        ],
    )
    .map_err(|e| format!("insert game: {e}"))?;

    tx.execute(
        "INSERT OR IGNORE INTO domains(game_id, domain_id, title) VALUES (?1, ?2, ?3);",
        params![
            W101_GAME_ID,
            WIZWIKI_DOMAIN_ID,
            "Wizard101 Wiki Companion Creatures & Boss Cheats"
        ],
    )
    .map_err(|e| format!("insert domain: {e}"))?;

    tx.execute(
        "INSERT OR IGNORE INTO sources(source_id, kind, locator, identity_note) VALUES (?1, 'wiki', ?2, ?3);",
        params![
            WIZWIKI_SOURCE_ID,
            truncate_chars(&locator, 4096),
            "Bundled offline Wizard101 Central companion snapshot (read-only wiki reference; not live-qualified)."
        ],
    )
    .map_err(|e| format!("insert source: {e}"))?;

    tx.execute(
        "INSERT OR IGNORE INTO source_revisions(\
            source_revision_id, source_id, revision_no, previous_revision_id, title, publisher, \
            retrieved_on, retrieved_timezone, content_sha256, revision_note\
         ) VALUES (?1, ?2, 1, NULL, ?3, ?4, ?5, 'UTC', ?6, ?7);",
        params![
            WIZWIKI_SOURCE_REV_ID,
            WIZWIKI_SOURCE_ID,
            "WizWiki Companion Creature & Cheat Catalog",
            "Wizard101 Central (offline companion snapshot)",
            retrieved_on,
            source_sha256,
            "Bulk imported into KnowledgeDb by legacy_asset_catalog::import_wizwiki_into_knowledge_db."
        ],
    )
    .map_err(|e| format!("insert source_revision: {e}"))?;

    let mut entity_stmt = tx
        .prepare(
            "INSERT OR IGNORE INTO entities(entity_id, game_id, domain_id, kind, display_name, identity_note) \
             VALUES (?1, ?2, ?3, 'enemy', ?4, ?5);",
        )
        .map_err(|e| format!("prepare entity insert: {e}"))?;
    let mut series_stmt = tx
        .prepare(
            "INSERT OR IGNORE INTO claim_series(series_id, game_id, entity_id, relationship_id, predicate) \
             VALUES (?1, ?2, ?3, NULL, 'boss-cheat');",
        )
        .map_err(|e| format!("prepare claim_series insert: {e}"))?;
    let mut claim_stmt = tx
        .prepare(
            "INSERT OR IGNORE INTO claims(\
                claim_id, series_id, game_id, revision_no, supersedes_claim_id, disposition, \
                statement, value_kind, value_text, uncertainty, realm, \
                primary_source_revision_id, source_location, authored_by\
             ) VALUES (?1, ?2, ?3, 1, NULL, 'asserted', ?4, 'text', ?5, 'documented', 'live', ?6, ?7, 'import');",
        )
        .map_err(|e| format!("prepare claim insert: {e}"))?;

    let mut used_slugs = BTreeSet::<String>::new();
    let mut entities_imported = 0usize;
    let mut creatures_with_cheats = 0usize;
    let mut cheat_claims_imported = 0usize;

    for (idx, entry) in entries.iter().enumerate() {
        let display_name = truncate_chars(entry.name.trim(), 240);
        if display_name.is_empty() {
            continue;
        }
        let base_slug = slugify_ascii(&display_name);
        let slug = if used_slugs.insert(base_slug.clone()) {
            base_slug
        } else {
            let disambiguated = format!("{base_slug}-{idx}");
            used_slugs.insert(disambiguated.clone());
            disambiguated
        };
        let entity_id = format!("maelstrom.entity.w101.creature.{slug}");
        let identity_note = format!(
            "school={}; type={}; zone={}; health={}",
            entry.school.trim(),
            entry.creature_type.trim(),
            entry.zone.trim(),
            entry.health.trim()
        );
        entity_stmt
            .execute(params![
                entity_id,
                W101_GAME_ID,
                WIZWIKI_DOMAIN_ID,
                display_name,
                truncate_chars(&identity_note, 2000),
            ])
            .map_err(|e| format!("insert entity '{entity_id}': {e}"))?;
        entities_imported += 1;

        let mut had_cheat = false;
        for (cheat_idx, cheat) in entry.cheats.iter().enumerate() {
            let mut text = cheat.text.trim().to_string();
            if !cheat.sub_points.is_empty() {
                for sub in &cheat.sub_points {
                    let s = sub.trim();
                    if !s.is_empty() {
                        if !text.is_empty() {
                            text.push_str(" | ");
                        }
                        text.push_str(s);
                    }
                }
            }
            if text.is_empty() {
                continue;
            }
            let cheat_kind = if cheat.cheat_type.trim().is_empty() {
                "unknown"
            } else {
                cheat.cheat_type.trim()
            };
            let statement = truncate_chars(&format!("{display_name} [{cheat_kind}]: {text}"), 8000);
            let value_text = truncate_chars(&text, 8000);
            let series_id = format!("maelstrom.assertion.w101.{slug}.cheat.{cheat_idx}");
            let claim_id = format!("maelstrom.claim.w101.{slug}.cheat.{cheat_idx}.1");

            series_stmt
                .execute(params![series_id, W101_GAME_ID, entity_id])
                .map_err(|e| format!("insert claim_series '{series_id}': {e}"))?;
            claim_stmt
                .execute(params![
                    claim_id,
                    series_id,
                    W101_GAME_ID,
                    statement,
                    value_text,
                    WIZWIKI_SOURCE_REV_ID,
                    truncate_chars(entry.source_url.trim(), 2000),
                ])
                .map_err(|e| format!("insert claim '{claim_id}': {e}"))?;
            cheat_claims_imported += 1;
            had_cheat = true;
        }
        if had_cheat {
            creatures_with_cheats += 1;
        }
    }

    drop(entity_stmt);
    drop(series_stmt);
    drop(claim_stmt);
    tx.commit()
        .map_err(|e| format!("commit wizwiki import transaction: {e}"))?;

    let mut fk_stmt = conn
        .prepare("PRAGMA foreign_key_check;")
        .map_err(|e| format!("prepare foreign_key_check: {e}"))?;
    let fk_rows = fk_stmt
        .query_map([], |row| row.get::<_, String>(0))
        .map_err(|e| format!("run foreign_key_check: {e}"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("collect foreign_key_check: {e}"))?;
    drop(fk_stmt);
    if !fk_rows.is_empty() {
        return Err(format!(
            "foreign_key_check failed after WizWiki import ({} violation(s))",
            fk_rows.len()
        ));
    }

    let integrity: String = conn
        .query_row("PRAGMA integrity_check;", [], |row| row.get(0))
        .map_err(|e| format!("run integrity_check: {e}"))?;
    if integrity != "ok" {
        return Err(format!("integrity_check failed: {integrity}"));
    }

    Ok(WizWikiImportSummary {
        db_path: db_path.display().to_string(),
        entities_imported,
        creatures_with_cheats,
        cheat_claims_imported,
        source_sha256,
        retrieved_on,
        integrity,
    })
}

fn validate_normalized_rect(rect: [f64; 4], label: &str) -> Result<(), String> {
    let [x, y, w, h] = rect;
    if !x.is_finite()
        || !y.is_finite()
        || !w.is_finite()
        || !h.is_finite()
        || !(0.0..=1.0).contains(&x)
        || !(0.0..=1.0).contains(&y)
        || w <= 0.0
        || h <= 0.0
        || x + w > 1.0001
        || y + h > 1.0001
    {
        return Err(format!(
            "normalized rect for '{label}' [{x}, {y}, {w}, {h}] is out of 0..=1 bounds"
        ));
    }
    Ok(())
}

fn normalized_to_sensor_roi(
    rect: [f64; 4],
    frame_w: u32,
    frame_h: u32,
) -> Result<SensorRoiRect, String> {
    if frame_w == 0 || frame_h == 0 {
        return Err(String::from("frame dimensions must be non-zero"));
    }
    validate_normalized_rect(rect, "roi")?;
    let x = ((rect[0] * f64::from(frame_w)).round() as u32).min(frame_w.saturating_sub(1));
    let y = ((rect[1] * f64::from(frame_h)).round() as u32).min(frame_h.saturating_sub(1));
    let max_w = frame_w.saturating_sub(x).max(1);
    let max_h = frame_h.saturating_sub(y).max(1);
    let width = ((rect[2] * f64::from(frame_w)).round() as u32)
        .max(1)
        .min(max_w);
    let height = ((rect[3] * f64::from(frame_h)).round() as u32)
        .max(1)
        .min(max_h);
    Ok(SensorRoiRect {
        x,
        y,
        width,
        height,
    })
}

fn de_string_or_number<'de, D>(deserializer: D) -> Result<String, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let val = Option::<Value>::deserialize(deserializer)?;
    Ok(match val {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(s)) => s,
        Some(other) => other.to_string(),
    })
}

fn derive_retrieved_date(entries: &[WizWikiCreature]) -> String {
    let max_ts = entries
        .iter()
        .filter_map(|e| e.source_updated_at)
        .filter(|ts| ts.is_finite() && *ts > 0.0)
        .fold(0.0_f64, f64::max);
    if max_ts > 0.0 {
        if let Some(dt) = chrono::DateTime::<chrono::Utc>::from_timestamp(max_ts as i64, 0) {
            return dt.format("%Y-%m-%d").to_string();
        }
    }
    String::from(FALLBACK_RETRIEVED_ON)
}

fn slugify_ascii(input: &str) -> String {
    let mut out = String::with_capacity(input.len().min(64));
    let mut prev_dash = false;
    for ch in input.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if !prev_dash && !out.is_empty() {
            out.push('-');
            prev_dash = true;
        }
        if out.len() >= 64 {
            break;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    if out.is_empty() {
        String::from("entry")
    } else {
        out
    }
}

fn truncate_chars(text: &str, max_chars: usize) -> String {
    text.chars().take(max_chars).collect()
}

fn parse_frame_size(text: &str) -> Result<(u32, u32), String> {
    let lower = text.trim().to_ascii_lowercase();
    let Some((w_str, h_str)) = lower.split_once('x') else {
        return Err(format!("--frame '{text}' must be formatted as WxH"));
    };
    let w: u32 = w_str
        .parse()
        .map_err(|_| format!("invalid frame width in '{text}'"))?;
    let h: u32 = h_str
        .parse()
        .map_err(|_| format!("invalid frame height in '{text}'"))?;
    if w == 0 || h == 0 {
        return Err(String::from("--frame dimensions must be positive"));
    }
    Ok((w, h))
}

fn take_val<'a>(args: &'a [String], idx: usize, flag: &str) -> Result<&'a str, String> {
    args.get(idx + 1)
        .map(String::as_str)
        .ok_or_else(|| format!("{flag} requires a value"))
}

fn read_bounded_non_symlink(path: &Path, max_bytes: u64) -> Result<Vec<u8>, String> {
    let meta = fs::symlink_metadata(path)
        .map_err(|e| format!("cannot inspect '{}': {e}", path.display()))?;
    if meta.file_type().is_symlink() {
        return Err(format!("refusing symlink '{}'", path.display()));
    }
    if !meta.is_file() {
        return Err(format!("'{}' is not a regular file", path.display()));
    }
    if meta.len() > max_bytes {
        return Err(format!(
            "'{}' exceeds maximum size of {max_bytes} bytes",
            path.display()
        ));
    }
    let file = File::open(path).map_err(|e| format!("open '{}': {e}", path.display()))?;
    let mut buf = Vec::new();
    file.take(max_bytes.saturating_add(1))
        .read_to_end(&mut buf)
        .map_err(|e| format!("read '{}': {e}", path.display()))?;
    if buf.len() as u64 > max_bytes {
        return Err(format!(
            "'{}' exceeds maximum size of {max_bytes} bytes",
            path.display()
        ));
    }
    Ok(buf)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data_server::MaelstromDataServer;
    use crate::knowledge_db::{query_knowledge_db, KnowledgeQueryRequest};

    fn repo_root() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("crates")
            .parent()
            .expect("repo")
            .to_path_buf()
    }

    #[test]
    fn loads_real_project_maelstrom_anchors_rois_and_goal_cards() {
        let pm_res = repo_root()
            .join("ProjectMaelstrom")
            .join("ProjectMaelstrom")
            .join("Resources");

        let anchors = load_ui_anchors(&pm_res.join("ui_anchors.v1.json")).expect("ui_anchors");
        assert_eq!(anchors.aspect_ratio, "16:9");
        let bazaar_table = anchors
            .anchors
            .get("bazaar_item_table")
            .expect("bazaar_item_table");
        assert_eq!(bazaar_table.row_count, Some(10));
        let px = bazaar_table
            .resolve_to_frame(1280, 720)
            .expect("resolve table");
        assert_eq!(px.x, 333);
        assert_eq!(px.width, 538);

        let rois =
            load_legacy_hud_rois(&pm_res.join("1280x720").join("rois.json")).expect("hud rois");
        assert_eq!(rois.len(), 5);
        assert_eq!(rois[0].name, "health");
        assert_eq!(rois[0].resolve_to_frame(1280, 720).expect("px").x, 26);

        let goals = load_w101_goal_cards(&pm_res.join("W101GoalCards.json")).expect("goal cards");
        assert_eq!(goals.len(), 19);
        assert!(goals.iter().any(|g| g.id == "w101.goal.boss-cheat"));

        let placements =
            load_w101_find_placements(&pm_res.join("W101FindPlacements.json")).expect("placements");
        assert_eq!(placements.schema_version, 1);
        assert_eq!(placements.quests[0].title, "Iron Butterflies");
        assert!(!placements.quests[0].areas.is_empty());

        let routines = inspect_legacy_routines_dir(&pm_res.join("Routines")).expect("routines dir");
        assert_eq!(routines.len(), 11);
        assert!(routines.iter().all(|r| r.valid), "{routines:?}");
    }

    #[test]
    fn searches_and_imports_wizwiki_companion_into_knowledge_db() {
        let root = repo_root();
        let schema = root.join("research").join("game_knowledge_schema.sql");
        let tmp = tempfile::tempdir().expect("tempdir");

        // Self-contained fixture matching the exact WizWiki companion schema (including string and
        // numeric Health, duplicate display-name slug disambiguation, and structured sub_points).
        let fixture_path = tmp.path().join("wizwiki_fixture.json");
        let fixture_json = json!([
            {
                "Name": "Aberrant Paradox (Challenge)",
                "Zone": "Karamelle > Karamelle City > Cavity Chamber (Challenge)",
                "School": "Shadow",
                "Type": "Boss",
                "Source": "wizard101-companion",
                "Health": "13,655",
                "SourceUrl": "https://wiki.wizard101central.com/wiki/Creature:Aberrant_Paradox_(Challenge)",
                "Description": "Final boss of Karamelle storyline.",
                "SourceUpdatedAt": 1774088695.75,
                "Cheats": [
                    {
                        "text": "[Late] If a Wizard joins late, casts Power Nova for max Health.",
                        "type": "start_of_battle",
                        "sub_points": ["Ignores all Resist and Wards."]
                    },
                    {
                        "text": "[Heal] Respawns with 5,775 Health if minions remain.",
                        "type": "conditional",
                        "sub_points": []
                    }
                ]
            },
            {
                "Name": "Aberrant Paradox (Challenge)",
                "Zone": "Karamelle > Rematch",
                "School": "Shadow",
                "Type": "Boss",
                "Source": "wizard101-companion",
                "Health": 14000,
                "SourceUrl": "https://wiki.wizard101central.com/wiki/Creature:Aberrant_Paradox_Rematch",
                "Description": "Duplicate slug disambiguation check.",
                "Cheats": []
            },
            {
                "Name": "Lost Soul",
                "Zone": "Wizard City > Unicorn Way",
                "School": "Death",
                "Type": "Mob",
                "Health": "55",
                "Cheats": []
            }
        ]);
        fs::write(
            &fixture_path,
            serde_json::to_string_pretty(&fixture_json).expect("encode fixture"),
        )
        .expect("write fixture");

        let server = MaelstromDataServer::default();
        let search_res = run(
            &[
                String::from("--legacy-assets"),
                String::from("wizwiki"),
                fixture_path.display().to_string(),
                String::from("--search"),
                String::from("Aberrant Paradox"),
                String::from("--school"),
                String::from("Shadow"),
                String::from("--boss-only"),
                String::from("--cheats-only"),
            ],
            server.categorized.modules(),
        )
        .expect("handled")
        .expect("wizwiki search ok");
        assert_eq!(search_res["total_entries"], 3);
        assert_eq!(search_res["entries_with_cheats"], 1);
        assert_eq!(search_res["returned"], 1);

        let db_path = tmp.path().join("w101_wizwiki.db");
        let import_val = run(
            &[
                String::from("--legacy-assets"),
                String::from("import-wizwiki"),
                fixture_path.display().to_string(),
                String::from("--db"),
                db_path.display().to_string(),
                String::from("--schema"),
                schema.display().to_string(),
            ],
            server.categorized.modules(),
        )
        .expect("handled")
        .expect("wizwiki import ok");
        assert_eq!(import_val["integrity"], "ok");
        assert_eq!(import_val["entities_imported"], 3);
        assert_eq!(import_val["creatures_with_cheats"], 1);
        assert_eq!(import_val["cheat_claims_imported"], 2);

        // Query back through canonical KnowledgeDb reader (`knowledge_db::query_knowledge_db`).
        let queried = query_knowledge_db(
            &db_path,
            &KnowledgeQueryRequest {
                command: String::from("search"),
                kind: None,
                uncertainty: Some(String::from("documented")),
                text: Some(String::from("Power Nova")),
                entity_id: None,
                limit: 10,
            },
        )
        .expect("query imported db");
        assert_eq!(queried.count, 1, "expected Power Nova boss cheat claim");

        // When the untracked local WizWiki snapshot is present in a working checkout, also verify
        // that it parses and imports cleanly end-to-end.
        let local_wizwiki = root
            .join("ProjectMaelstrom")
            .join("ProjectMaelstrom")
            .join("Scripts")
            .join("Data")
            .join("WizWiki")
            .join("wizwiki_companion.json");
        if local_wizwiki.is_file() {
            let full_db = tmp.path().join("w101_wizwiki_full.db");
            let summary = import_wizwiki_into_knowledge_db(&local_wizwiki, &full_db, Some(&schema))
                .expect("import full local wizwiki snapshot");
            assert_eq!(summary.integrity, "ok");
            assert!(summary.entities_imported > 100);
            assert!(summary.cheat_claims_imported > 100);
        }
    }

    #[test]
    fn cli_parser_rejects_bad_flags_and_withdrawn_capabilities() {
        assert!(parse_legacy_asset_args(&[
            String::from("extra"),
            String::from("--legacy-assets"),
            String::from("goals"),
            String::from("g.json"),
        ])
        .is_err());
        assert!(parse_legacy_asset_args(&[
            String::from("--legacy-assets"),
            String::from("anchors"),
            String::from("a.json"),
            String::from("--bogus"),
        ])
        .is_err());
        assert!(parse_legacy_asset_args(&[
            String::from("--legacy-assets"),
            String::from("wizwiki"),
            String::from("w.json"),
            String::from("--limit"),
            String::from("0"),
        ])
        .is_err());

        let empty_registry = MasterRegistry::default();
        let res = run(
            &[
                String::from("--legacy-assets"),
                String::from("goals"),
                String::from("missing.json"),
            ],
            &empty_registry,
        )
        .expect("handled");
        assert!(res.is_err());
    }
}
