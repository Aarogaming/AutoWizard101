//! `ladder_interlock_engine`: Studio 5000 PLC tag database and ladder logic interlock engine.
//!
//! # Architecture & Safety Invariants (`docs/W101_CLIENT_SIDE_EXCEPTION_20261110.md`)
//! 1. `TagDatabase`:
//!    - Deterministic, scan-cyclic tag memory simulating Studio 5000 PLC architecture.
//!    - Standardized symbolic address partitions:
//!      - `SYS.*`: Input telemetry (health, mana, in_combat, is_loading, is_focused).
//!      - `NAV.*`: Navigation status (hazard_count, arrived).
//!      - `COMBAT.*`: Battle status (round, pips).
//!      - `CMD.*`: Output coils triggering executive safety overrides (pause, flee, heal, retreat).
//!      - `B3:*` & `LATCH.*`: Internal user binary memory latches.
//!      - `T4:*.ACC` & `T4:*.DN`: Timer accumulation and done bits.
//! 2. Scan-Cycle Execution:
//!    - Mirrors real-world PLC scan cycle:
//!      1. Input Scan: Synchronizes telemetry into input tags.
//!      2. Program Scan: Evaluates ladder rungs sequentially from left to right, top to bottom.
//!      3. Output Scan: Interprets energized command coils into high-level `InterlockDecision`s.
//! 3. Safety Guarantees:
//!    - Momentary `CMD.*` output coils are cleared at the start of each scan cycle unless held by an active rung or latch.
//!    - Bounded execution time: deterministic O(N) evaluation across active rungs without unbounded loops or heap thrashing.

use alloc::collections::BTreeMap;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use serde::{Deserialize, Serialize};

use crate::autonomous_game_engine::VisualReflexInput;
use crate::spellbook_controller_schema::{RungEvaluationResult, SpellbookCard, SpellbookFolio};

pub const TAG_SYS_HEALTH_PCT: &str = "sys.health_pct";
pub const TAG_SYS_MANA_PCT: &str = "sys.mana_pct";
pub const TAG_SYS_IN_COMBAT: &str = "sys.in_combat";
pub const TAG_SYS_IS_LOADING: &str = "sys.is_loading";
pub const TAG_SYS_IS_FOCUSED: &str = "sys.is_focused";
pub const TAG_SYS_IN_DIALOGUE: &str = "sys.in_dialogue";
pub const TAG_SYS_INTERACT_PROMPT: &str = "sys.interact_prompt";
pub const TAG_NAV_HAZARD_COUNT: &str = "nav.hazard_count";
pub const TAG_NAV_ARRIVED: &str = "nav.arrived";
pub const TAG_COMBAT_ROUND: &str = "combat.round";
pub const TAG_COMBAT_PIPS: &str = "combat.pips";

pub const TAG_CMD_PAUSE: &str = "cmd.pause";
pub const TAG_CMD_FLEE: &str = "cmd.flee";
pub const TAG_CMD_HEAL_POTION: &str = "cmd.heal_potion";
pub const TAG_CMD_EVASIVE_RETREAT: &str = "cmd.evasive_retreat";

