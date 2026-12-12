#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! `quest_intent`: Unified Wizard101 quest-objective fact vocabulary, allowlist-driven accept
//! policy gate, and pure-state timed backoff (`PROP-W101-FETCH-QUEST-LOOP-01`, Slice F1).
//!
//! # Component Ownership & Safety Invariants
//! - **Data-Only Interpretation (`Facts != Authority != Actions`):** [`W101QuestIntent::parse`]
//!   mirrors `ProjectMaelstrom/ProjectMaelstrom/Utilities/W101QuestIntent.cs` field-for-field
//!   (`action`, `target`, `area`, `enemy`, `item`, `current_count`, `required_count`,
//!   `unsupported_reason`, `execution_key`, `execution_needs`, `arrival_only`). A recognized verb
//!   identifies an execution need only — never a qualified routine, catalog identity, or
//!   permission to dispatch physical input.
//! - **Fail-Closed Parsing:** Empty, overlong (`> 256` UTF-16 units), control-character,
//!   ambiguous-area, unsupported-count, or unknown-verb lines ALWAYS produce
//!   [`W101QuestIntentAction::Unknown`] with an explicit `unsupported_reason` code.
//! - **Real Allowlist-Driven Accept Gate:** [`VerifiedQuestAllowlist`] evaluates candidate quest
//!   offers against caller-supplied verified titles/archetypes instead of an internal constant or
//!   no-op policy, failing closed (`Decline` or `WithholdUnknown`) whenever evidence is missing.
//! - **Zero Ambient Clocks (`kernel` ring `0/0/0/0`):** [`TimedStuckBackoff`] tracks cooldown
//!   expiry strictly from caller-supplied monotonic timestamps (`entered_ms`, `now_ms`), staying
//!   held fail-closed on non-monotonic timestamps (`now_ms < entered_ms`).

use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "w101.quest.intent-gate",
        inputs: &["objective-text", "quest-allowlist"],
        outputs: &["quest-fact", "offer-decision"],
        subscribes: &[
            maelstrom_core::data_service::DataTopic::Intent,
            maelstrom_core::data_service::DataTopic::Governance,
        ],
        publishes: &[],
    }],
    calls: &[],
};

use alloc::collections::BTreeSet;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

use crate::quest_interpreter::{QuestArchetype, W101QuestFact};

/// Maximum objective string length in UTF-16 code units, matching `W101QuestIntent.cs`.
pub const MAXIMUM_OBJECTIVE_LENGTH: usize = 256;

/// Maximum accepted required progress count in `(current of required)` suffixes, matching
/// `W101QuestIntent.cs` (`required is < 1 or > 10000`).
pub const MAXIMUM_REQUIRED_COUNT: u32 = 10_000;

/// Canonical quest-objective action verb matching `W101QuestIntentAction` in C#.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum W101QuestIntentAction {
    /// Unrecognized, malformed, or unsupported objective line (fail-closed).
    Unknown,
    /// `"Go To <target> in <area>"` — stops at verified destination arrival only.
    Destination,
    /// `"Explore <target> in <area>"`
    Explore,
    /// `"Talk To <target> in <area>"`
    Talk,
    /// `"Defeat <enemy> in <area>"`
    Defeat,
    /// `"Collect <item> in <area>"`
    Collect,
    /// `"Defeat <enemy> and Collect <item> in <area>"`
    DefeatAndCollect,
    /// `"Find <item> in <area>"` (advisory pointer only; no execution key).
    Find,
    /// `"Assault <target> in <area>"`
    Assault,
    /// `"Use <object> in <area>"` or `"Dump <object> in <area>"`
    UseObject,
    /// `"Rescue <target> in <area>"` (advisory only; no execution key).
    Rescue,
}

