#![forbid(unsafe_code)]
//! `permission_floor`: Fail-closed action permission engine with an immutable compile-time
//! denial floor and `Deny > Ask > Allow` precedence (`PROP-SEC-01`, adapted from
//! `aaroneous-devtools` `hud_core::permissions` and Maelstrom `AGENTS.md` runtime boundaries).

use crate::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[crate::data_service::CallSpec {
        capability: "core.security.permission-evaluate",
        inputs: &["action", "actor", "rules"],
        outputs: &["permission-verdict"],
        subscribes: &[crate::data_service::DataTopic::Governance],
        publishes: &[],
    }],
    calls: &[],
};

use alloc::string::{String, ToString};
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

/// Actions unconditionally prohibited across all Maelstrom workspaces, manifests, MCP callers,
/// and learned/VLM proposals (`AGENTS.md` & `W101_CLIENT_SIDE_EXCEPTION_20261110.md`).
pub const FLOOR_DENIED_ACTIONS: &[&str] = &[
    "crown_shop_purchase",
    "volume_change",
    "packet_inject",
    "traffic_rewrite",
    "auth_manipulate",
    "coordinate_teleport",
    "install_file_modify",
];

/// Decision outcome ordered by strict precedence: `Deny (2) > Ask (1) > Allow (0)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PermissionVerdict {
    Allow = 0,
    Ask = 1,
    Deny = 2,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PermissionActor {
    Human,
    Seat(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum ActorMatcher {
    Any,
    Human,
    AnySeat,
    ExactSeat(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum ActionMatcher {
    Any,
    Prefix(String),
    Exact(String),
}

/// One parsed `<allow|ask|deny> <actor> <action>` rule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PermissionRule {
    pub verdict: PermissionVerdict,
    actor: ActorMatcher,
    action: ActionMatcher,
}

impl PermissionRule {
    pub fn parse(spec: &str) -> Result<Self, String> {
        let parts: Vec<&str> = spec.split_whitespace().collect();
        if parts.len() != 3 {
            return Err("expected `<allow|ask|deny> <actor> <action>`".to_string());
        }
        let verdict = match parts[0] {
            "allow" => PermissionVerdict::Allow,
            "ask" => PermissionVerdict::Ask,
            "deny" => PermissionVerdict::Deny,
            other => return Err(alloc::format!("invalid verdict '{other}'")),
        };
        let actor = match parts[1] {
            "*" => ActorMatcher::Any,
            "human" => ActorMatcher::Human,
            "seat:*" => ActorMatcher::AnySeat,
            other => match other.strip_prefix("seat:") {
                Some(name) if !name.is_empty() => ActorMatcher::ExactSeat(name.to_string()),
                _ => return Err(alloc::format!("invalid actor '{other}'")),
            },
        };
        let raw_action = parts[2];
        if raw_action.is_empty() {
            return Err("empty action pattern".to_string());
        }
        if verdict != PermissionVerdict::Deny {
            for &banned in FLOOR_DENIED_ACTIONS {
                let matches_banned = raw_action == "*"
                    || raw_action == banned
                    || raw_action
                        .strip_suffix('*')
                        .is_some_and(|pfx| banned.starts_with(pfx) && !pfx.is_empty());
                if matches_banned && raw_action != "*" {
                    return Err(alloc::format!(
                        "cannot register non-deny rule targeting floor-denied action '{banned}'"
                    ));
                }
            }
        }
        let action = if raw_action == "*" {
            ActionMatcher::Any
        } else if let Some(pfx) = raw_action.strip_suffix('*') {
            if pfx.is_empty() {
                return Err("empty prefix pattern".to_string());
            }
            ActionMatcher::Prefix(pfx.to_string())
        } else {
            ActionMatcher::Exact(raw_action.to_string())
        };

        Ok(Self {
            verdict,
            actor,
            action,
        })
    }

    fn matches(&self, actor: &PermissionActor, action: &str) -> bool {
        let actor_ok = match (&self.actor, actor) {
            (ActorMatcher::Any, _) => true,
            (ActorMatcher::Human, PermissionActor::Human) => true,
            (ActorMatcher::AnySeat, PermissionActor::Seat(_)) => true,
            (ActorMatcher::ExactSeat(want), PermissionActor::Seat(got)) => want == got,
            _ => false,
        };
        if !actor_ok {
            return false;
        }
        match &self.action {
            ActionMatcher::Any => true,
            ActionMatcher::Prefix(pfx) => action.starts_with(pfx.as_str()),
            ActionMatcher::Exact(exact) => action == exact.as_str(),
        }
    }
}

/// Fail-closed permission policy: `FLOOR_DENIED_ACTIONS` always return `Deny`, matched rules
/// resolve by `Deny > Ask > Allow`, and unmatched actions default to `Deny`.
#[derive(Debug, Clone, Default)]
pub struct PermissionPolicy {
    rules: Vec<PermissionRule>,
}

impl PermissionPolicy {
    #[must_use]
    pub fn new() -> Self {
        Self { rules: Vec::new() }
    }

    /// Standard Maelstrom runtime policy: seats may `observe_*` and `propose_*`, must `ask` for
    /// `actuate_*`, and can never bypass `FLOOR_DENIED_ACTIONS`.
    pub fn default_runtime_policy() -> Result<Self, String> {
        let mut p = Self::new();
        p.add_rule_str("allow * observe_*")?;
        p.add_rule_str("allow * propose_*")?;
        p.add_rule_str("ask seat:* actuate_*")?;
        p.add_rule_str("allow human actuate_*")?;
        Ok(p)
    }

    pub fn add_rule(&mut self, rule: PermissionRule) {
        self.rules.push(rule);
    }

    pub fn add_rule_str(&mut self, spec: &str) -> Result<(), String> {
        let rule = PermissionRule::parse(spec)?;
        self.rules.push(rule);
        Ok(())
    }

    #[must_use]
    pub fn is_floor_denied(action: &str) -> bool {
        FLOOR_DENIED_ACTIONS.contains(&action)
    }

    #[must_use]
    pub fn evaluate(&self, actor: &PermissionActor, action: &str) -> PermissionVerdict {
        if Self::is_floor_denied(action) {
            return PermissionVerdict::Deny;
        }
        let mut highest: Option<PermissionVerdict> = None;
        for rule in &self.rules {
            if rule.matches(actor, action) {
                highest = Some(match highest {
                    Some(prev) if prev >= rule.verdict => prev,
                    _ => rule.verdict,
                });
            }
        }
        highest.unwrap_or(PermissionVerdict::Deny)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn floor_denied_actions_cannot_be_overridden_and_deny_beats_ask_beats_allow() {
        assert!(PermissionRule::parse("allow human crown_shop_purchase").is_err());
        assert!(PermissionRule::parse("ask * packet_inject").is_err());

        let mut policy = PermissionPolicy::default_runtime_policy().expect("default policy");
        // Even with wildcard allow, floor-denied actions evaluate to Deny.
        policy.add_rule_str("allow * *").expect("wildcard");
        for &banned in FLOOR_DENIED_ACTIONS {
            assert_eq!(
                policy.evaluate(&PermissionActor::Human, banned),
                PermissionVerdict::Deny
            );
        }

        // Explicit deny beats wildcard allow and seat ask.
        policy
            .add_rule_str("deny seat:untrusted actuate_click")
            .expect("deny seat");
        assert_eq!(
            policy.evaluate(&PermissionActor::Seat("untrusted".into()), "actuate_click"),
            PermissionVerdict::Deny
        );
        assert_eq!(
            policy.evaluate(&PermissionActor::Seat("planner".into()), "actuate_click"),
            PermissionVerdict::Ask
        );
        assert_eq!(
            policy.evaluate(&PermissionActor::Human, "actuate_click"),
            PermissionVerdict::Allow
        );
    }
}

#[cfg(kani)]
mod kani_proofs {
    use super::*;

    /// Formal proof: for every banned action in `FLOOR_DENIED_ACTIONS`, even a policy with
    /// wildcard `allow * *` evaluates strictly to `PermissionVerdict::Deny`.
    #[kani::proof]
    fn prove_floor_denied_actions_never_allowed() {
        let idx: usize = kani::any();
        kani::assume(idx < FLOOR_DENIED_ACTIONS.len());
        let banned = FLOOR_DENIED_ACTIONS[idx];
        let mut policy = PermissionPolicy::default();
        let _ = policy.add_rule_str("allow * *");
        assert_eq!(
            policy.evaluate(&PermissionActor::Human, banned),
            PermissionVerdict::Deny
        );
    }
}