/// Classification of tags within the Studio 5000-style database.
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
    /// Constructs a new tag database initialized with canonical system and command tags.
    pub fn new() -> Self {
        let mut db = Self {
            tags: BTreeMap::new(),
            kinds: BTreeMap::new(),
        };

        // System Input Tags
        db.register_tag(TAG_SYS_HEALTH_PCT, 1.0, TagKind::Input);
        db.register_tag(TAG_SYS_MANA_PCT, 1.0, TagKind::Input);
        db.register_tag(TAG_SYS_IN_COMBAT, 0.0, TagKind::Input);
        db.register_tag(TAG_SYS_IS_LOADING, 0.0, TagKind::Input);
        db.register_tag(TAG_SYS_IS_FOCUSED, 1.0, TagKind::Input);
        db.register_tag(TAG_SYS_IN_DIALOGUE, 0.0, TagKind::Input);
        db.register_tag(TAG_SYS_INTERACT_PROMPT, 0.0, TagKind::Input);
        db.register_tag(TAG_NAV_HAZARD_COUNT, 0.0, TagKind::Input);
        db.register_tag(TAG_NAV_ARRIVED, 0.0, TagKind::Input);
        db.register_tag(TAG_COMBAT_ROUND, 0.0, TagKind::Input);
        db.register_tag(TAG_COMBAT_PIPS, 0.0, TagKind::Input);

        // Command Output Tags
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

    /// Retrieves the current value of a named tag (default: 0.0 if not present).
    pub fn get_tag(&self, name: &str) -> f64 {
        self.tags.get(name).copied().unwrap_or(0.0)
    }

    /// Returns true if a binary or scalar tag is energized (> 0.5).
    pub fn is_energized(&self, name: &str) -> bool {
        self.get_tag(name) > 0.5
    }

    /// Returns the classification of a tag.
    pub fn tag_kind(&self, name: &str) -> Option<TagKind> {
        self.kinds.get(name).copied()
    }

    /// Clears momentary command coils (`CMD.*`) to 0.0 at the beginning of each scan cycle.
    pub fn clear_momentary_commands(&mut self) {
        for (name, kind) in &self.kinds {
            if *kind == TagKind::Command {
                self.tags.insert(name.clone(), 0.0);
            }
        }
    }

    /// Ingests live sensory telemetry and updates canonical input tags.
    pub fn sync_telemetry(
        &mut self,
        visual: VisualReflexInput,
        is_focused: bool,
        hazard_count: usize,
        is_arrived: bool,
        combat_round: u32,
        pips: u32,
    ) {
        self.set_tag(
            TAG_SYS_HEALTH_PCT,
            visual.health_ratio.unwrap_or(1.0).clamp(0.0, 1.0),
        );
        self.set_tag(
            TAG_SYS_MANA_PCT,
            visual.mana_ratio.unwrap_or(1.0).clamp(0.0, 1.0),
        );
        self.set_tag(
            TAG_SYS_IN_COMBAT,
            if visual.in_combat { 1.0 } else { 0.0 },
        );
        self.set_tag(
            TAG_SYS_IS_LOADING,
            if visual.is_loading { 1.0 } else { 0.0 },
        );
        self.set_tag(TAG_SYS_IS_FOCUSED, if is_focused { 1.0 } else { 0.0 });
        self.set_tag(
            TAG_SYS_IN_DIALOGUE,
            if visual.in_dialogue { 1.0 } else { 0.0 },
        );
        self.set_tag(
            TAG_SYS_INTERACT_PROMPT,
            if visual.interact_prompt { 1.0 } else { 0.0 },
        );
        self.set_tag(TAG_NAV_HAZARD_COUNT, hazard_count as f64);
        self.set_tag(TAG_NAV_ARRIVED, if is_arrived { 1.0 } else { 0.0 });
        self.set_tag(TAG_COMBAT_ROUND, combat_round as f64);
        self.set_tag(TAG_COMBAT_PIPS, pips as f64);
    }

    /// Reference to the underlying raw tag map.
    pub fn raw_tags(&self) -> &BTreeMap<String, f64> {
        &self.tags
    }

    /// Mutable reference to the underlying raw tag map.
    pub fn raw_tags_mut(&mut self) -> &mut BTreeMap<String, f64> {
        &mut self.tags
    }
}

/// Output decision evaluated by the ladder logic interlock engine on each scan.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct InterlockDecision {
    /// True if an active rung energized `CMD_PAUSE`.
    pub force_pause: bool,
    /// True if an active rung energized `CMD_FLEE`.
    pub force_flee: bool,
    /// True if an active rung energized `CMD_HEAL_POTION`.
    pub force_heal: bool,
    /// True if an active rung energized `CMD_EVASIVE_RETREAT`.
    pub force_evasive_retreat: bool,
    /// Names of all command coils energized during this scan cycle.
    pub active_coils: Vec<String>,
}

/// Executive interlock engine coordinating Studio 5000 ladder logic execution across cards.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct LadderInterlockEngine {
    pub tag_db: TagDatabase,
    pub last_scan_results: Vec<RungEvaluationResult>,
    pub scan_counter: u64,
}

impl LadderInterlockEngine {
    /// Constructs a new ladder interlock engine.
    pub fn new() -> Self {
        Self {
            tag_db: TagDatabase::new(),
            last_scan_results: Vec::new(),
            scan_counter: 0,
        }
    }

    /// Reference to the tag database.
    pub fn tag_db(&self) -> &TagDatabase {
        &self.tag_db
    }

    /// Mutable reference to the tag database.
    pub fn tag_db_mut(&mut self) -> &mut TagDatabase {
        &mut self.tag_db
    }

    /// Executes a sequential ladder scan cycle across all cards in the provided Spellbook folio.
    pub fn scan_folio(&mut self, folio: &SpellbookFolio, delta_time_ms: f64) -> InterlockDecision {
        self.scan_cards(&folio.cards, delta_time_ms)
    }

