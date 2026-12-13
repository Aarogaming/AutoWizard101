//! `tag_db`: Game-neutral Studio-5000-style deterministic PLC tag database and interlock decision.
//!
//! Hoisted from `maelstrom-w101::ladder_interlock_engine` (Stage 1 of `maelstrom-w101`
//! extraction) so every game workspace shares one bounded, scan-cyclic tag memory without
//! game-specific coupling.
//!
//! # Safety Invariants
//! - **Kernel ring (`0/0/0` GlassBox):** `#![forbid(unsafe_code)]`, zero ambient authority,
//!   zero non-test `unwrap`/`expect`.
//! - **Momentary coil discipline:** `clear_momentary_commands()` resets every `TagKind::Command`
//!   coil to `0.0` at the start of each scan cycle unless re-energized by an active rung or latch.
//! - **Bounded execution:** Deterministic `O(N)` tag lookup/reset with no unbounded loops.

#![forbid(unsafe_code)]

use crate::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[crate::data_service::CallSpec {
        capability: "core.plc.tag-database",
        inputs: &["tag-writes", "telemetry"],
        outputs: &["tag-values", "interlock-decision"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

use alloc::collections::BTreeMap;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

/// Canonical system health ratio tag (`0.0..=1.0`). Absent while health is unobserved.
pub const TAG_SYS_HEALTH_PCT: &str = "sys.health_pct";
/// `1.0` while [`TAG_SYS_HEALTH_PCT`] holds an observed value; rungs use `Xio` on it to act on blindness.
pub const TAG_SYS_HEALTH_KNOWN: &str = "sys.health_known";
/// `1.0` while [`TAG_SYS_MANA_PCT`] holds an observed value.
pub const TAG_SYS_MANA_KNOWN: &str = "sys.mana_known";
/// Canonical system secondary resource / mana ratio tag (`0.0..=1.0`).
pub const TAG_SYS_MANA_PCT: &str = "sys.mana_pct";
/// Canonical active-combat indicator (`1.0` = in combat, `0.0` = out of combat).
pub const TAG_SYS_IN_COMBAT: &str = "sys.in_combat";
/// Canonical loading-screen indicator (`1.0` = loading).
pub const TAG_SYS_IS_LOADING: &str = "sys.is_loading";
/// Canonical target-window focus indicator (`1.0` = focused).
pub const TAG_SYS_IS_FOCUSED: &str = "sys.is_focused";
/// Canonical dialogue/modal indicator (`1.0` = active dialogue).
pub const TAG_SYS_IN_DIALOGUE: &str = "sys.in_dialogue";
/// Canonical proximity interact-prompt indicator (`1.0` = prompt visible).
pub const TAG_SYS_INTERACT_PROMPT: &str = "sys.interact_prompt";
/// Canonical count of nearby navigation hazards.
pub const TAG_NAV_HAZARD_COUNT: &str = "nav.hazard_count";
/// Canonical navigation arrival flag (`1.0` = arrived).
pub const TAG_NAV_ARRIVED: &str = "nav.arrived";

/// Executive command coil requesting an immediate pause.
pub const TAG_CMD_PAUSE: &str = "cmd.pause";
/// Executive command coil requesting combat flee.
pub const TAG_CMD_FLEE: &str = "cmd.flee";
/// Executive command coil requesting immediate healing / potion use.
pub const TAG_CMD_HEAL_POTION: &str = "cmd.heal_potion";
/// Executive command coil requesting evasive retreat from nearby hazards.
pub const TAG_CMD_EVASIVE_RETREAT: &str = "cmd.evasive_retreat";

/// Measured tags that may be unobserved: the vitals, and every skeleton (soft-path) tag, since
/// each is a reading of the game. An absent one satisfies no comparison and no XIO, in either
/// direction (a missing health reading is unknown, never 0), where any other absent tag reads
/// as `0.0`.
pub fn is_vital_tag(tag: &str) -> bool {
    tag == TAG_SYS_HEALTH_PCT
        || tag == TAG_SYS_MANA_PCT
        || crate::native_lexicon::is_skeleton_tag_name(tag)
}

/// Classification of tags within the deterministic PLC tag database.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TagKind {
    /// Read-only external input telemetry populated before program scan.
    Input,
    /// Executive output command coil evaluated during program scan.
    Command,
    /// Internal bit/scalar memory storage (e.g. latches, counters).
    Internal,
    /// Timer structure (accumulated milliseconds and done bit).
    Timer,
}

/// Game-neutral telemetry snapshot written into canonical `sys.*` and `nav.*` input tags.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct CoreTelemetrySnapshot {
    /// Normalized health ratio (`0.0..=1.0`); `None` leaves the tag absent (unknown).
    pub health_ratio: Option<f64>,
    /// Normalized secondary resource / mana ratio (`0.0..=1.0`); `None` leaves the tag absent.
    pub mana_ratio: Option<f64>,
    /// `true` when the target is in active combat.
    pub in_combat: bool,
    /// `true` when a loading screen is active.
    pub is_loading: bool,
    /// `true` when the target window holds OS focus.
    pub is_focused: bool,
    /// `true` when a dialogue/modal overlay is active.
    pub in_dialogue: bool,
    /// `true` when an interact prompt is visible.
    pub interact_prompt: bool,
    /// Number of nearby navigation hazards.
    pub hazard_count: usize,
    /// `true` when navigation has reached its destination.
    pub is_arrived: bool,
}

/// In-memory tag database coordinating input telemetry, PLC memory, and command coils.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TagDatabase {
    tags: BTreeMap<String, f64>,
    kinds: BTreeMap<String, TagKind>,
}

