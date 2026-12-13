//! `skeleton_ladder`: the decide step of the main loop, as ladder rungs over soft-path tags.
//!
//! Owns a rung program written against skeleton tag names (`<path>#<label>`, see
//! [`crate::native_lexicon::skeleton_tag_name`]) and the `sys.*` / `nav.*` tags, and turns
//! energized `card.*` coils into [`CardRequest`]s whose parameters are filled in from tags.
//! The program names no game: any pack that mounts the same labels on the same paths drives
//! it, so decisions live in Maelstrom and packs stay data (`docs/PACK_SKELETON_MAP.md` §6,
//! `PROP-LOOP-INTENT-ACT-01`). Executing a request (the card, the actuator, the lease) is
//! the caller's job; this module sends nothing.
//!
//! Fails closed:
//! - Coils may write only program-owned tags. A program that writes a skeleton tag or a
//!   `sys.*` / `nav.*` input is rejected at load, so a decision can never forge an observation.
//! - A card whose fill-in tag is absent this scan is withheld (reported, not requested), so a
//!   card never runs on a missing or stale reading.
//! - Absent skeleton tags satisfy no Compare / XIO contact (`tag_db::is_vital_tag`).

use crate::data_service::ModuleRegistry;

/// Data-service registration for this module.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[crate::data_service::CallSpec {
        capability: "core.plc.skeleton-ladder",
        inputs: &["tag-table", "rung-program"],
        outputs: &["card-requests"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

use crate::ladder_logic::{scan_cycle_3_phase, LadderCoil, LadderRung};
use crate::native_lexicon::is_skeleton_tag_name;
use crate::tag_db::TagDatabase;

/// Coil tags with this prefix request a card when energized.
pub const CARD_COIL_PREFIX: &str = "card.";

/// Upper bound on rungs per program, so one scan stays a small fixed cost inside the tick
/// budget (a scan is O(rungs × contacts); 256 is far above any hand-written program).
pub const MAX_RUNGS: usize = 256;

/// Where a card parameter's value comes from.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum FillIn {
    /// The value of a tag this scan (a skeleton tag, `sys.*`, or a program tag).
    Tag { tag: String },
    /// A fixed value written in the program.
    Const { value: f64 },
}

/// Binds a `card.*` coil to a game-neutral card and its parameter fill-ins.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CardCoil {
    /// Coil tag a rung energizes (must start with [`CARD_COIL_PREFIX`]).
    pub coil_tag: String,
    /// Game-neutral card the executor runs.
    pub card_id: String,
    /// Parameter name to value source.
    #[serde(default)]
    pub fill_ins: BTreeMap<String, FillIn>,
}

/// A card the ladder asks for this scan, with its parameters filled in.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CardRequest {
    /// Card to run.
    pub card_id: String,
    /// Coil that asked for it.
    pub coil_tag: String,
    /// Filled-in parameters.
    pub params: BTreeMap<String, f64>,
}

/// A card whose coil was energized but which is withheld because fill-in tags were absent.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WithheldCard {
    /// Card that would have run.
    pub card_id: String,
    /// Fill-in tags that had no value this scan.
    pub missing: Vec<String>,
}

/// Outcome of one scan.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ScanReport {
    /// Cards to run, in program order.
    pub requests: Vec<CardRequest>,
    /// Energized cards held back for missing data.
    pub withheld: Vec<WithheldCard>,
    /// Indices of rungs whose contacts all closed.
    pub energized_rungs: Vec<usize>,
}

/// A rung program plus its card bindings and the program-owned tags (latches, timers) that
/// persist between scans.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SkeletonLadderProgram {
    /// Stable program identifier.
    pub program_id: String,
    /// Rungs, scanned in order against one frozen input image.
    pub rungs: Vec<LadderRung>,
    /// `card.*` coil bindings.
    #[serde(default)]
    pub card_coils: Vec<CardCoil>,
    /// Program-owned tags carried between scans (latches, `TON` accumulators).
    #[serde(skip)]
    memory: BTreeMap<String, f64>,
}

/// True for tags a program may never write: observations and system inputs.
fn is_input_tag(tag: &str) -> bool {
    is_skeleton_tag_name(tag) || tag.starts_with("sys.") || tag.starts_with("nav.")
}

impl SkeletonLadderProgram {
    /// Parses and validates a program.
    pub fn from_json(raw: &str) -> Result<Self, String> {
        let program: Self =
            serde_json::from_str(raw).map_err(|e| format!("skeleton ladder program: {e}"))?;
        program.validate()?;
        Ok(program)
    }