    /// Executes a sequential ladder scan cycle across an arbitrary slice of Spellbook cards.
    pub fn scan_cards(&mut self, cards: &[SpellbookCard], delta_time_ms: f64) -> InterlockDecision {
        self.scan_counter += 1;

        // 1. Reset momentary command coils before program scan
        self.tag_db.clear_momentary_commands();

        // 2. Sequential program scan across all card rungs
        let mut results = Vec::new();
        for card in cards {
            let card_res = card.scan_ladder_logic(self.tag_db.raw_tags_mut(), delta_time_ms);
            results.extend(card_res);
        }
        self.last_scan_results = results;

        // 3. Output scan: Translate energized command tags into InterlockDecision
        let force_pause = self.tag_db.is_energized(TAG_CMD_PAUSE);
        let force_flee = self.tag_db.is_energized(TAG_CMD_FLEE);
        let force_heal = self.tag_db.is_energized(TAG_CMD_HEAL_POTION);
        let force_evasive_retreat = self.tag_db.is_energized(TAG_CMD_EVASIVE_RETREAT);

        let mut active_coils = Vec::new();
        for (name, kind) in &self.tag_db.kinds {
            if *kind == TagKind::Command && self.tag_db.is_energized(name) {
                active_coils.push(name.clone());
            }
        }

        InterlockDecision {
            force_pause,
            force_flee,
            force_heal,
            force_evasive_retreat,
            active_coils,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spellbook_controller_schema::{
        CardSchool, CompareOp, LadderCoil, LadderContact, LadderRung, SpellbookCard,
    };

    #[test]
    fn test_tag_database_registration_and_telemetry_sync() {
        let mut db = TagDatabase::new();
        assert_eq!(db.get_tag(TAG_SYS_HEALTH_PCT), 1.0);
        assert_eq!(db.get_tag(TAG_SYS_IN_COMBAT), 0.0);
        assert!(db.is_energized(TAG_SYS_IS_FOCUSED));

        let visual = VisualReflexInput {
            in_combat: true,
            is_loading: false,
            is_quiet: true,
            health_ratio: Some(0.42),
            mana_ratio: Some(0.18),
            interact_prompt: false,
            in_dialogue: false,
            prompt_text: None,
        };

        db.sync_telemetry(visual, true, 3, false, 2, 5);

        assert!((db.get_tag(TAG_SYS_HEALTH_PCT) - 0.42).abs() < 1e-4);
        assert!((db.get_tag(TAG_SYS_MANA_PCT) - 0.18).abs() < 1e-4);
        assert_eq!(db.get_tag(TAG_SYS_IN_COMBAT), 1.0);
        assert_eq!(db.get_tag(TAG_NAV_HAZARD_COUNT), 3.0);
        assert_eq!(db.get_tag(TAG_COMBAT_ROUND), 2.0);
        assert_eq!(db.get_tag(TAG_COMBAT_PIPS), 5.0);
    }

    #[test]
    fn test_momentary_commands_cleared_between_scans() {
        let mut db = TagDatabase::new();
        db.set_tag(TAG_CMD_PAUSE, 1.0);
        assert!(db.is_energized(TAG_CMD_PAUSE));

        db.clear_momentary_commands();
        assert!(!db.is_energized(TAG_CMD_PAUSE));
        assert_eq!(db.get_tag(TAG_CMD_PAUSE), 0.0);
    }

    #[test]
    fn test_ladder_interlock_triggers_emergency_flee_on_low_health() {
        let mut engine = LadderInterlockEngine::new();

        // Create card with emergency flee ladder logic on reverse face
        let mut card = SpellbookCard::new("c_flee", "Emergency Flee Card", 0, 100, CardSchool::Fire);
        let rung = LadderRung::new(0, "Combat Low Health Emergency Flee")
            .with_contact(LadderContact::Xic {
                tag: TAG_SYS_IN_COMBAT.into(),
            })
            .with_contact(LadderContact::Compare {
                tag: TAG_SYS_HEALTH_PCT.into(),
                op: CompareOp::Less,
                threshold: 0.25,
            })
            .with_coil(LadderCoil::Ote {
                tag: TAG_CMD_FLEE.into(),
            });
        card.add_rung(rung);

        let folio = SpellbookFolio::new(vec![card]);

        // 1. Health is 50%: Rung should NOT energize flee
        engine.tag_db_mut().sync_telemetry(
            VisualReflexInput {
                in_combat: true,
                is_loading: false,
                is_quiet: true,
                health_ratio: Some(0.50),
                mana_ratio: Some(0.80),
                interact_prompt: false,
                in_dialogue: false,
                prompt_text: None,
            },
            true,
            0,
            false,
            1,
            3,
        );

        let dec1 = engine.scan_folio(&folio, 50.0);
        assert!(!dec1.force_flee);
        assert!(dec1.active_coils.is_empty());

        // 2. Health drops to 20%: Rung SHOULD energize flee
        engine.tag_db_mut().sync_telemetry(
            VisualReflexInput {
                in_combat: true,
                is_loading: false,
                is_quiet: true,
                health_ratio: Some(0.20),
                mana_ratio: Some(0.80),
                interact_prompt: false,
                in_dialogue: false,
                prompt_text: None,
            },
            true,
            0,
            false,
            2,
            3,
        );

        let dec2 = engine.scan_folio(&folio, 50.0);
        assert!(dec2.force_flee);
        assert_eq!(dec2.active_coils, vec![TAG_CMD_FLEE.to_string()]);
    }

    #[test]
    fn test_ladder_interlock_latched_potion_demand() {
        let mut engine = LadderInterlockEngine::new();

        let mut card = SpellbookCard::new("c_potion", "Potion Latch", 0, 100, CardSchool::Life);
        // Rung 0: Latch potion demand when mana drops below 10%
        let rung0 = LadderRung::new(0, "Mana Low Latch")
            .with_contact(LadderContact::Compare {
                tag: TAG_SYS_MANA_PCT.into(),
                op: CompareOp::Less,
                threshold: 0.10,
            })
            .with_coil(LadderCoil::Otl {
                tag: "latch.refill_needed".into(),
            })
            .with_coil(LadderCoil::Ote {
                tag: TAG_CMD_HEAL_POTION.into(),
            });
        // Rung 1: Unlatch potion demand when mana restored above 90%
        let rung1 = LadderRung::new(1, "Mana Full Unlatch")
            .with_contact(LadderContact::Compare {
                tag: TAG_SYS_MANA_PCT.into(),
                op: CompareOp::GreaterEqual,
                threshold: 0.90,
            })
            .with_coil(LadderCoil::Otu {
                tag: "latch.refill_needed".into(),
            });

        card.add_rung(rung0);
        card.add_rung(rung1);

        let cards = vec![card];

        // 1. Mana drops to 5% -> Latch is set, heal commanded
        engine.tag_db_mut().set_tag(TAG_SYS_MANA_PCT, 0.05);
        let dec1 = engine.scan_cards(&cards, 50.0);
        assert!(dec1.force_heal);
        assert_eq!(engine.tag_db().get_tag("latch.refill_needed"), 1.0);

        // 2. Mana increases to 50% -> Momentary heal command resets, but latch stays 1.0
        engine.tag_db_mut().set_tag(TAG_SYS_MANA_PCT, 0.50);
        let dec2 = engine.scan_cards(&cards, 50.0);
        assert!(!dec2.force_heal); // Ote was not energized this cycle
        assert_eq!(engine.tag_db().get_tag("latch.refill_needed"), 1.0); // Otl held latch!

        // 3. Mana reaches 95% -> Unlatch coil (Otu) resets latch to 0.0
        engine.tag_db_mut().set_tag(TAG_SYS_MANA_PCT, 0.95);
        let _ = engine.scan_cards(&cards, 50.0);
        assert_eq!(engine.tag_db().get_tag("latch.refill_needed"), 0.0);
    }

    #[test]
    fn test_ladder_interlock_timer_ton_delay() {
        let mut engine = LadderInterlockEngine::new();

        let mut card = SpellbookCard::new("c_timer", "Loss Delay", 0, 100, CardSchool::Balance);
        // If focus is lost, start timer T_LOST with 200ms preset. When done, trigger pause.
        let rung0 = LadderRung::new(0, "Focus Loss Timer")
            .with_contact(LadderContact::Xio {
                tag: TAG_SYS_IS_FOCUSED.into(),
            })
            .with_coil(LadderCoil::Ton {
                timer_tag: "T_LOST".into(),
                preset_ms: 200.0,
                accumulated_ms: 0.0,
            });
        let rung1 = LadderRung::new(1, "Timer Done Action")
            .with_contact(LadderContact::Xic {
                tag: "T_LOST.DN".into(),
            })
            .with_coil(LadderCoil::Ote {
                tag: TAG_CMD_PAUSE.into(),
            });

        card.add_rung(rung0);
        card.add_rung(rung1);

        let cards = vec![card];

        // Focus lost
        engine.tag_db_mut().set_tag(TAG_SYS_IS_FOCUSED, 0.0);

        // Step 1: 100ms passed -> T_LOST.ACC = 100, not done
        let dec1 = engine.scan_cards(&cards, 100.0);
        assert!(!dec1.force_pause);
        assert_eq!(engine.tag_db().get_tag("T_LOST.DN"), 0.0);

        // Step 2: Another 150ms passed (total 250ms >= 200ms) -> Done bit set, pause energized!
        let dec2 = engine.scan_cards(&cards, 150.0);
        assert!(dec2.force_pause);
        assert_eq!(engine.tag_db().get_tag("T_LOST.DN"), 1.0);
    }
}