const VERB_PREFIXES: &[(&str, W101QuestIntentAction)] = &[
    ("Go To ", W101QuestIntentAction::Destination),
    ("Explore ", W101QuestIntentAction::Explore),
    ("Assault ", W101QuestIntentAction::Assault),
    ("Talk To ", W101QuestIntentAction::Talk),
    ("Rescue ", W101QuestIntentAction::Rescue),
    ("Dump ", W101QuestIntentAction::UseObject),
    ("Use ", W101QuestIntentAction::UseObject),
    ("Defeat ", W101QuestIntentAction::Defeat),
    ("Collect ", W101QuestIntentAction::Collect),
    ("Find ", W101QuestIntentAction::Find),
];

const COUNT_PREFIX_WORDS: &[&str] = &[
    "a",
    "an",
    "all",
    "some",
    "one",
    "two",
    "three",
    "four",
    "five",
    "six",
    "seven",
    "eight",
    "nine",
    "ten",
    "eleven",
    "twelve",
    "thirteen",
    "fourteen",
    "fifteen",
    "sixteen",
    "seventeen",
    "eighteen",
    "nineteen",
    "twenty",
];

/// Data-only interpretation of one tracked Wizard101 objective line, aligned 1:1 with
/// `ProjectMaelstrom/ProjectMaelstrom/Utilities/W101QuestIntent.cs`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct W101QuestIntent {
    /// Recognized action verb, or [`W101QuestIntentAction::Unknown`] on any rejection.
    pub action: W101QuestIntentAction,
    /// Parsed target segment before `" in "` (or `None` when `Unknown`).
    pub target: Option<String>,
    /// Parsed area segment after `" in "` (or `None` when `Unknown`).
    pub area: Option<String>,
    /// Original raw objective text when length `<= MAXIMUM_OBJECTIVE_LENGTH`.
    pub raw_objective: Option<String>,
    /// Explicit machine-readable rejection code when `action == Unknown`.
    pub unsupported_reason: Option<String>,
    /// Enemy name for `Defeat` and `DefeatAndCollect` objectives.
    pub enemy: Option<String>,
    /// Item name for `Collect`, `Find`, and `DefeatAndCollect` objectives.
    pub item: Option<String>,
    /// Current progress count from optional `(current of required)` suffix.
    pub current_count: Option<u32>,
    /// Required progress count from optional `(current of required)` suffix.
    pub required_count: Option<u32>,
}

impl W101QuestIntent {
    fn unknown(objective: &str, reason: &str) -> Self {
        let keep_raw = objective.encode_utf16().count() <= MAXIMUM_OBJECTIVE_LENGTH;
        Self {
            action: W101QuestIntentAction::Unknown,
            target: None,
            area: None,
            raw_objective: keep_raw.then(|| objective.to_string()),
            unsupported_reason: Some(reason.to_string()),
            enemy: None,
            item: None,
            current_count: None,
            required_count: None,
        }
    }

    /// Returns `true` when `objective` begins with a `Use` or `Dump` object-objective verb.
    #[must_use]
    pub fn starts_object_objective(text: &str) -> bool {
        let normalized = normalize_words(text);
        let probe = format!("{normalized} ");
        read_verb(&probe)
            .map(|(_, action)| action == W101QuestIntentAction::UseObject)
            .unwrap_or(false)
    }

    /// Returns `true` when `action` is not [`W101QuestIntentAction::Unknown`].
    #[must_use]
    pub const fn is_recognized(&self) -> bool {
        !matches!(self.action, W101QuestIntentAction::Unknown)
    }