impl Default for TagDatabase {
    fn default() -> Self {
        Self::new()
    }
}

impl TagDatabase {
    /// Constructs a new tag database initialized with canonical game-neutral system and command tags.
    pub fn new() -> Self {
        let mut db = Self {
            tags: BTreeMap::new(),
            kinds: BTreeMap::new(),
        };

        // System & navigation input tags
        // Vitals start unknown: classified here, given a value only by an observation.
        db.kinds
            .insert(TAG_SYS_HEALTH_PCT.to_string(), TagKind::Input);
        db.kinds
            .insert(TAG_SYS_MANA_PCT.to_string(), TagKind::Input);
        db.register_tag(TAG_SYS_HEALTH_KNOWN, 0.0, TagKind::Input);
        db.register_tag(TAG_SYS_MANA_KNOWN, 0.0, TagKind::Input);
        db.register_tag(TAG_SYS_IN_COMBAT, 0.0, TagKind::Input);
        db.register_tag(TAG_SYS_IS_LOADING, 0.0, TagKind::Input);
        db.register_tag(TAG_SYS_IS_FOCUSED, 1.0, TagKind::Input);
        db.register_tag(TAG_SYS_IN_DIALOGUE, 0.0, TagKind::Input);
        db.register_tag(TAG_SYS_INTERACT_PROMPT, 0.0, TagKind::Input);
        db.register_tag(TAG_NAV_HAZARD_COUNT, 0.0, TagKind::Input);
        db.register_tag(TAG_NAV_ARRIVED, 0.0, TagKind::Input);

        // Command output coils
        db.register_tag(TAG_CMD_PAUSE, 0.0, TagKind::Command);
        db.register_tag(TAG_CMD_FLEE, 0.0, TagKind::Command);
        db.register_tag(TAG_CMD_HEAL_POTION, 0.0, TagKind::Command);
        db.register_tag(TAG_CMD_EVASIVE_RETREAT, 0.0, TagKind::Command);

        db
    }

    /// Replaces this database's skeleton tags (soft-path names, see
    /// [`crate::native_lexicon::skeleton_tag_name`]) with `tags`, as `Input` tags. A skeleton
    /// tag missing from `tags` is removed, so a reading that went stale or a node that left
    /// the world reads as absent to rungs instead of holding its last value. Other tags
    /// (`sys.*`, `nav.*`, commands, timers) are untouched.
    pub fn sync_skeleton_tags(&mut self, tags: impl IntoIterator<Item = (String, f64)>) {
        let stale: Vec<String> = self
            .tags
            .keys()
            .filter(|n| crate::native_lexicon::is_skeleton_tag_name(n))
            .cloned()
            .collect();
        for name in stale {
            self.tags.remove(&name);
            self.kinds.remove(&name);
        }
        for (name, value) in tags {
            if crate::native_lexicon::is_skeleton_tag_name(&name) && value.is_finite() {
                self.kinds.insert(name.clone(), TagKind::Input);
                self.tags.insert(name, value);
            }
        }
    }

