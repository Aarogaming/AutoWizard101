#![forbid(unsafe_code)]
//! `ladder_logic`: Game-neutral PLC Ladder Logic (`IEC 61131-3`), 3-Phase Scan Cycle
//! (`InputImage → Logic → OutputImage`), and SFC Action Qualifiers (`N`, `P`, `L`, `D`, `S`, `R`).
//!
//! Lifted out of `maelstrom-w101` so `crates/maelstrom-ide/src/ladder_logic_inspector.rs`
//! and every game workspace share the same deterministic PLC engine.

use crate::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[crate::data_service::CallSpec {
        capability: "core.plc.ladder-scan",
        inputs: &["input-image", "rungs"],
        outputs: &["output-image"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

/// Numerical comparison operator for ladder logic contacts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CompareOp {
    Equal,
    NotEqual,
    Greater,
    GreaterEqual,
    Less,
    LessEqual,
}

impl CompareOp {
    pub fn evaluate(&self, a: f64, b: f64) -> bool {
        match self {
            Self::Equal => (a - b).abs() < f64::EPSILON,
            Self::NotEqual => (a - b).abs() >= f64::EPSILON,
            Self::Greater => a > b,
            Self::GreaterEqual => a >= b,
            Self::Less => a < b,
            Self::LessEqual => a <= b,
        }
    }

    /// The operator as written in a rung listing (`<=`).
    #[must_use]
    pub const fn symbol(self) -> &'static str {
        match self {
            Self::Equal => "==",
            Self::NotEqual => "!=",
            Self::Greater => ">",
            Self::GreaterEqual => ">=",
            Self::Less => "<",
            Self::LessEqual => "<=",
        }
    }
}

/// SFC (`IEC 61131-3`) Action Qualifier governing how a card/coil executes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SfcActionQualifier {
    /// Non-stored: active only while step is active.
    N,
    /// Pulse (rising edge): fires once on step entry.
    P,
    /// Time-limited: active for at most `max_ms`.
    L { max_ms: u64 },
    /// Time-delayed: waits `delay_ms` before firing (debounce).
    D { delay_ms: u64 },
    /// Set (latch) state across steps until Reset.
    S,
    /// Reset latched state.
    R,
}

/// Input contact instruction for Studio 5000-style ladder logic rungs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum LadderContact {
    /// Examine If Closed `-[ ]-` (Normally Open): passes continuity if tag evaluates to > 0.5.
    Xic { tag: String },
    /// Examine If Open `-[/] -` (Normally Closed): passes continuity if tag evaluates to <= 0.5.
    Xio { tag: String },
    /// Comparison Contact `-[CMP A op B]-`: compares a named tag against a scalar threshold.
    Compare {
        tag: String,
        op: CompareOp,
        threshold: f64,
    },
    /// Two-tag Comparison `-[CMP A op B]-`: compares a tag against another tag, such as a
    /// live reading against a pack policy threshold (`/policy/<domain>#<key>`). Passes only
    /// when both tags are present: a missing reading or a missing threshold never fires.
    CompareTags {
        tag: String,
        op: CompareOp,
        other: String,
    },
}

impl LadderContact {
    /// Evaluates continuity through this contact given an immutable input-image snapshot.
    pub fn evaluate(&self, tags: &BTreeMap<String, f64>) -> bool {
        match self {
            Self::Xic { tag } => tags.get(tag).copied().unwrap_or(0.0) > 0.5,
            Self::Xio { tag } => match tags.get(tag) {
                Some(val) => *val <= 0.5,
                // As below: an unobserved vital satisfies no contact.
                None => !crate::tag_db::is_vital_tag(tag),
            },
            Self::Compare { tag, op, threshold } => match tags.get(tag) {
                Some(val) => op.evaluate(*val, *threshold),
                // An unobserved vital is not zero: neither a low nor a high rung may fire on it.
                None if crate::tag_db::is_vital_tag(tag) => false,
                None => op.evaluate(0.0, *threshold),
            },
            Self::CompareTags { tag, op, other } => match (tags.get(tag), tags.get(other)) {
                (Some(a), Some(b)) => op.evaluate(*a, *b),
                _ => false,
            },
        }
    }
}

/// Output coil instruction for Studio 5000-style ladder logic rungs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum LadderCoil {
    /// Output Energize `-( )-`: set tag to 1.0 when rung is energized, 0.0 when de-energized.
    Ote { tag: String },
    /// Output Latch `-(L)-`: set tag to 1.0 when rung is energized; stays 1.0 when de-energized.
    Otl { tag: String },
    /// Output Unlatch `-(U)-`: set tag to 0.0 when rung is energized.
    Otu { tag: String },
    /// Timer On-Delay `-[TON]-`: accumulates elapsed time up to preset.
    Ton {
        timer_tag: String,
        preset_ms: f64,
        accumulated_ms: f64,
    },
    /// Count Up `-[CTU]-`: adds 1 to `<counter>.ACC` on each scan where the rung goes from
    /// de-energized to energized (a rising edge, remembered in `<counter>.CU`), and sets
    /// `<counter>.DN` once `.ACC >= preset`. A rung that stays energized counts once.
    Ctu { counter_tag: String, preset: f64 },
    /// Reset `-(RES)-`: zeroes `<counter>.ACC` and `<counter>.DN` while the rung is energized.
    /// Rungs flush in program order, so a reset placed after a count wins in the same scan.
    Res { counter_tag: String },
}

/// Evaluation result of a single ladder rung execution.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RungEvaluationResult {
    pub rung_index: usize,
    pub energized: bool,
    pub updated_tags: BTreeMap<String, f64>,
}

/// A single rung in the Studio 5000-style card back ladder logic.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LadderRung {
    pub rung_index: usize,
    pub comment: String,
    pub contacts: Vec<LadderContact>,
    pub coils: Vec<LadderCoil>,
}