    /// Advisory registry lookup hint matching `W101QuestIntent.ExecutionKey` in C#.
    /// `Unknown`, `Find`, and `Rescue` have no execution key (`None`).
    #[must_use]
    pub const fn execution_key(&self) -> Option<&'static str> {
        match self.action {
            W101QuestIntentAction::Destination | W101QuestIntentAction::Explore => Some("navigate"),
            W101QuestIntentAction::Talk | W101QuestIntentAction::UseObject => Some("interact"),
            W101QuestIntentAction::Defeat => Some("combat"),
            W101QuestIntentAction::Collect => Some("collect"),
            W101QuestIntentAction::DefeatAndCollect => Some("combat-collect"),
            W101QuestIntentAction::Assault => Some("dungeon"),
            W101QuestIntentAction::Unknown
            | W101QuestIntentAction::Find
            | W101QuestIntentAction::Rescue => None,
        }
    }

    /// Potential prerequisite capability hints matching `W101QuestIntent.ExecutionNeeds` in C#.
    #[must_use]
    pub const fn execution_needs(&self) -> &'static [&'static str] {
        match self.action {
            W101QuestIntentAction::Destination | W101QuestIntentAction::Explore => &["navigate"],
            W101QuestIntentAction::Talk | W101QuestIntentAction::UseObject => {
                &["navigate", "interact"]
            }
            W101QuestIntentAction::Defeat => &["navigate", "combat"],
            W101QuestIntentAction::Collect => &["navigate", "collect"],
            W101QuestIntentAction::DefeatAndCollect => &["navigate", "combat", "collect"],
            W101QuestIntentAction::Find => &["find-pointer"],
            W101QuestIntentAction::Assault => &["navigate", "interact", "combat"],
            W101QuestIntentAction::Unknown | W101QuestIntentAction::Rescue => &[],
        }
    }

    /// Returns `true` for `Go To` plans that stop strictly upon verified destination arrival.
    #[must_use]
    pub const fn arrival_only(&self) -> bool {
        matches!(self.action, W101QuestIntentAction::Destination)
    }

    /// Parses one objective string using the exact grammar and fail-closed rejection codes of
    /// `ProjectMaelstrom/ProjectMaelstrom/Utilities/W101QuestIntent.cs::Parse`.
    #[must_use]
    pub fn parse(objective: &str) -> Self {
        if objective.encode_utf16().count() > MAXIMUM_OBJECTIVE_LENGTH {
            return Self::unknown(objective, "objective-too-long");
        }
        if objective.trim().is_empty() {
            return Self::unknown(objective, "missing-objective");
        }
        if objective
            .chars()
            .any(|c| (c.is_control() && c != '\t') || c == '\u{2028}' || c == '\u{2029}')
        {
            return Self::unknown(objective, "invalid-objective-text");
        }

        let mut text = normalize_words(objective);
        if text.ends_with('.') {
            text.pop();
        }

        let mut current_count: Option<u32> = None;
        let mut required_count: Option<u32> = None;
        if let Some(count_start) = text.rfind(" (") {
            if !text.ends_with(')') {
                return Self::unknown(objective, "unsupported-count");
            }
            let inner = &text[count_start + 2..text.len() - 1];
            let parts: Vec<&str> = inner.split(' ').collect();
            let valid_digits =
                |v: &str| !v.is_empty() && v.len() <= 5 && v.chars().all(|c| c.is_ascii_digit());
            if parts.len() != 3
                || !parts[1].eq_ignore_ascii_case("of")
                || !valid_digits(parts[0])
                || !valid_digits(parts[2])
            {
                return Self::unknown(objective, "unsupported-count");
            }
            let Ok(cur) = parts[0].parse::<u32>() else {
                return Self::unknown(objective, "unsupported-count");
            };
            let Ok(req) = parts[2].parse::<u32>() else {
                return Self::unknown(objective, "unsupported-count");
            };
            if !(1..=MAXIMUM_REQUIRED_COUNT).contains(&req) || cur > req {
                return Self::unknown(objective, "unsupported-count");
            }
            current_count = Some(cur);
            required_count = Some(req);
            text.truncate(count_start);
            if text.ends_with('.') {
                text.pop();
            }
        }

        let Some((prefix, verb_action)) = read_verb(&text) else {
            return Self::unknown(objective, "unsupported-verb");
        };
        let body = &text[prefix.len()..];
        let Some(separator) = find_ascii_ignore_case(body, " in ") else {
            return Self::unknown(objective, "missing-target-or-area");
        };
        if separator < 1 || separator + 4 >= body.len() {
            return Self::unknown(objective, "missing-target-or-area");
        }
        if find_ascii_ignore_case(&body[separator + 4..], " in ").is_some() {
            return Self::unknown(objective, "ambiguous-area");
        }

        let target = &body[..separator];
        let area = &body[separator + 4..];
        let mut action = verb_action;
        let mut enemy: Option<&str> = if action == W101QuestIntentAction::Defeat {
            Some(target)
        } else {
            None
        };
        let mut item: Option<&str> = if matches!(
            action,
            W101QuestIntentAction::Collect | W101QuestIntentAction::Find
        ) {
            Some(target)
        } else {
            None
        };

        if action == W101QuestIntentAction::Defeat {
            if let Some(collect_at) = find_ascii_ignore_case(target, " and Collect ") {
                enemy = Some(&target[..collect_at]);
                item = Some(&target[collect_at + 13..]);
                action = W101QuestIntentAction::DefeatAndCollect;
            }
        }

        let counted = matches!(
            action,
            W101QuestIntentAction::Defeat
                | W101QuestIntentAction::Collect
                | W101QuestIntentAction::DefeatAndCollect
                | W101QuestIntentAction::Find
                | W101QuestIntentAction::UseObject
        );
        if current_count.is_some() && !counted {
            return Self::unknown(objective, "unsupported-count");
        }
        if counted
            && (target.chars().any(char::is_numeric)
                || area.chars().any(char::is_numeric)
                || enemy.is_some_and(has_count_prefix)
                || item.is_some_and(has_count_prefix))
        {
            return Self::unknown(objective, "unsupported-count");
        }

        let names_ok = is_valid_name(area)
            && if action == W101QuestIntentAction::DefeatAndCollect {
                enemy.is_some_and(is_valid_name) && item.is_some_and(is_valid_name)
            } else {
                is_valid_name(target)
            };
        if !names_ok {
            return Self::unknown(objective, "unsupported-name-or-compound-objective");
        }

        Self {
            action,
            target: Some(target.to_string()),
            area: Some(area.to_string()),
            raw_objective: Some(objective.to_string()),
            unsupported_reason: None,
            enemy: enemy.map(str::to_string),
            item: item.map(str::to_string),
            current_count,
            required_count,
        }
    }

    /// Maps this parsed intent into a [`W101QuestFact`] preserving the canonical quest archetypes.
    /// Returns `None` when `self.action == W101QuestIntentAction::Unknown`.
    #[must_use]
    pub fn to_quest_fact(
        &self,
        quest_title: &str,
        is_mainline: bool,
        compass_deg: Option<f64>,
    ) -> Option<W101QuestFact> {
        let archetype = match self.action {
            W101QuestIntentAction::Unknown => return None,
            W101QuestIntentAction::Talk => QuestArchetype::TalkToNpc,
            W101QuestIntentAction::Destination
            | W101QuestIntentAction::Explore
            | W101QuestIntentAction::Find => QuestArchetype::ExploreLandmark,
            W101QuestIntentAction::Defeat => QuestArchetype::DefeatCount,
            W101QuestIntentAction::DefeatAndCollect => QuestArchetype::DefeatAndCollect,
            W101QuestIntentAction::Collect | W101QuestIntentAction::UseObject => {
                QuestArchetype::InteractGather
            }
            W101QuestIntentAction::Assault => QuestArchetype::BossSigilInstance,
            W101QuestIntentAction::Rescue => QuestArchetype::UnresolvedInteraction,
        };
        let target_str = match self.action {
            W101QuestIntentAction::DefeatAndCollect => {
                let e = self.enemy.as_deref().unwrap_or("");
                let i = self.item.as_deref().unwrap_or("");
                format!("{e} / {i}")
            }
            _ => self.target.clone().unwrap_or_default(),
        };
        Some(W101QuestFact {
            quest_title: quest_title.to_string(),
            is_mainline,
            archetype,
            target_entity_or_landmark: target_str,
            target_zone: self.area.clone().unwrap_or_default(),
            current_count: self.current_count.unwrap_or(0),
            required_count: self.required_count.unwrap_or(1).max(1),
            fallback_bearing_deg: compass_deg,
        })
    }
}

