//! `safety_veto`: Universal invariant-enforcing safety filter (`AGENTS.md`).
//!
//! Centralizes hard exclusions (Crown Shop purchases, real-money transactions,
//! and unauthorized volume changes) at the perception/dispatch boundary so no
//! domain orchestrator can accidentally bypass account-safety invariants.

use alloc::vec;
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

use crate::InputEvent;

/// Reason a safety veto intercepted and dismissed a prompt.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SafetyVetoReason {
    /// Prompt involved Crowns, real-money purchases, or commercial store modals.
    CrownShopPurchase,
    /// Prompt involved prohibited audio/volume modification.
    VolumeChange,
}

/// Result of evaluating a prompt or action against universal safety invariants.
#[derive(Debug, Clone, PartialEq)]
pub enum SafetyVetoOutcome {
    /// Action/prompt is safe to proceed to domain orchestrators.
    Permitted,
    /// Action/prompt violated a hard invariant and was unconditionally vetoed.
    Vetoed {
        reason: SafetyVetoReason,
        dismiss_events: Vec<InputEvent>,
    },
}

/// Telemetry counters for universal safety vetoes.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SafetyVetoStats {
    pub total_crown_vetoes: u32,
    pub total_volume_vetoes: u32,
    pub last_veto_reason: Option<SafetyVetoReason>,
}

/// Centralized, invariant-enforcing safety interceptor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SafetyVetoFilter {
    dismiss_key_code: u32,
    stats: SafetyVetoStats,
}

impl Default for SafetyVetoFilter {
    fn default() -> Self {
        Self::new(0x1B) // VK_ESCAPE
    }
}

impl SafetyVetoFilter {
    /// Creates a new `SafetyVetoFilter` using `dismiss_key_code` (default `0x1B` / VK_ESCAPE).
    pub fn new(dismiss_key_code: u32) -> Self {
        Self {
            dismiss_key_code,
            stats: SafetyVetoStats::default(),
        }
    }

    pub fn stats(&self) -> &SafetyVetoStats {
        &self.stats
    }

    /// Checks whether a prompt text contains prohibited Crown Shop / purchase keywords.
    pub fn is_crown_purchase_prompt(text: &str) -> bool {
        let lower = text.to_ascii_lowercase();
        lower.contains("crown")
            || lower.contains("buy castle magic")
            || lower.contains("housing elixir")
            || lower.contains("energy elixir")
            || lower.contains("unlock housing")
            || lower.contains("unlock additional")
            || lower.contains("speed up")
            || lower.contains("gift shop")
            || lower.contains("real money")
            || lower.contains("purchase pack")
    }

    /// Checks whether a prompt text attempts an excluded volume adjustment.
    pub fn is_volume_prompt(text: &str) -> bool {
        let lower = text.to_ascii_lowercase();
        lower.contains("master volume")
            || lower.contains("music volume")
            || lower.contains("sound effects volume")
    }

    /// Evaluates optional prompt text against all hard safety exclusions.
    pub fn evaluate_prompt(&mut self, prompt_text: Option<&str>) -> SafetyVetoOutcome {
        let Some(text) = prompt_text else {
            return SafetyVetoOutcome::Permitted;
        };

        if Self::is_crown_purchase_prompt(text) {
            self.stats.total_crown_vetoes += 1;
            self.stats.last_veto_reason = Some(SafetyVetoReason::CrownShopPurchase);
            return SafetyVetoOutcome::Vetoed {
                reason: SafetyVetoReason::CrownShopPurchase,
                dismiss_events: vec![
                    InputEvent::KeyDown {
                        key_code: self.dismiss_key_code,
                    },
                    InputEvent::KeyUp {
                        key_code: self.dismiss_key_code,
                    },
                ],
            };
        }

        if Self::is_volume_prompt(text) {
            self.stats.total_volume_vetoes += 1;
            self.stats.last_veto_reason = Some(SafetyVetoReason::VolumeChange);
            return SafetyVetoOutcome::Vetoed {
                reason: SafetyVetoReason::VolumeChange,
                dismiss_events: vec![
                    InputEvent::KeyDown {
                        key_code: self.dismiss_key_code,
                    },
                    InputEvent::KeyUp {
                        key_code: self.dismiss_key_code,
                    },
                ],
            };
        }

        SafetyVetoOutcome::Permitted
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_crown_shop_prompt_vetoed_with_escape() {
        let mut filter = SafetyVetoFilter::default();

        let out = filter.evaluate_prompt(Some("Buy Energy Elixir (250 Crowns)"));
        match out {
            SafetyVetoOutcome::Vetoed {
                reason,
                dismiss_events,
            } => {
                assert_eq!(reason, SafetyVetoReason::CrownShopPurchase);
                assert!(dismiss_events.contains(&InputEvent::KeyDown { key_code: 0x1B }));
                assert!(dismiss_events.contains(&InputEvent::KeyUp { key_code: 0x1B }));
            }
            SafetyVetoOutcome::Permitted => panic!("Expected Crown prompt to be vetoed"),
        }
        assert_eq!(filter.stats().total_crown_vetoes, 1);
    }

    #[test]
    fn test_case_insensitive_keyword_detection() {
        assert!(SafetyVetoFilter::is_crown_purchase_prompt("SPEED UP CRAFTING"));
        assert!(SafetyVetoFilter::is_crown_purchase_prompt("Unlock Housing Slots"));
        assert!(SafetyVetoFilter::is_crown_purchase_prompt("Buy with 500 CROWNS"));
    }

    #[test]
    fn test_safe_prompts_permitted() {
        let mut filter = SafetyVetoFilter::default();
        assert_eq!(
            filter.evaluate_prompt(Some("Press X to Collect Black Lotus")),
            SafetyVetoOutcome::Permitted
        );
        assert_eq!(
            filter.evaluate_prompt(Some("Press X to Talk to Merle Ambrose")),
            SafetyVetoOutcome::Permitted
        );
        assert_eq!(filter.evaluate_prompt(None), SafetyVetoOutcome::Permitted);
        assert_eq!(filter.stats().total_crown_vetoes, 0);
    }

    #[test]
    fn test_volume_change_vetoed() {
        let mut filter = SafetyVetoFilter::default();
        let out = filter.evaluate_prompt(Some("Adjust Master Volume Slider"));
        assert!(matches!(
            out,
            SafetyVetoOutcome::Vetoed {
                reason: SafetyVetoReason::VolumeChange,
                ..
            }
        ));
        assert_eq!(filter.stats().total_volume_vetoes, 1);
    }
}
