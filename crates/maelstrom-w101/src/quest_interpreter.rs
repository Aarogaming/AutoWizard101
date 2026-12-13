//! Parses Wizard101 tracker text into quest facts for progression and routing.
//! Facts can carry a caller-supplied compass bearing or an unresolved interaction.
//! The dialogue state machine emits proposals. This module performs no game input.

use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "w101.quest.interpret-tracker",
        inputs: &["tracker-text", "prompt-text"],
        outputs: &["quest-facts", "dialogue-proposal"],
        subscribes: &[maelstrom_core::data_service::DataTopic::Context],
        publishes: &[],
    }],
    calls: &[],
};

use alloc::format;
use alloc::string::{String, ToString};
use serde::{Deserialize, Serialize};

/// Objective kinds used by progression, including observations with no bound interaction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum QuestArchetype {
    /// "Talk to <NPC> in <Zone>"
    TalkToNpc,
    /// "Explore <Landmark>" / "Go to <Tower/Gate>"
    ExploreLandmark,
    /// "Defeat <N> <Mob> in <Zone>"
    DefeatCount,
    /// "Defeat <Mob> and collect <N> <Item>"
    DefeatAndCollect,
    /// "Collect <N> <Object>" / "Use <Device>"
    InteractGather,
    /// "Go to <Tower>" -> "Defeat <Boss>" (Sigil instance entry & combat)
    BossSigilInstance,
    /// A tracked objective whose required interaction still needs evidence.
    UnresolvedInteraction,
}

/// Structured quest fact parsed from live UI/HUD observations or quest tracker text.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct W101QuestFact {
    pub quest_title: String,
    pub is_mainline: bool,
    pub archetype: QuestArchetype,
    pub target_entity_or_landmark: String,
    pub target_zone: String,
    /// Always 0: no progress fraction such as "(2/4)" is parsed from the line.
    pub current_count: u32,
    pub required_count: u32,
    /// Caller-supplied Quest Helper compass bearing in degrees, documented as [0, 360) but not enforced. Nothing
    /// here reads the arrow, and the value exists only inside a successfully parsed fact.
    pub fallback_bearing_deg: Option<f64>,
}

impl W101QuestFact {
    /// Entity to find in the world. Saved defeat-and-collect facts may show the
    /// opponent and reward together; other archetypes keep the full name.
    pub fn world_target(&self) -> &str {
        let target = self.target_entity_or_landmark.as_str();
        if self.archetype == QuestArchetype::DefeatAndCollect {
            if let Some((mob, _)) = target.split_once(" / ") {
                return mob.trim();
            }
            if let Some(pos) = find_ignore_case(target, " and collect ") {
                return target[..pos].trim();
            }
        }
        target
    }

    /// Attempts to parse raw tracker HUD or journal text into a structured `W101QuestFact`.
    ///
    /// Supports English Talk to, Explore, Go to, Defeat, Collect, Use, Dump and Rescue objectives.
    /// Rescue and compound defeat-and-collect lines use the case-insensitive tracker parser.
    /// A simple `Defeat` line becomes `BossSigilInstance` when the quest title contains "tower" or the
    /// target contains "boss" or "kraken".
    pub fn parse_from_text(
        title: &str,
        line: &str,
        is_mainline: bool,
        compass_deg: Option<f64>,
    ) -> Option<Self> {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            return None;
        }

        // Pattern 1: Talk to <NPC> in <Zone>
        if let Some(rest) = trimmed.strip_prefix("Talk to ") {
            let (npc, zone) = if let Some(idx) = rest.find(" in ") {
                let npc_part = rest[..idx].trim();
                let zone_part = rest[idx + 4..].trim();
                (npc_part, zone_part)
            } else {
                (rest.trim(), "")
            };
            return Some(Self {
                quest_title: title.to_string(),
                is_mainline,
                archetype: QuestArchetype::TalkToNpc,
                target_entity_or_landmark: npc.to_string(),
                target_zone: zone.to_string(),
                current_count: 0,
                required_count: 1,
                fallback_bearing_deg: compass_deg,
            });
        }