/// Decision emitted by [`VerifiedQuestAllowlist::evaluate_offer`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum QuestOfferDecision {
    /// Offer matched the caller-supplied verified policy and may be proposed for acceptance.
    Accept,
    /// Offer is explicitly outside the allowlist or mainline restriction.
    Decline {
        /// Human-readable reason explaining why the offer was declined.
        reason: String,
    },
    /// Offer metadata or objective is blank/unrecognized; withheld fail-closed.
    WithholdUnknown {
        /// Human-readable reason explaining what evidence was missing.
        reason: String,
    },
}

/// Caller-supplied, verified quest-acceptance allowlist replacing the former no-op policy.
///
/// Fails closed: a default allowlist has `allow_mainline = false` and zero titles, so nothing is
/// accepted unless explicitly permitted by the caller or owner scope.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct VerifiedQuestAllowlist {
    /// Exact normalized quest titles explicitly verified for acceptance.
    pub allowed_titles: BTreeSet<String>,
    /// Whether verified mainline quests may be accepted without listing every title individually.
    pub allow_mainline: bool,
    /// When `true`, requires the quest's first objective (when supplied) to parse cleanly as a
    /// bounded fetch-compatible action (`Talk`, `Destination`, `Explore`, `Collect`, `UseObject`).
    pub require_fetch_compatible_intent: bool,
}