impl LadderRung {
    pub fn new(rung_index: usize, comment: impl Into<String>) -> Self {
        Self {
            rung_index,
            comment: comment.into(),
            contacts: Vec::new(),
            coils: Vec::new(),
        }
    }

    pub fn with_contact(mut self, contact: LadderContact) -> Self {
        self.contacts.push(contact);
        self
    }

    pub fn with_coil(mut self, coil: LadderCoil) -> Self {
        self.coils.push(coil);
        self
    }

    /// Evaluates rung continuity from the left power rail and computes output coil updates.
    pub fn evaluate(
        &self,
        tags: &BTreeMap<String, f64>,
        delta_time_ms: f64,
    ) -> RungEvaluationResult {
        let energized = self.contacts.iter().all(|c| c.evaluate(tags));
        let mut updated_tags = BTreeMap::new();

        for coil in &self.coils {
            match coil {
                LadderCoil::Ote { tag } => {
                    updated_tags.insert(tag.clone(), if energized { 1.0 } else { 0.0 });
                }
                LadderCoil::Otl { tag } => {
                    if energized {
                        updated_tags.insert(tag.clone(), 1.0);
                    }
                }
                LadderCoil::Otu { tag } => {
                    if energized {
                        updated_tags.insert(tag.clone(), 0.0);
                    }
                }
                LadderCoil::Ton {
                    timer_tag,
                    preset_ms,
                    accumulated_ms,
                } => {
                    let mut accum = tags
                        .get(&format!("{timer_tag}.ACC"))
                        .copied()
                        .unwrap_or(*accumulated_ms);
                    if energized {
                        accum += delta_time_ms;
                        if accum > *preset_ms {
                            accum = *preset_ms;
                        }
                    } else {
                        accum = 0.0;
                    }
                    let done = if accum >= *preset_ms { 1.0 } else { 0.0 };
                    updated_tags.insert(format!("{timer_tag}.ACC"), accum);
                    updated_tags.insert(format!("{timer_tag}.DN"), done);
                }
                LadderCoil::Ctu {
                    counter_tag,
                    preset,
                } => {
                    let was = tags
                        .get(&format!("{counter_tag}.CU"))
                        .is_some_and(|v| *v > 0.5);
                    let mut acc = tags
                        .get(&format!("{counter_tag}.ACC"))
                        .copied()
                        .filter(|v| v.is_finite())
                        .unwrap_or(0.0);
                    if energized && !was {
                        acc += 1.0;
                    }
                    let done = if acc >= *preset { 1.0 } else { 0.0 };
                    updated_tags.insert(
                        format!("{counter_tag}.CU"),
                        if energized { 1.0 } else { 0.0 },
                    );
                    updated_tags.insert(format!("{counter_tag}.ACC"), acc);
                    updated_tags.insert(format!("{counter_tag}.DN"), done);
                }
                LadderCoil::Res { counter_tag } => {
                    if energized {
                        updated_tags.insert(format!("{counter_tag}.ACC"), 0.0);
                        updated_tags.insert(format!("{counter_tag}.DN"), 0.0);
                    }
                }
            }
        }

        RungEvaluationResult {
            rung_index: self.rung_index,
            energized,
            updated_tags,
        }
    }
}

/// Strict `IEC 61131-3` 3-Phase Scan Cycle (`InputImage → Logic → Atomic OutputImage Flush`):
/// all rungs read strictly from the frozen `input_image` snapshot, then commit into `output_tags`.
pub fn scan_cycle_3_phase(
    rungs: &[LadderRung],
    input_image: &BTreeMap<String, f64>,
    output_tags: &mut BTreeMap<String, f64>,
    delta_time_ms: f64,
) -> Vec<RungEvaluationResult> {
    let mut results = Vec::with_capacity(rungs.len());
    let mut staged_outputs = BTreeMap::new();
    for rung in rungs {
        let res = rung.evaluate(input_image, delta_time_ms);
        for (k, v) in &res.updated_tags {
            staged_outputs.insert(k.clone(), *v);
        }
        results.push(res);
    }
    for (k, v) in staged_outputs {
        output_tags.insert(k, v);
    }
    results
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unobserved_vital_does_not_close_an_xio_contact() {
        let tags = BTreeMap::new();
        for tag in [
            crate::tag_db::TAG_SYS_HEALTH_PCT,
            crate::tag_db::TAG_SYS_MANA_PCT,
        ] {
            assert!(!LadderContact::Xio { tag: tag.into() }.evaluate(&tags));
        }
        // Other absent flags keep the normally-closed PLC reading.
        assert!(LadderContact::Xio { tag: "FLAG".into() }.evaluate(&tags));
    }

    #[test]
    fn three_phase_scan_reads_frozen_input_image_before_flushing_outputs() {
        let r0 = LadderRung::new(0, "Set latch").with_coil(LadderCoil::Otl {
            tag: "CMD.READY".into(),
        });
        let r1 = LadderRung::new(1, "Depends on frozen input")
            .with_contact(LadderContact::Xic {
                tag: "CMD.READY".into(),
            })
            .with_coil(LadderCoil::Ote {
                tag: "OUT.FIRE".into(),
            });

        let input_image = BTreeMap::new();
        let mut output_tags = BTreeMap::new();
        let results = scan_cycle_3_phase(&[r0, r1], &input_image, &mut output_tags, 16.0);
        assert!(results[0].energized);
        // Rung 1 saw frozen input_image (CMD.READY == 0) rather than mid-tick mutation
        assert!(!results[1].energized);
        assert_eq!(output_tags.get("CMD.READY"), Some(&1.0));
        assert_eq!(output_tags.get("OUT.FIRE"), Some(&0.0));
    }
}