    /// Registers a new tag with an initial value and classification.
    pub fn register_tag(&mut self, name: impl Into<String>, initial_val: f64, kind: TagKind) {
        let n = name.into();
        self.kinds.insert(n.clone(), kind);
        self.tags.insert(n, initial_val);
    }

    /// Sets the floating-point value of a named tag.
    pub fn set_tag(&mut self, name: &str, val: f64) {
        self.tags.insert(name.to_string(), val);
    }

    /// Retrieves the current value of a named tag (`0.0` if not present).
    pub fn get_tag(&self, name: &str) -> f64 {
        self.tags.get(name).copied().unwrap_or(0.0)
    }

    /// Returns `true` if a binary or scalar tag is energized (`> 0.5`).
    pub fn is_energized(&self, name: &str) -> bool {
        self.get_tag(name) > 0.5
    }

    /// Returns the classification of a tag.
    pub fn tag_kind(&self, name: &str) -> Option<TagKind> {
        self.kinds.get(name).copied()
    }

    /// Clears momentary command coils (`TagKind::Command`) to `0.0` at the start of each scan cycle.
    pub fn clear_momentary_commands(&mut self) {
        for (name, kind) in &self.kinds {
            if *kind == TagKind::Command {
                self.tags.insert(name.clone(), 0.0);
            }
        }
    }

    /// Writes an observed vital, or removes it so the previous reading cannot stand in.
    fn set_vital(&mut self, value_tag: &str, known_tag: &str, observed: Option<f64>) {
        let observed = observed.filter(|value| value.is_finite());
        match observed {
            Some(value) => self.set_tag(value_tag, value.clamp(0.0, 1.0)),
            None => {
                self.tags.remove(value_tag);
            }
        }
        self.set_tag(known_tag, if observed.is_some() { 1.0 } else { 0.0 });
    }

    /// Synchronizes canonical game-neutral input telemetry into `sys.*` and `nav.*` tags.
    pub fn sync_core_telemetry(&mut self, snap: CoreTelemetrySnapshot) {
        self.set_vital(TAG_SYS_HEALTH_PCT, TAG_SYS_HEALTH_KNOWN, snap.health_ratio);
        self.set_vital(TAG_SYS_MANA_PCT, TAG_SYS_MANA_KNOWN, snap.mana_ratio);
        self.set_tag(TAG_SYS_IN_COMBAT, if snap.in_combat { 1.0 } else { 0.0 });
        self.set_tag(TAG_SYS_IS_LOADING, if snap.is_loading { 1.0 } else { 0.0 });
        self.set_tag(TAG_SYS_IS_FOCUSED, if snap.is_focused { 1.0 } else { 0.0 });
        self.set_tag(
            TAG_SYS_IN_DIALOGUE,
            if snap.in_dialogue { 1.0 } else { 0.0 },
        );
        self.set_tag(
            TAG_SYS_INTERACT_PROMPT,
            if snap.interact_prompt { 1.0 } else { 0.0 },
        );
        self.set_tag(TAG_NAV_HAZARD_COUNT, snap.hazard_count as f64);
        self.set_tag(TAG_NAV_ARRIVED, if snap.is_arrived { 1.0 } else { 0.0 });
    }

    /// Reference to the underlying raw tag map.
    pub fn raw_tags(&self) -> &BTreeMap<String, f64> {
        &self.tags
    }

    /// Mutable reference to the underlying raw tag map.
    pub fn raw_tags_mut(&mut self) -> &mut BTreeMap<String, f64> {
        &mut self.tags
    }