impl VerifiedQuestAllowlist {
    /// Creates an allowlist permitting mainline quests plus any explicitly listed titles.
    #[must_use]
    pub fn mainline_and_titles<I, S>(titles: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let allowed_titles = titles
            .into_iter()
            .map(|s| normalize_words(s.as_ref()).to_ascii_lowercase())
            .filter(|s| !s.is_empty())
            .collect();
        Self {
            allowed_titles,
            allow_mainline: true,
            require_fetch_compatible_intent: false,
        }
    }

    /// Evaluates a candidate quest offer fail-closed against this allowlist.
    #[must_use]
    pub fn evaluate_offer(
        &self,
        quest_title: &str,
        is_mainline: Option<bool>,
        initial_objective: Option<&str>,
    ) -> QuestOfferDecision {
        let normalized_title = normalize_words(quest_title);
        if normalized_title.is_empty() {
            return QuestOfferDecision::WithholdUnknown {
                reason: "blank quest title".to_string(),
            };
        }

        if self.require_fetch_compatible_intent {
            let Some(obj_line) = initial_objective else {
                return QuestOfferDecision::WithholdUnknown {
                    reason: "missing initial objective for fetch-compatibility check".to_string(),
                };
            };
            let intent = W101QuestIntent::parse(obj_line);
            let fetch_ok = matches!(
                intent.action,
                W101QuestIntentAction::Talk
                    | W101QuestIntentAction::Destination
                    | W101QuestIntentAction::Explore
                    | W101QuestIntentAction::Collect
                    | W101QuestIntentAction::UseObject
            );
            if !fetch_ok {
                return QuestOfferDecision::Decline {
                    reason: format!(
                        "objective action {:?} is outside fetch-quest scope ({})",
                        intent.action,
                        intent
                            .unsupported_reason
                            .as_deref()
                            .unwrap_or("non-fetch-archetype")
                    ),
                };
            }
        }

        let key = normalized_title.to_ascii_lowercase();
        if self.allowed_titles.contains(&key) {
            return QuestOfferDecision::Accept;
        }
        match is_mainline {
            Some(true) if self.allow_mainline => QuestOfferDecision::Accept,
            Some(true) => QuestOfferDecision::Decline {
                reason: "mainline acceptance disabled by allowlist".to_string(),
            },
            Some(false) => QuestOfferDecision::Decline {
                reason: format!("side quest '{normalized_title}' is not in verified allowlist"),
            },
            None => QuestOfferDecision::WithholdUnknown {
                reason: format!(
                    "quest '{normalized_title}' is not allowlisted and mainline status is unknown"
                ),
            },
        }
    }
}