        // Pattern 2: Explore <Landmark> / Go to <Landmark>
        let explore_prefix = if trimmed.starts_with("Explore ") {
            Some("Explore ")
        } else if trimmed.starts_with("Go to ") {
            Some("Go to ")
        } else {
            None
        };
        if let Some(prefix) = explore_prefix {
            let rest = &trimmed[prefix.len()..];
            let (target, zone) = if let Some(idx) = rest.find(" in ") {
                (rest[..idx].trim(), rest[idx + 4..].trim())
            } else {
                (rest.trim(), "")
            };
            return Some(Self {
                quest_title: title.to_string(),
                is_mainline,
                archetype: QuestArchetype::ExploreLandmark,
                target_entity_or_landmark: target.to_string(),
                target_zone: zone.to_string(),
                current_count: 0,
                required_count: 1,
                fallback_bearing_deg: compass_deg,
            });
        }

        // Pattern 3: Defeat <Mob> and collect <N> <Item>
        if let Some(rest) = trimmed.strip_prefix("Defeat ") {
            if find_ignore_case(rest, " and collect ").is_some() {
                return Self::parse_tracker_line(title, trimmed, is_mainline, compass_deg);
            }

            // Pattern 4: Defeat <N> <Mob> in <Zone> or Defeat <Mob>
            let (target, zone) = if let Some(idx) = rest.find(" in ") {
                (rest[..idx].trim(), rest[idx + 4..].trim())
            } else {
                (rest.trim(), "")
            };

            let is_boss = title.to_lowercase().contains("tower")
                || target.to_lowercase().contains("boss")
                || target.to_lowercase().contains("kraken");
            let archetype = if is_boss {
                QuestArchetype::BossSigilInstance
            } else {
                QuestArchetype::DefeatCount
            };

            let (count, mob_name) = parse_count_and_name(target);
            return Some(Self {
                quest_title: title.to_string(),
                is_mainline,
                archetype,
                target_entity_or_landmark: mob_name.to_string(),
                target_zone: zone.to_string(),
                current_count: 0,
                required_count: count.max(1),
                fallback_bearing_deg: compass_deg,
            });
        }

        // Pattern 5: Collect <N> <Object> or Use <Device>
        if let Some(rest) = trimmed.strip_prefix("Collect ") {
            let (count, obj) = parse_count_and_name(rest);
            return Some(Self {
                quest_title: title.to_string(),
                is_mainline,
                archetype: QuestArchetype::InteractGather,
                target_entity_or_landmark: obj.to_string(),
                target_zone: String::new(),
                current_count: 0,
                required_count: count.max(1),
                fallback_bearing_deg: compass_deg,
            });
        }
        if trimmed.starts_with("Dump ")
            || trimmed.starts_with("Use ")
            || strip_prefix_ignore_case(trimmed, "Rescue ").is_some()
        {
            return Self::parse_tracker_line(title, trimmed, is_mainline, compass_deg);
        }

