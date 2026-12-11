#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! `reader_scorecard`: grades text/number readers (WinRT OCR, a learned pixel font, a model)
//! against a trusted value of the same fact read from the same captured frame, and turns the
//! grades into per-reader, per-fact trust plus harvested training labels.
//!
//! Why: OCR trust has been set by hand from a few live misreads (`position_hud`: WinRT read
//! Bedrock's slashed 0 as `a`/`8` and 108 as 18, so the learned font was made to win). Where a
//! trusted source exists for a fact (a reviewed UI-tree or memory read, an owner-confirmed
//! label) every frame it covers is a free, exact label. Scoring readers against it lets a
//! reader earn trust per fact from evidence, and the pairs train the reader (a font learner,
//! a model) for frames where the trusted source is absent (foreground-only detents).
//!
//! Rules (fail closed):
//! - A read is graded only against a truth for the same fact on the same `frame_seq`: joined
//!   on capture, never on arrival time.
//! - A wrong read is worse than no read. Trust is the Wilson 95 % lower bound of
//!   `exact / (exact + wrong)` (precision); missing reads lower coverage, not precision.
//! - `Trusted` needs `min_samples` attempted reads and a lower bound at or above
//!   `min_precision_lower`; `Untrusted` when even the upper bound is below it.
//!
//! Arithmetic only: no clock, no I/O. Pixels stay with the caller; labels carry the crop rect.

use alloc::collections::{BTreeMap, VecDeque};
use alloc::string::String;
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

use crate::data_service::{CallSpec, DataTopic, ModuleRegistry};

/// Module registry entry stacked into [`crate::module_registries::STACK`].
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[CallSpec {
        capability: "core.sense.reader-scorecard",
        inputs: &["trusted-fact-value", "reader-reads"],
        outputs: &["reader-trust", "training-labels"],
        subscribes: &[],
        publishes: &[DataTopic::Context],
    }],
    calls: &[],
};

/// z for a two-sided 95 % interval.
const Z95: f64 = 1.96;
/// Labels kept for training before the oldest are dropped: enough for a font or a small
/// head to learn from, bounded so a long session cannot grow memory without limit.
pub const MAX_LABELS: usize = 4096;

/// A trusted value of one fact on one captured frame.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TruthStamp {
    /// Fact identifier, e.g. `hud.position` or `vitals.health`.
    pub fact_id: String,
    /// Capture sequence of the frame the truth describes.
    pub frame_seq: u64,
    /// The exact text the screen shows for this fact (normalized by the caller).
    pub value: String,
    /// Where the truth came from, e.g. `uitree`, `memory`, `owner-label`.
    pub source: String,
    /// Frame-pixel rect `[x, y, w, h]` of the text, when known; carried into labels.
    pub rect: Option<[u32; 4]>,
}

/// One reader's output for one fact on one frame.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReaderRead {
    /// Reader identifier, e.g. `winrt.tiled`, `font.position`.
    pub reader_id: String,
    /// Fact identifier.
    pub fact_id: String,
    /// Capture sequence of the frame the reader read.
    pub frame_seq: u64,
    /// The reader's text, normalized like the truth; `None` when it read nothing.
    pub value: Option<String>,
}

/// One read graded against the truth.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReadGrade {
    /// Matched exactly.
    Exact,
    /// Read something else; `edits` is the character edit distance to the truth.
    Wrong {
        /// Levenshtein distance in characters.
        edits: u32,
    },
    /// Read nothing.
    NoRead,
}

/// Running tally for one reader on one fact.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReaderTally {
    /// Exact reads.
    pub exact: u64,
    /// Wrong reads.
    pub wrong: u64,
    /// Frames with a truth where the reader read nothing.
    pub no_read: u64,
    /// Sum of character edits over wrong reads.
    pub edits: u64,
    /// Sum of truth lengths (characters) over attempted reads, for the character error rate.
    pub truth_chars: u64,
}