/// Pure-state timed backoff helper (`kernel` ring: zero ambient clocks).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimedStuckBackoff {
    /// Caller-supplied monotonic timestamp (`ms`) when backoff was entered.
    pub entered_ms: u64,
    /// Required cooldown duration (`ms`) before backoff may clear.
    pub cooldown_ms: u64,
    /// Number of consecutive failures that triggered this backoff.
    pub failed_attempts: u32,
}

impl TimedStuckBackoff {
    /// Creates a new timed backoff anchored at `entered_ms`.
    #[must_use]
    pub const fn enter(entered_ms: u64, cooldown_ms: u64, failed_attempts: u32) -> Self {
        Self {
            entered_ms,
            cooldown_ms,
            failed_attempts,
        }
    }

    /// Returns `true` only when `now_ms >= entered_ms` and at least `cooldown_ms` have elapsed.
    /// Non-monotonic timestamps (`now_ms < entered_ms`) stay held fail-closed (`false`).
    #[must_use]
    pub const fn is_expired(&self, now_ms: u64) -> bool {
        if now_ms < self.entered_ms {
            return false;
        }
        now_ms.saturating_sub(self.entered_ms) >= self.cooldown_ms
    }

    /// Remaining cooldown in milliseconds (`cooldown_ms` if `now_ms < entered_ms`).
    #[must_use]
    pub const fn remaining_ms(&self, now_ms: u64) -> u64 {
        if now_ms < self.entered_ms {
            return self.cooldown_ms;
        }
        self.cooldown_ms
            .saturating_sub(now_ms.saturating_sub(self.entered_ms))
    }
}

fn normalize_words(text: &str) -> String {
    text.split_whitespace().collect::<Vec<&str>>().join(" ")
}

fn read_verb(text: &str) -> Option<(&'static str, W101QuestIntentAction)> {
    VERB_PREFIXES.iter().copied().find(|(prefix, _)| {
        text.len() >= prefix.len()
            && text.is_char_boundary(prefix.len())
            && text[..prefix.len()].eq_ignore_ascii_case(prefix)
    })
}

fn find_ascii_ignore_case(haystack: &str, needle: &str) -> Option<usize> {
    if needle.is_empty() || needle.len() > haystack.len() {
        return None;
    }
    let h_bytes = haystack.as_bytes();
    let n_bytes = needle.as_bytes();
    for i in 0..=(h_bytes.len() - n_bytes.len()) {
        if haystack.is_char_boundary(i)
            && haystack.is_char_boundary(i + n_bytes.len())
            && h_bytes[i..i + n_bytes.len()].eq_ignore_ascii_case(n_bytes)
        {
            return Some(i);
        }
    }
    None
}

fn has_count_prefix(target: &str) -> bool {
    let first = target.split(' ').next().unwrap_or("");
    COUNT_PREFIX_WORDS
        .iter()
        .any(|w| first.eq_ignore_ascii_case(w))
}

