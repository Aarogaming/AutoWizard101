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

use alloc::collections::BTreeMap;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

/// Canonical system health ratio tag (`0.0..=1.0`).
pub const TAG_SYS_HEALTH_PCT: &str = "sys.health_pct";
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
    /// Normalized health ratio (`0.0..=1.0`); `None` defaults to `1.0`.
    pub health_ratio: Option<f64>,
    /// Normalized secondary resource / mana ratio (`0.0..=1.0`); `None` defaults to `1.0`.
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
        db.register_tag(TAG_SYS_HEALTH_PCT, 1.0, TagKind::Input);
        db.register_tag(TAG_SYS_MANA_PCT, 1.0, TagKind::Input);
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

    /// Synchronizes canonical game-neutral input telemetry into `sys.*` and `nav.*` tags.
    pub fn sync_core_telemetry(&mut self, snap: CoreTelemetrySnapshot) {
        self.set_tag(
            TAG_SYS_HEALTH_PCT,
            snap.health_ratio.unwrap_or(1.0).clamp(0.0, 1.0),
        );
        self.set_tag(
            TAG_SYS_MANA_PCT,
            snap.mana_ratio.unwrap_or(1.0).clamp(0.0, 1.0),
        );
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