        None
    }

    /// Parses live or recorded Wizard101 tracker lines case-insensitively with optional trailing
    /// progress counts `(cur/req)` or `(cur of req)` and ` in <Zone>` suffixes across Tutorial-Endgame.
    pub fn parse_tracker_line(
        title: &str,
        line: &str,
        is_mainline: bool,
        compass_deg: Option<f64>,
    ) -> Option<Self> {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            return None;
        }

        let (body, progress) = strip_progress_fraction(trimmed);
        let (body_no_zone, zone) = split_trailing_zone(body);

        let build_fact = |archetype: QuestArchetype, target: &str, req: u32| Self {
            quest_title: title.to_string(),
            is_mainline,
            archetype,
            target_entity_or_landmark: target.trim().to_string(),
            target_zone: zone.to_string(),
            current_count: progress.map(|(cur, _)| cur).unwrap_or(0),
            required_count: progress
                .map(|(_, req_cnt)| req_cnt.max(1))
                .unwrap_or(req.max(1)),
            fallback_bearing_deg: compass_deg,
        };

        if let Some(rest) = strip_any_prefix_ignore_case(body_no_zone, &["Talk to ", "Speak to "]) {
            return Some(build_fact(QuestArchetype::TalkToNpc, rest, 1));
        }
        if let Some(target) = strip_prefix_ignore_case(body_no_zone, "Rescue ") {
            return Some(build_fact(QuestArchetype::UnresolvedInteraction, target, 1));
        }

        if let Some(rest) = strip_any_prefix_ignore_case(body_no_zone, &["Assault ", "Enter "]) {
            return Some(build_fact(QuestArchetype::BossSigilInstance, rest, 1));
        }

        if let Some(rest) = strip_any_prefix_ignore_case(
            body_no_zone,
            &["Explore ", "Go to ", "Find ", "Locate ", "Investigate "],
        ) {
            return Some(build_fact(QuestArchetype::ExploreLandmark, rest, 1));
        }

        if let Some(rest) = strip_prefix_ignore_case(body_no_zone, "Defeat ") {
            if let Some(collect_idx) = find_ignore_case(rest, " and collect ") {
                let mob = rest[..collect_idx].trim();
                let after_collect = rest[collect_idx + " and collect ".len()..].trim();
                let (count, item) = parse_count_and_name(after_collect);
                return Some(build_fact(
                    QuestArchetype::DefeatAndCollect,
                    &format!("{mob} / {item}"),
                    count,
                ));
            }

            let is_boss = is_boss_dungeon_text(title) || is_boss_dungeon_text(rest);
            let archetype = if is_boss {
                QuestArchetype::BossSigilInstance
            } else {
                QuestArchetype::DefeatCount
            };
            let (count, mob_name) = parse_count_and_name(rest);
            return Some(build_fact(archetype, mob_name, count));
        }

        if let Some(rest) = strip_prefix_ignore_case(body_no_zone, "Collect ") {
            let (count, obj) = parse_count_and_name(rest);
            return Some(build_fact(QuestArchetype::InteractGather, obj, count));
        }

        if let Some(rest) =
            strip_any_prefix_ignore_case(body_no_zone, &["Use ", "Dump ", "Examine ", "Destroy "])
        {
            let (count, obj) = parse_count_and_name(rest);
            if !obj.chars().any(char::is_alphabetic)
                || obj.split_whitespace().any(|word| {
                    ["and", "then", "or"]
                        .iter()
                        .any(|v| word.eq_ignore_ascii_case(v))
                })
                || progress.is_some_and(|(current, required)| required == 0 || current > required)
            {
                return None;
            }
            return Some(build_fact(QuestArchetype::InteractGather, obj, count));
        }

        None
    }
}

fn strip_progress_fraction(text: &str) -> (&str, Option<(u32, u32)>) {
    let trimmed = text.trim();
    if let Some(stripped) = trimmed.strip_suffix(')') {
        if let Some(open_idx) = stripped.rfind('(') {
            let inside = stripped[open_idx + 1..].trim();
            let parsed = if let Some((lhs, rhs)) = inside.split_once('/') {
                parse_pair(lhs, rhs)
            } else if let Some(of_idx) = find_ignore_case(inside, " of ") {
                parse_pair(&inside[..of_idx], &inside[of_idx + 4..])
            } else {
                None
            };
            if let Some(counts) = parsed {
                return (trimmed[..open_idx].trim(), Some(counts));
            }
        }
    }
    (trimmed, None)
}

fn parse_pair(lhs: &str, rhs: &str) -> Option<(u32, u32)> {
    let cur = lhs.trim().parse::<u32>().ok()?;
    let req = rhs.trim().parse::<u32>().ok()?;
    Some((cur, req))
}

fn split_trailing_zone(text: &str) -> (&str, &str) {
    if let Some(idx) = rfind_ignore_case(text, " in ") {
        let head = text[..idx].trim();
        let zone = text[idx + 4..].trim();
        if !head.is_empty() && !zone.is_empty() {
            return (head, zone);
        }
    }
    (text.trim(), "")
}

fn strip_prefix_ignore_case<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    if text.len() >= prefix.len()
        && text.is_char_boundary(prefix.len())
        && text[..prefix.len()].eq_ignore_ascii_case(prefix)
    {
        Some(&text[prefix.len()..])
    } else {
        None
    }
}

fn strip_any_prefix_ignore_case<'a>(text: &'a str, prefixes: &[&str]) -> Option<&'a str> {
    prefixes
        .iter()
        .find_map(|prefix| strip_prefix_ignore_case(text, prefix))
}

fn find_ignore_case(haystack: &str, needle: &str) -> Option<usize> {
    let lower_h = haystack.to_ascii_lowercase();
    let lower_n = needle.to_ascii_lowercase();
    lower_h.find(&lower_n)
}