/// Stricter than the C# `Name` check in two places: non-ASCII digits are refused, and the only
/// combining marks accepted are U+0300..U+036F.
fn is_valid_name(value: &str) -> bool {
    // `char::is_numeric` also covers superscripts, fractions and numeral signs, which C# refuses.
    let letter = |c: char| c.is_alphabetic() && !c.is_numeric();
    if !value.chars().any(letter) {
        return false;
    }
    let chars_ok = value.chars().all(|c| {
        letter(c)
            || c.is_ascii_digit()
            || matches!(c, ' ' | '\'' | '\u{2019}' | '-' | '.')
            || ('\u{0300}'..='\u{036F}').contains(&c)
    });
    if !chars_ok {
        return false;
    }
    !value.split(' ').any(|word| {
        word.eq_ignore_ascii_case("then")
            || word.eq_ignore_ascii_case("and")
            || word.eq_ignore_ascii_case("or")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_canonical_verbs_and_matches_csharp_fields() {
        let talk = W101QuestIntent::parse("  Talk   To  Merle Ambrose  in  The Commons. ");
        assert_eq!(talk.action, W101QuestIntentAction::Talk);
        assert_eq!(talk.target.as_deref(), Some("Merle Ambrose"));
        assert_eq!(talk.area.as_deref(), Some("The Commons"));
        assert_eq!(talk.execution_key(), Some("interact"));
        assert_eq!(talk.execution_needs(), &["navigate", "interact"]);
        assert!(!talk.arrival_only());

        let goto = W101QuestIntent::parse("Go To Ravenwood in Wizard City");
        assert_eq!(goto.action, W101QuestIntentAction::Destination);
        assert!(goto.arrival_only());
        assert_eq!(goto.execution_key(), Some("navigate"));

        let compound = W101QuestIntent::parse(
            "Defeat Rotting Fodder and Collect Ectoplasm in Haunted Cave (2 of 4)",
        );
        assert_eq!(compound.action, W101QuestIntentAction::DefeatAndCollect);
        assert_eq!(compound.enemy.as_deref(), Some("Rotting Fodder"));
        assert_eq!(compound.item.as_deref(), Some("Ectoplasm"));
        assert_eq!(compound.area.as_deref(), Some("Haunted Cave"));
        assert_eq!(compound.current_count, Some(2));
        assert_eq!(compound.required_count, Some(4));
        assert_eq!(compound.execution_key(), Some("combat-collect"));
        let fact = compound
            .to_quest_fact("Bitter Harvest", true, Some(120.0))
            .expect("quest fact");
        assert_eq!(fact.archetype, QuestArchetype::DefeatAndCollect);
        assert_eq!(fact.current_count, 2);
        assert_eq!(fact.required_count, 4);
        assert_eq!(fact.world_target(), "Rotting Fodder");

        let find = W101QuestIntent::parse("Find Lost Page in Unicorn Way (1 of 3)");
        assert_eq!(find.action, W101QuestIntentAction::Find);
        assert_eq!(find.execution_key(), None);
        assert_eq!(find.execution_needs(), &["find-pointer"]);

        let rescue = W101QuestIntent::parse("Rescue Private Quinn in Unicorn Way");
        assert_eq!(rescue.action, W101QuestIntentAction::Rescue);
        assert_eq!(rescue.execution_key(), None);
        assert!(rescue.execution_needs().is_empty());

        assert!(W101QuestIntent::starts_object_objective(
            "Dump Slop in Olde Town"
        ));
        assert!(W101QuestIntent::starts_object_objective(
            "Use Lever in Haunted Cave"
        ));
        assert!(!W101QuestIntent::starts_object_objective(
            "Talk to Ambrose in Commons"
        ));
    }

    #[test]
    fn rejects_invalid_and_ambiguous_objectives_with_exact_csharp_reason_codes() {
        assert_eq!(
            W101QuestIntent::parse("   ").unsupported_reason.as_deref(),
            Some("missing-objective")
        );
        assert_eq!(
            W101QuestIntent::parse(&"a".repeat(257))
                .unsupported_reason
                .as_deref(),
            Some("objective-too-long")
        );
        assert_eq!(
            W101QuestIntent::parse("Talk to Ambrose\nin Commons")
                .unsupported_reason
                .as_deref(),
            Some("invalid-objective-text")
        );
        assert_eq!(
            W101QuestIntent::parse("Dance with Malistaire in Dragonspyre")
                .unsupported_reason
                .as_deref(),
            Some("unsupported-verb")
        );
        assert_eq!(
            W101QuestIntent::parse("Talk to Ambrose")
                .unsupported_reason
                .as_deref(),
            Some("missing-target-or-area")
        );
        assert_eq!(
            W101QuestIntent::parse("Talk to Ghost in Tower in Triton Avenue")
                .unsupported_reason
                .as_deref(),
            Some("ambiguous-area")
        );
        assert_eq!(
            W101QuestIntent::parse("Talk to Ambrose in The Commons (1 of 2)")
                .unsupported_reason
                .as_deref(),
            Some("unsupported-count")
        );
        assert_eq!(
            W101QuestIntent::parse("Defeat Three Goblins in Cyclops Lane")
                .unsupported_reason
                .as_deref(),
            Some("unsupported-count")
        );
        assert_eq!(
            W101QuestIntent::parse("Defeat 3 Goblins in Cyclops Lane")
                .unsupported_reason
                .as_deref(),
            Some("unsupported-count")
        );
        assert_eq!(
            W101QuestIntent::parse("Defeat Goblin in Cyclops Lane (5 of 3)")
                .unsupported_reason
                .as_deref(),
            Some("unsupported-count")
        );
        assert_eq!(
            W101QuestIntent::parse("Talk to Ambrose and Bartleby in The Commons")
                .unsupported_reason
                .as_deref(),
            Some("unsupported-name-or-compound-objective")
        );
        // Superscripts and Roman-numeral signs are not letters or digits to the C# parser.
        for odd in [
            "Talk To Ambrose\u{00B2} in The Commons",
            "Go To \u{2163} in Olde Town",
        ] {
            assert_eq!(
                W101QuestIntent::parse(odd).unsupported_reason.as_deref(),
                Some("unsupported-name-or-compound-objective"),
                "{odd}"
            );
        }
    }

    #[test]
    fn allowlist_policy_gates_offers_fail_closed() {
        let empty = VerifiedQuestAllowlist::default();
        assert!(matches!(
            empty.evaluate_offer("Unicorn Way", Some(true), None),
            QuestOfferDecision::Decline { .. }
        ));
        assert!(matches!(
            empty.evaluate_offer("   ", Some(true), None),
            QuestOfferDecision::WithholdUnknown { .. }
        ));

        let mut fetch_policy = VerifiedQuestAllowlist::mainline_and_titles(["Lost Pages"]);
        fetch_policy.require_fetch_compatible_intent = true;
        assert_eq!(
            fetch_policy.evaluate_offer(
                "Lost   Pages",
                Some(false),
                Some("Talk To Harold Argleston in Library"),
            ),
            QuestOfferDecision::Accept
        );
        // Combat objective rejected when fetch-only is required.
        assert!(matches!(
            fetch_policy.evaluate_offer(
                "Main Story",
                Some(true),
                Some("Defeat Rotting Fodder in Haunted Cave (0 of 4)"),
            ),
            QuestOfferDecision::Decline { .. }
        ));
        // Unknown mainline status withheld when title not allowlisted.
        assert!(matches!(
            fetch_policy.evaluate_offer(
                "Unlisted Side Quest",
                None,
                Some("Talk To Penny Dreadful in Olde Town"),
            ),
            QuestOfferDecision::WithholdUnknown { .. }
        ));
    }

    #[test]
    fn timed_stuck_backoff_is_pure_and_fails_closed_on_non_monotonic_clock() {
        let backoff = TimedStuckBackoff::enter(10_000, 2_500, 3);
        assert!(!backoff.is_expired(9_500));
        assert_eq!(backoff.remaining_ms(9_500), 2_500);
        assert!(!backoff.is_expired(12_499));
        assert_eq!(backoff.remaining_ms(12_499), 1);
        assert!(backoff.is_expired(12_500));
        assert_eq!(backoff.remaining_ms(13_000), 0);
    }
}