impl ReaderTally {
    /// Attempted reads (exact or wrong).
    pub fn attempted(&self) -> u64 {
        self.exact + self.wrong
    }

    /// Share of truth frames the reader produced anything for.
    pub fn coverage(&self) -> Option<f64> {
        let total = self.attempted() + self.no_read;
        (total > 0).then(|| self.attempted() as f64 / total as f64)
    }

    /// Character error rate over attempted reads.
    pub fn char_error_rate(&self) -> Option<f64> {
        (self.truth_chars > 0).then(|| self.edits as f64 / self.truth_chars as f64)
    }

    /// Wilson 95 % interval of precision, `(lower, upper)`; `None` before any attempt.
    pub fn precision_interval(&self) -> Option<(f64, f64)> {
        let n = self.attempted();
        (n > 0).then(|| wilson(self.exact, n))
    }
}

/// Whether a reader may be relied on for a fact.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum ReaderTrust {
    /// Too few attempts, or the interval straddles the bar.
    Unproven,
    /// Precision lower bound at or above the bar.
    Trusted {
        /// Wilson lower bound of precision.
        precision_lower: f64,
    },
    /// Precision upper bound below the bar.
    Untrusted {
        /// Wilson upper bound of precision.
        precision_upper: f64,
    },
}

/// Scorecard settings.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ScorecardConfig {
    /// Attempted reads before any verdict.
    pub min_samples: u64,
    /// Precision lower bound a reader must reach to be trusted.
    pub min_precision_lower: f64,
}

impl Default for ScorecardConfig {
    /// 30 attempts (a common small-sample floor); 0.95 precision lower bound, which with no
    /// errors needs about 73 attempts, so one lucky streak cannot buy trust.
    fn default() -> Self {
        Self {
            min_samples: 30,
            min_precision_lower: 0.95,
        }
    }
}

/// A harvested training label: the truth for a fact on a frame, with where it is drawn.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TextLabel {
    /// Fact identifier.
    pub fact_id: String,
    /// Frame the label belongs to; the caller keeps the pixels.
    pub frame_seq: u64,
    /// Text rect in frame pixels, when known.
    pub rect: Option<[u32; 4]>,
    /// The exact text.
    pub value: String,
    /// Truth source.
    pub source: String,
    /// Readers that got it wrong on this frame: the hard examples to train on first.
    pub misread_by: Vec<String>,
}

/// Per-reader, per-fact grades against trusted values.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ReaderScorecard {
    config: ScorecardConfig,
    tallies: BTreeMap<(String, String), ReaderTally>,
    labels: VecDeque<TextLabel>,
}

impl ReaderScorecard {
    /// A scorecard with `config`; refuses a bar outside `(0, 1]`.
    pub fn new(config: ScorecardConfig) -> Result<Self, String> {
        if !(config.min_precision_lower > 0.0 && config.min_precision_lower <= 1.0) {
            return Err(alloc::format!(
                "min_precision_lower {} outside (0, 1]",
                config.min_precision_lower
            ));
        }
        Ok(Self {
            config,
            tallies: BTreeMap::new(),
            labels: VecDeque::new(),
        })
    }