fn rfind_ignore_case(haystack: &str, needle: &str) -> Option<usize> {
    let lower_h = haystack.to_ascii_lowercase();
    let lower_n = needle.to_ascii_lowercase();
    lower_h.rfind(&lower_n)
}

fn is_boss_dungeon_text(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    [
        "tower",
        "boss",
        "kraken",
        "palace",
        "citadel",
        "sanctum",
        "dungeon",
        "fortress",
        "shrine",
        "lair",
        "vault",
        "hold",
        "hall",
        "tomb",
        "pyramid",
        "spire",
        "cathedral",
        "gauntlet",
        "hideout",
        "basstille",
    ]
    .iter()
    .any(|kw| lower.contains(kw))
}

fn parse_count_and_name(input: &str) -> (u32, &str) {
    let trimmed = input.trim();
    if let Some(first_space) = trimmed.find(' ') {
        if let Ok(count) = trimmed[..first_space].parse::<u32>() {
            return (count, trimmed[first_space + 1..].trim());
        }
    }
    (1, trimmed)
}

/// Universal NPC Dialogue and Quest-Accept State Machine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum DialogueState {
    Idle,
    PromptVisible {
        prompt_text: String,
    },
    PagingDialogue {
        page_index: u32,
        dialogue_text: String,
    },
    QuestOffer {
        quest_title: String,
    },
    TurnInReward {
        quest_title: String,
    },
    /// `cooldown_ms` is data only: nothing in this module times it out, and only `finish_interaction` leaves the state.
    StuckBackoff {
        failed_attempts: u32,
        cooldown_ms: u64,
    },
}

/// Policy for quest acceptance. Currently has no effect: `on_dialogue_page` proposes Accept under both variants.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum QuestAcceptPolicy {
    AcceptMainlineOnly,
    AcceptAllInZone,
}

/// Universal dialogue state machine managing NPC conversation progression.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DialogueStateMachine {
    pub state: DialogueState,
    pub policy: QuestAcceptPolicy,
    pub failed_interact_count: u32,
    pub max_interact_retries: u32,
}

impl Default for DialogueStateMachine {
    fn default() -> Self {
        Self::new(QuestAcceptPolicy::AcceptAllInZone)
    }
}

impl DialogueStateMachine {
    pub fn new(policy: QuestAcceptPolicy) -> Self {
        Self {
            state: DialogueState::Idle,
            policy,
            failed_interact_count: 0,
            max_interact_retries: 3,
        }
    }

    /// Transitions to PromptVisible when the interact prompt ("Press X to Talk") is detected.
    pub fn on_prompt_detected(&mut self, text: impl Into<String>) {
        if self.state == DialogueState::Idle {
            self.state = DialogueState::PromptVisible {
                prompt_text: text.into(),
            };
        }
    }