    /// Checks the program's bounds and that it writes only program-owned tags.
    pub fn validate(&self) -> Result<(), String> {
        if self.program_id.trim().is_empty() {
            return Err("program_id must not be empty".into());
        }
        if self.rungs.len() > MAX_RUNGS {
            return Err(format!("{} rungs exceeds {MAX_RUNGS}", self.rungs.len()));
        }
        let mut written = Vec::new();
        for rung in &self.rungs {
            for coil in &rung.coils {
                let tag = match coil {
                    LadderCoil::Ote { tag } | LadderCoil::Otl { tag } | LadderCoil::Otu { tag } => {
                        tag
                    }
                    LadderCoil::Ton { timer_tag, .. } => timer_tag,
                    LadderCoil::Ctu { counter_tag, .. } | LadderCoil::Res { counter_tag } => {
                        counter_tag
                    }
                };
                if tag.trim().is_empty() || is_input_tag(tag) {
                    return Err(format!(
                        "rung {} writes '{tag}': coils may write only program tags",
                        rung.rung_index
                    ));
                }
                written.push(tag.as_str());
            }
        }
        let mut seen = Vec::new();
        for coil in &self.card_coils {
            if !coil.coil_tag.starts_with(CARD_COIL_PREFIX) {
                return Err(format!(
                    "card coil '{}' must start with '{CARD_COIL_PREFIX}'",
                    coil.coil_tag
                ));
            }
            if seen.contains(&coil.coil_tag.as_str()) {
                return Err(format!("card coil '{}' bound twice", coil.coil_tag));
            }
            seen.push(coil.coil_tag.as_str());
            if !written.contains(&coil.coil_tag.as_str()) {
                return Err(format!(
                    "card coil '{}' is written by no rung",
                    coil.coil_tag
                ));
            }
            if coil.card_id.trim().is_empty() {
                return Err(format!("card coil '{}' names no card", coil.coil_tag));
            }
            for (name, fill) in &coil.fill_ins {
                match fill {
                    FillIn::Tag { tag } if tag.trim().is_empty() => {
                        return Err(format!("fill-in '{name}' names no tag"));
                    }
                    FillIn::Const { value } if !value.is_finite() => {
                        return Err(format!("fill-in '{name}' is not finite"));
                    }
                    _ => {}
                }
            }
        }
        Ok(())
    }

    /// Program-owned tags as of the last scan.
    pub fn memory(&self) -> &BTreeMap<String, f64> {
        &self.memory
    }

    /// Clears latches and timers (after a hard stop, takeover or pack switch).
    pub fn reset(&mut self) {
        self.memory.clear();
    }

    /// One scan: freezes `tags` plus the program's memory as the input image, evaluates every
    /// rung, flushes outputs into memory, then turns each energized card coil into a request.
    /// An `OTE` card coil requests its card on every scan it stays energized; deciding how a
    /// repeated request maps onto a held action is the executor's job.
    pub fn scan(&mut self, tags: &TagDatabase, delta_time_ms: f64) -> ScanReport {
        let mut image = tags.raw_tags().clone();
        for (k, v) in &self.memory {
            image.insert(k.clone(), *v);
        }
        let results = scan_cycle_3_phase(&self.rungs, &image, &mut self.memory, delta_time_ms);
        let mut report = ScanReport {
            energized_rungs: results
                .iter()
                .filter(|r| r.energized)
                .map(|r| r.rung_index)
                .collect(),
            ..ScanReport::default()
        };
        for coil in &self.card_coils {
            if self.memory.get(&coil.coil_tag).copied().unwrap_or(0.0) <= 0.5 {
                continue;
            }
            let mut params = BTreeMap::new();
            let mut missing = Vec::new();
            for (name, fill) in &coil.fill_ins {
                match fill {
                    FillIn::Const { value } => {
                        params.insert(name.clone(), *value);
                    }
                    FillIn::Tag { tag } => match image.get(tag) {
                        Some(v) if v.is_finite() => {
                            params.insert(name.clone(), *v);
                        }
                        _ => missing.push(tag.to_string()),
                    },
                }
            }
            if missing.is_empty() {
                report.requests.push(CardRequest {
                    card_id: coil.card_id.clone(),
                    coil_tag: coil.coil_tag.clone(),
                    params,
                });
            } else {
                report.withheld.push(WithheldCard {
                    card_id: coil.card_id.clone(),
                    missing,
                });
            }
        }
        report
    }
}