    /// Grades every read against `truth` and harvests one label. Refuses (and records
    /// nothing) if any read is for another fact or another frame, or a reader appears twice.
    pub fn record(
        &mut self,
        truth: &TruthStamp,
        reads: &[ReaderRead],
    ) -> Result<Vec<ReadGrade>, String> {
        for (k, r) in reads.iter().enumerate() {
            if r.fact_id != truth.fact_id || r.frame_seq != truth.frame_seq {
                return Err(alloc::format!(
                    "read {} is {}@{}, truth is {}@{}",
                    r.reader_id,
                    r.fact_id,
                    r.frame_seq,
                    truth.fact_id,
                    truth.frame_seq
                ));
            }
            if reads[..k].iter().any(|o| o.reader_id == r.reader_id) {
                return Err(alloc::format!("reader {} appears twice", r.reader_id));
            }
        }
        let truth_chars = truth.value.chars().count() as u64;
        let mut grades = Vec::with_capacity(reads.len());
        let mut misread_by = Vec::new();
        for r in reads {
            let grade = match &r.value {
                None => ReadGrade::NoRead,
                Some(v) if *v == truth.value => ReadGrade::Exact,
                Some(v) => ReadGrade::Wrong {
                    edits: edit_distance(v, &truth.value),
                },
            };
            let tally = self
                .tallies
                .entry((r.reader_id.clone(), truth.fact_id.clone()))
                .or_default();
            match grade {
                ReadGrade::Exact => {
                    tally.exact += 1;
                    tally.truth_chars += truth_chars;
                }
                ReadGrade::Wrong { edits } => {
                    tally.wrong += 1;
                    tally.edits += u64::from(edits);
                    tally.truth_chars += truth_chars;
                    misread_by.push(r.reader_id.clone());
                }
                ReadGrade::NoRead => tally.no_read += 1,
            }
            grades.push(grade);
        }
        if self.labels.len() >= MAX_LABELS {
            self.labels.pop_front();
        }
        self.labels.push_back(TextLabel {
            fact_id: truth.fact_id.clone(),
            frame_seq: truth.frame_seq,
            rect: truth.rect,
            value: truth.value.clone(),
            source: truth.source.clone(),
            misread_by,
        });
        Ok(grades)
    }

    /// The tally for a reader on a fact.
    pub fn tally(&self, reader_id: &str, fact_id: &str) -> Option<&ReaderTally> {
        self.tallies
            .get(&(String::from(reader_id), String::from(fact_id)))
    }

    /// Trust verdict for a reader on a fact.
    pub fn trust(&self, reader_id: &str, fact_id: &str) -> ReaderTrust {
        let Some(t) = self.tally(reader_id, fact_id) else {
            return ReaderTrust::Unproven;
        };
        let Some((lower, upper)) = t.precision_interval() else {
            return ReaderTrust::Unproven;
        };
        let bar = self.config.min_precision_lower;
        if t.attempted() < self.config.min_samples {
            ReaderTrust::Unproven
        } else if lower >= bar {
            ReaderTrust::Trusted {
                precision_lower: lower,
            }
        } else if upper < bar {
            ReaderTrust::Untrusted {
                precision_upper: upper,
            }
        } else {
            ReaderTrust::Unproven
        }
    }

    /// Harvested labels, oldest first.
    pub fn labels(&self) -> impl Iterator<Item = &TextLabel> {
        self.labels.iter()
    }
}

/// Wilson score interval for `k` successes in `n > 0` trials at 95 %.
fn wilson(k: u64, n: u64) -> (f64, f64) {
    let n_f = n as f64;
    let p = k as f64 / n_f;
    let z2 = Z95 * Z95;
    let denom = 1.0 + z2 / n_f;
    let centre = p + z2 / (2.0 * n_f);
    let half = Z95 * (p * (1.0 - p) / n_f + z2 / (4.0 * n_f * n_f)).sqrt();
    (
        ((centre - half) / denom).max(0.0),
        ((centre + half) / denom).min(1.0),
    )
}

/// Levenshtein distance in characters (two-row dynamic programming; HUD strings are short).
fn edit_distance(a: &str, b: &str) -> u32 {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<u32> = (0..=b.len() as u32).collect();
    let mut cur = alloc::vec![0u32; b.len() + 1];
    for (i, ca) in a.iter().enumerate() {
        cur[0] = i as u32 + 1;
        for (j, cb) in b.iter().enumerate() {
            let sub = prev[j] + u32::from(ca != cb);
            cur[j + 1] = sub.min(prev[j + 1] + 1).min(cur[j] + 1);
        }
        core::mem::swap(&mut prev, &mut cur);
    }
    prev[b.len()]
}