    /// Emits intent to dispatch physical 'X' interact pulse.
    pub fn dispatch_interact(&mut self) -> Option<&'static str> {
        if let DialogueState::PromptVisible { .. } = self.state {
            self.state = DialogueState::PagingDialogue {
                page_index: 0,
                dialogue_text: String::new(),
            };
            self.failed_interact_count = 0;
            Some("PROPOSAL:Interact:X")
        } else {
            None
        }
    }

    /// Handles an incoming dialogue page.
    pub fn on_dialogue_page(
        &mut self,
        text: impl Into<String>,
        is_final: bool,
        is_reward: bool,
        quest_title: &str,
    ) -> Option<&'static str> {
        if let DialogueState::PagingDialogue {
            ref mut page_index,
            ref mut dialogue_text,
        } = self.state
        {
            if *page_index >= 25 {
                self.state = DialogueState::StuckBackoff {
                    failed_attempts: *page_index,
                    cooldown_ms: 3000,
                };
                return Some("PROPOSAL:Dialogue:Dismiss");
            }

            *dialogue_text = text.into();
            if is_final {
                if is_reward {
                    self.state = DialogueState::TurnInReward {
                        quest_title: quest_title.to_string(),
                    };
                    Some("PROPOSAL:Dialogue:Complete")
                } else {
                    self.state = DialogueState::QuestOffer {
                        quest_title: quest_title.to_string(),
                    };
                    match self.policy {
                        QuestAcceptPolicy::AcceptAllInZone => Some("PROPOSAL:Dialogue:Accept"),
                        QuestAcceptPolicy::AcceptMainlineOnly => Some("PROPOSAL:Dialogue:Accept"),
                    }
                }
            } else {
                *page_index += 1;
                Some("PROPOSAL:Dialogue:AdvanceSpace")
            }
        } else {
            None
        }
    }

    /// Handles an incoming dialogue page using a caller-supplied [`crate::quest_intent::VerifiedQuestAllowlist`]
    /// so quest acceptance is gated by real verified allowlist policy rather than an unconditional Accept.
    pub fn on_dialogue_page_with_allowlist(
        &mut self,
        text: impl Into<String>,
        is_final: bool,
        is_reward: bool,
        quest_title: &str,
        is_mainline: Option<bool>,
        initial_objective: Option<&str>,
        allowlist: &crate::quest_intent::VerifiedQuestAllowlist,
    ) -> Option<&'static str> {
        if !is_final || is_reward {
            return self.on_dialogue_page(text, is_final, is_reward, quest_title);
        }
        if let DialogueState::PagingDialogue {
            ref mut page_index,
            ref mut dialogue_text,
        } = self.state
        {
            if *page_index >= 25 {
                self.state = DialogueState::StuckBackoff {
                    failed_attempts: *page_index,
                    cooldown_ms: 3000,
                };
                return Some("PROPOSAL:Dialogue:Dismiss");
            }
            *dialogue_text = text.into();
            self.state = DialogueState::QuestOffer {
                quest_title: quest_title.to_string(),
            };
            match allowlist.evaluate_offer(quest_title, is_mainline, initial_objective) {
                crate::quest_intent::QuestOfferDecision::Accept => Some("PROPOSAL:Dialogue:Accept"),
                crate::quest_intent::QuestOfferDecision::Decline { .. } => {
                    Some("PROPOSAL:Dialogue:Decline")
                }
                crate::quest_intent::QuestOfferDecision::WithholdUnknown { .. } => {
                    Some("PROPOSAL:Dialogue:Dismiss")
                }
            }
        } else {
            None
        }
    }

    /// Pure-state timed backoff expiry check (no ambient clock): transitions `StuckBackoff`
    /// back to `Idle` only once `now_ms >= entered_ms + cooldown_ms`, remaining in backoff
    /// fail-closed on non-monotonic timestamps (`now_ms < entered_ms`).
    pub fn try_clear_backoff(&mut self, entered_ms: u64, now_ms: u64) -> bool {
        if let DialogueState::StuckBackoff {
            failed_attempts,
            cooldown_ms,
        } = self.state
        {
            let timer = crate::quest_intent::TimedStuckBackoff::enter(
                entered_ms,
                cooldown_ms,
                failed_attempts,
            );
            if timer.is_expired(now_ms) {
                self.finish_interaction();
                return true;
            }
        }
        false
    }

    /// Completes turn-in or acceptance, returning to Idle state.
    pub fn finish_interaction(&mut self) {
        self.state = DialogueState::Idle;
        self.failed_interact_count = 0;
    }

    /// Handles failed interact pulses, triggering stuck backoff if threshold exceeded. It only sets the state (from any
    /// state, including `Idle`); nothing retries, halts a behavior-tree leaf or re-queries the player's height.
    pub fn on_interact_failed(&mut self) -> bool {
        self.failed_interact_count += 1;
        if self.failed_interact_count >= self.max_interact_retries {
            self.state = DialogueState::StuckBackoff {
                failed_attempts: self.failed_interact_count,
                cooldown_ms: 2500,
            };
            true // Triggered backoff
        } else {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_talk_to_npc() {
        let fact = W101QuestFact::parse_from_text(
            "Trouble on Triton Avenue",
            "Talk to Susie Gryphonbane in Triton Avenue",
            true,
            Some(45.0),
        )
        .expect("Should parse talk archetype");

        assert_eq!(fact.archetype, QuestArchetype::TalkToNpc);
        assert_eq!(fact.target_entity_or_landmark, "Susie Gryphonbane");
        assert_eq!(fact.target_zone, "Triton Avenue");
        assert_eq!(fact.fallback_bearing_deg, Some(45.0));
    }

    #[test]
    fn test_parse_explore_landmark() {
        let fact = W101QuestFact::parse_from_text(
            "Haunted Towers",
            "Explore Haunted Towers in Triton Avenue",
            true,
            Some(180.0),
        )
        .expect("Should parse explore archetype");

        assert_eq!(fact.archetype, QuestArchetype::ExploreLandmark);
        assert_eq!(fact.target_entity_or_landmark, "Haunted Towers");
    }

    #[test]
    fn test_parse_defeat_count() {
        let fact = W101QuestFact::parse_from_text(
            "Menacing Minions",
            "Defeat 4 Scarlet Screamers in Triton Avenue",
            true,
            None,
        )
        .expect("Should parse defeat archetype");

        assert_eq!(fact.archetype, QuestArchetype::DefeatCount);
        assert_eq!(fact.target_entity_or_landmark, "Scarlet Screamers");
        assert_eq!(fact.required_count, 4);
    }

    #[test]
    fn test_parse_defeat_and_collect() {
        let fact = W101QuestFact::parse_from_text(
            "Bitter Harvest",
            "Defeat Rotting Fodder and collect 3 Luminescent Fungus",
            true,
            None,
        )
        .expect("Should parse defeat and collect archetype");

        assert_eq!(fact.archetype, QuestArchetype::DefeatAndCollect);
        assert_eq!(
            fact.target_entity_or_landmark,
            "Rotting Fodder / Luminescent Fungus"
        );
        assert_eq!(fact.required_count, 3);
    }

    #[test]
    fn test_parse_boss_sigil_instance() {
        let fact = W101QuestFact::parse_from_text(
            "Storm the Tower",
            "Defeat the Kraken",
            true,
            Some(90.0),
        )
        .expect("Should parse boss sigil archetype");

        assert_eq!(fact.archetype, QuestArchetype::BossSigilInstance);
        assert_eq!(fact.target_entity_or_landmark, "the Kraken");
    }

    #[test]
    fn test_dialogue_state_machine_full_flow() {
        let mut dsm = DialogueStateMachine::new(QuestAcceptPolicy::AcceptAllInZone);
        assert_eq!(dsm.state, DialogueState::Idle);

        dsm.on_prompt_detected("Press X to Talk to Susie");
        assert!(matches!(dsm.state, DialogueState::PromptVisible { .. }));

        let intent = dsm.dispatch_interact().unwrap();
        assert_eq!(intent, "PROPOSAL:Interact:X");
        assert!(matches!(
            dsm.state,
            DialogueState::PagingDialogue { page_index: 0, .. }
        ));

        // Advance 1 page
        let p1 = dsm
            .on_dialogue_page(
                "Greetings young wizard!",
                false,
                false,
                "Trouble on Triton Avenue",
            )
            .unwrap();
        assert_eq!(p1, "PROPOSAL:Dialogue:AdvanceSpace");
        assert!(matches!(
            dsm.state,
            DialogueState::PagingDialogue { page_index: 1, .. }
        ));

        // Final page: quest offer
        let offer = dsm
            .on_dialogue_page("Will you help us?", true, false, "Trouble on Triton Avenue")
            .unwrap();
        assert_eq!(offer, "PROPOSAL:Dialogue:Accept");
        assert!(matches!(dsm.state, DialogueState::QuestOffer { .. }));

        dsm.finish_interaction();
        assert_eq!(dsm.state, DialogueState::Idle);
    }

    #[test]
    fn test_dialogue_state_machine_stuck_backoff() {
        let mut dsm = DialogueStateMachine::new(QuestAcceptPolicy::AcceptAllInZone);
        assert!(!dsm.on_interact_failed());
        assert!(!dsm.on_interact_failed());
        // 3rd failure triggers backoff
        assert!(dsm.on_interact_failed());
        assert!(matches!(
            dsm.state,
            DialogueState::StuckBackoff {
                failed_attempts: 3,
                cooldown_ms: 2500
            }
        ));
    }

    #[test]
    fn test_parse_collect_and_use_are_interact_gather() {
        let collect = W101QuestFact::parse_from_text(
            "Candle Hunt",
            "Collect 3 Haunted Candles",
            false,
            Some(270.0),
        )
        .expect("Should parse collect as interact/gather");
        assert_eq!(collect.archetype, QuestArchetype::InteractGather);
        assert_eq!(collect.target_entity_or_landmark, "Haunted Candles");
        assert_eq!(collect.required_count, 3);
        assert_eq!(collect.current_count, 0);
        assert!(!collect.is_mainline);
        assert_eq!(collect.fallback_bearing_deg, Some(270.0));

        let device =
            W101QuestFact::parse_from_text("Old Machine", "Use Ancient Device", true, None)
                .expect("Should parse use as interact/gather");
        assert_eq!(device.archetype, QuestArchetype::InteractGather);
        assert_eq!(device.target_entity_or_landmark, "Ancient Device");
        assert_eq!(device.required_count, 1);
    }

    #[test]
    fn test_parse_go_to_is_explore_and_unknown_wording_yields_no_fact() {
        let go_to = W101QuestFact::parse_from_text(
            "Gate Work",
            "Go to Galvanost Tower in Triton Avenue",
            true,
            None,
        )
        .expect("Should parse go-to as explore");
        assert_eq!(go_to.archetype, QuestArchetype::ExploreLandmark);
        assert_eq!(go_to.target_entity_or_landmark, "Galvanost Tower");
        assert_eq!(go_to.target_zone, "Triton Avenue");

        // Unrecognised or differently cased wording yields no fact, so a compass bearing passed with the line is
        // dropped rather than used as a fallback.
        for line in ["Visit Mr Lincoln", "talk to Susie Gryphonbane", "", "   "] {
            assert!(
                W101QuestFact::parse_from_text("Q", line, true, Some(123.0)).is_none(),
                "{line:?} must not parse"
            );
        }
    }

    #[test]
    fn test_reward_page_proposes_complete_and_interact_needs_a_prompt() {
        let mut dsm = DialogueStateMachine::new(QuestAcceptPolicy::AcceptAllInZone);
        // No prompt has been detected yet, so there is nothing to interact with.
        assert_eq!(dsm.dispatch_interact(), None);

        dsm.on_prompt_detected("Press X to Talk");
        dsm.dispatch_interact().expect("prompt is visible");
        let intent = dsm.on_dialogue_page("Here is your reward!", true, true, "Menacing Minions");
        assert_eq!(intent, Some("PROPOSAL:Dialogue:Complete"));
        assert_eq!(
            dsm.state,
            DialogueState::TurnInReward {
                quest_title: "Menacing Minions".to_string()
            }
        );
    }

    #[test]
    fn test_dialogue_paging_backs_off_after_25_pages() {
        let mut dsm = DialogueStateMachine::new(QuestAcceptPolicy::AcceptAllInZone);
        dsm.on_prompt_detected("Press X to Talk");
        dsm.dispatch_interact().expect("prompt is visible");
        for _ in 0..25 {
            assert_eq!(
                dsm.on_dialogue_page("page", false, false, "Q"),
                Some("PROPOSAL:Dialogue:AdvanceSpace")
            );
        }
        // A 26th page is treated as a stuck dialogue: dismiss and back off for 3 s.
        assert_eq!(
            dsm.on_dialogue_page("page", false, false, "Q"),
            Some("PROPOSAL:Dialogue:Dismiss")
        );
        assert_eq!(
            dsm.state,
            DialogueState::StuckBackoff {
                failed_attempts: 25,
                cooldown_ms: 3000
            }
        );
    }

    #[test]
    fn test_parse_tracker_line_covers_tutorial_to_endgame_objectives() {
        let tut = W101QuestFact::parse_tracker_line(
            "Opening Ceremonies",
            "Talk to Merle Ambrose",
            true,
            None,
        )
        .expect("Tutorial Talk to");
        assert_eq!(tut.archetype, QuestArchetype::TalkToNpc);
        assert_eq!(tut.target_entity_or_landmark, "Merle Ambrose");
        assert_eq!(tut.target_zone, "");

        let arc1 = W101QuestFact::parse_tracker_line(
            "Privateer Patrol",
            "Defeat 4 Skeletal Pirates in Triton Avenue (2/4)",
            true,
            Some(90.0),
        )
        .expect("Arc 1 progress defeat");
        assert_eq!(arc1.archetype, QuestArchetype::DefeatCount);
        assert_eq!(arc1.target_entity_or_landmark, "Skeletal Pirates");
        assert_eq!(arc1.target_zone, "Triton Avenue");
        assert_eq!(arc1.current_count, 2);
        assert_eq!(arc1.required_count, 4);

        let arc2 = W101QuestFact::parse_tracker_line(
            "Horn Hunt",
            "Defeat Greyhorn Mercenaries and Collect 3 Horns in Savannah (1/3)",
            true,
            None,
        )
        .expect("Arc 2 defeat and collect in zone");
        assert_eq!(arc2.archetype, QuestArchetype::DefeatAndCollect);
        assert_eq!(
            arc2.target_entity_or_landmark,
            "Greyhorn Mercenaries / Horns"
        );
        assert_eq!(arc2.target_zone, "Savannah");
        assert_eq!(arc2.current_count, 1);
        assert_eq!(arc2.required_count, 3);

        let polaris_talk = W101QuestFact::parse_tracker_line(
            "Polaris Diplomacy",
            "Talk To Red Rosa in Walruskberg",
            true,
            None,
        )
        .expect("Polaris case-insensitive Talk To");
        assert_eq!(polaris_talk.archetype, QuestArchetype::TalkToNpc);
        assert_eq!(polaris_talk.target_entity_or_landmark, "Red Rosa");
        assert_eq!(polaris_talk.target_zone, "Walruskberg");

        let polaris_assault = W101QuestFact::parse_tracker_line(
            "Storming the Palace",
            "Assault the Imperial Palace in Walruskberg",
            true,
            None,
        )
        .expect("Polaris Assault dungeon");
        assert_eq!(polaris_assault.archetype, QuestArchetype::BossSigilInstance);
        assert_eq!(
            polaris_assault.target_entity_or_landmark,
            "the Imperial Palace"
        );
        assert_eq!(polaris_assault.target_zone, "Walruskberg");

        let wallaru_enter = W101QuestFact::parse_tracker_line(
            "Final Dream",
            "Enter Nightmare in The Dreaming",
            true,
            None,
        )
        .expect("Arc 4 Enter dungeon");
        assert_eq!(wallaru_enter.archetype, QuestArchetype::BossSigilInstance);
        assert_eq!(wallaru_enter.target_entity_or_landmark, "Nightmare");
        assert_eq!(wallaru_enter.target_zone, "The Dreaming");
    }

    #[test]
    fn test_dialogue_allowlist_policy_and_timed_backoff_clear() {
        let allowlist =
            crate::quest_intent::VerifiedQuestAllowlist::mainline_and_titles(["Prospector Zeke"]);
        let mut dsm = DialogueStateMachine::new(QuestAcceptPolicy::AcceptMainlineOnly);
        dsm.on_prompt_detected("Press X to Talk");
        assert_eq!(dsm.dispatch_interact(), Some("PROPOSAL:Interact:X"));

        // Unlisted side quest is declined rather than unconditionally accepted.
        let declined = dsm.on_dialogue_page_with_allowlist(
            "Will you help?",
            true,
            false,
            "Random Side Quest",
            Some(false),
            Some("Talk To Penny in Olde Town"),
            &allowlist,
        );
        assert_eq!(declined, Some("PROPOSAL:Dialogue:Decline"));

        // Allowlisted quest is accepted cleanly.
        dsm.finish_interaction();
        dsm.on_prompt_detected("Press X to Talk");
        let _ = dsm.dispatch_interact();
        let accepted = dsm.on_dialogue_page_with_allowlist(
            "Find the Smiths!",
            true,
            false,
            "Prospector Zeke",
            Some(false),
            Some("Find Smith in Wizard City (0 of 10)"),
            &allowlist,
        );
        assert_eq!(accepted, Some("PROPOSAL:Dialogue:Accept"));

        // Pure-state timed backoff holds until cooldown_ms elapses and clears cleanly after.
        dsm.finish_interaction();
        assert!(!dsm.on_interact_failed());
        assert!(!dsm.on_interact_failed());
        assert!(dsm.on_interact_failed());
        assert!(matches!(dsm.state, DialogueState::StuckBackoff { .. }));
        assert!(!dsm.try_clear_backoff(1_000, 999));
        assert!(!dsm.try_clear_backoff(1_000, 3_499));
        assert!(dsm.try_clear_backoff(1_000, 3_500));
        assert_eq!(dsm.state, DialogueState::Idle);
    }
}