    /// Evaluates energized `TagKind::Command` coils into an [`InterlockDecision`].
    pub fn evaluate_interlock_decision(&self) -> InterlockDecision {
        let mut active_coils = Vec::new();
        for (name, kind) in &self.kinds {
            if *kind == TagKind::Command && self.is_energized(name) {
                active_coils.push(name.clone());
            }
        }
        InterlockDecision {
            force_pause: self.is_energized(TAG_CMD_PAUSE),
            force_flee: self.is_energized(TAG_CMD_FLEE),
            force_heal: self.is_energized(TAG_CMD_HEAL_POTION),
            force_evasive_retreat: self.is_energized(TAG_CMD_EVASIVE_RETREAT),
            active_coils,
        }
    }
}

/// Output decision evaluated by an interlock scan cycle.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct InterlockDecision {
    /// `true` if an active rung energized `cmd.pause`.
    pub force_pause: bool,
    /// `true` if an active rung energized `cmd.flee`.
    pub force_flee: bool,
    /// `true` if an active rung energized `cmd.heal_potion`.
    pub force_heal: bool,
    /// `true` if an active rung energized `cmd.evasive_retreat`.
    pub force_evasive_retreat: bool,
    /// Names of all command coils energized during this scan cycle.
    pub active_coils: Vec<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tag_database_clears_only_command_coils_and_preserves_latches() {
        let mut db = TagDatabase::new();
        db.register_tag("latch.engaged", 1.0, TagKind::Internal);
        db.set_tag(TAG_CMD_PAUSE, 1.0);
        assert!(db.is_energized(TAG_CMD_PAUSE));
        assert!(db.is_energized("latch.engaged"));

        db.clear_momentary_commands();
        assert!(!db.is_energized(TAG_CMD_PAUSE));
        assert!(db.is_energized("latch.engaged"));
    }

    #[test]
    fn unobserved_vitals_satisfy_no_comparison_and_never_keep_the_last_reading() {
        use crate::ladder_logic::{CompareOp, LadderContact};
        let compare = |tag: &str, op: CompareOp, threshold: f64| LadderContact::Compare {
            tag: tag.to_string(),
            op,
            threshold,
        };
        let low = compare(TAG_SYS_HEALTH_PCT, CompareOp::Less, 0.25);
        let high = compare(TAG_SYS_HEALTH_PCT, CompareOp::Greater, 0.8);
        let blind = LadderContact::Xio {
            tag: TAG_SYS_HEALTH_KNOWN.to_string(),
        };
        let observed = |health_ratio: Option<f64>| CoreTelemetrySnapshot {
            health_ratio,
            ..CoreTelemetrySnapshot::default()
        };

        let mut db = TagDatabase::new();
        for health in [None, Some(0.1), None, Some(f64::NAN)] {
            db.sync_core_telemetry(observed(health));
            let measured = health.is_some_and(f64::is_finite);
            assert_eq!(low.evaluate(db.raw_tags()), measured, "{health:?}");
            assert!(!high.evaluate(db.raw_tags()), "{health:?}");
            assert_eq!(blind.evaluate(db.raw_tags()), !measured, "{health:?}");
        }
        db.sync_core_telemetry(observed(Some(0.9)));
        assert!(high.evaluate(db.raw_tags()) && !low.evaluate(db.raw_tags()));
        // Other absent tags still read as zero.
        assert!(compare("custom.counter", CompareOp::Less, 1.0).evaluate(db.raw_tags()));
    }

    #[test]
    fn sync_core_telemetry_clamps_ratios_and_sets_flags() {
        let mut db = TagDatabase::new();
        db.sync_core_telemetry(CoreTelemetrySnapshot {
            health_ratio: Some(1.5),
            mana_ratio: Some(-0.2),
            in_combat: true,
            is_loading: false,
            is_focused: true,
            in_dialogue: false,
            interact_prompt: true,
            hazard_count: 3,
            is_arrived: false,
        });
        assert_eq!(db.get_tag(TAG_SYS_HEALTH_PCT), 1.0);
        assert_eq!(db.get_tag(TAG_SYS_MANA_PCT), 0.0);
        assert!(db.is_energized(TAG_SYS_IN_COMBAT));
        assert!(db.is_energized(TAG_SYS_INTERACT_PROMPT));
        assert_eq!(db.get_tag(TAG_NAV_HAZARD_COUNT), 3.0);
    }
}
