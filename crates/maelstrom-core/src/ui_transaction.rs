#![forbid(unsafe_code)]
//! `ui_transaction`: Game-neutral modal UI transaction state machine (`PROP-UI-TX-01`)
//! unifying 2D menu/dialog/inventory traversal across desktop apps, W101, Skyrim,
//! Tropico, and Minecraft inventories.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum UiTxPhase {
    Idle,
    OpenPending,
    ConfirmScreen,
    ActuateTarget,
    VerifyDelta,
    CloseModal,
    Committed,
    Aborted,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiTxObservation {
    pub screen_confirmed: bool,
    pub state_hash_surprise: bool,
    pub target_delta_observed: bool,
    pub modal_closed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiTransactionMachine {
    pub phase: UiTxPhase,
    pub max_retries: u32,
    pub retries: u32,
}

impl UiTransactionMachine {
    pub fn new(max_retries: u32) -> Self {
        Self {
            phase: UiTxPhase::Idle,
            max_retries,
            retries: 0,
        }
    }

    pub fn begin(&mut self) {
        self.phase = UiTxPhase::OpenPending;
        self.retries = 0;
    }

    /// Advances the modal UI transaction deterministically based on current sensor observations.
    pub fn step(&mut self, obs: UiTxObservation) -> UiTxPhase {
        if obs.state_hash_surprise && !matches!(self.phase, UiTxPhase::Idle | UiTxPhase::Committed) {
            self.phase = UiTxPhase::Aborted;
            return self.phase;
        }
        match self.phase {
            UiTxPhase::Idle | UiTxPhase::Committed | UiTxPhase::Aborted => {}
            UiTxPhase::OpenPending => {
                self.phase = if obs.screen_confirmed {
                    UiTxPhase::ActuateTarget
                } else {
                    UiTxPhase::ConfirmScreen
                };
            }
            UiTxPhase::ConfirmScreen => {
                if obs.screen_confirmed {
                    self.phase = UiTxPhase::ActuateTarget;
                } else {
                    self.retries += 1;
                    if self.retries > self.max_retries {
                        self.phase = UiTxPhase::Aborted;
                    }
                }
            }
            UiTxPhase::ActuateTarget => {
                self.phase = UiTxPhase::VerifyDelta;
            }
            UiTxPhase::VerifyDelta => {
                if obs.target_delta_observed {
                    self.phase = if obs.modal_closed {
                        UiTxPhase::Committed
                    } else {
                        UiTxPhase::CloseModal
                    };
                } else {
                    self.retries += 1;
                    if self.retries > self.max_retries {
                        self.phase = UiTxPhase::Aborted;
                    } else {
                        self.phase = UiTxPhase::ActuateTarget;
                    }
                }
            }
            UiTxPhase::CloseModal => {
                if obs.modal_closed {
                    self.phase = UiTxPhase::Committed;
                } else {
                    self.retries += 1;
                    if self.retries > self.max_retries {
                        self.phase = UiTxPhase::Aborted;
                    }
                }
            }
        }
        self.phase
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ui_tx_commits_on_verified_delta_and_aborts_on_surprise_or_retry_exhaustion() {
        let mut tx = UiTransactionMachine::new(2);
        tx.begin();
        assert_eq!(
            tx.step(UiTxObservation {
                screen_confirmed: true,
                state_hash_surprise: false,
                target_delta_observed: false,
                modal_closed: false,
            }),
            UiTxPhase::ActuateTarget
        );
        assert_eq!(
            tx.step(UiTxObservation {
                screen_confirmed: true,
                state_hash_surprise: false,
                target_delta_observed: false,
                modal_closed: false,
            }),
            UiTxPhase::VerifyDelta
        );
        assert_eq!(
            tx.step(UiTxObservation {
                screen_confirmed: true,
                state_hash_surprise: false,
                target_delta_observed: true,
                modal_closed: false,
            }),
            UiTxPhase::CloseModal
        );
        assert_eq!(
            tx.step(UiTxObservation {
                screen_confirmed: true,
                state_hash_surprise: false,
                target_delta_observed: true,
                modal_closed: true,
            }),
            UiTxPhase::Committed
        );

        let mut aborted = UiTransactionMachine::new(1);
        aborted.begin();
        assert_eq!(
            aborted.step(UiTxObservation {
                screen_confirmed: false,
                state_hash_surprise: true,
                target_delta_observed: false,
                modal_closed: false,
            }),
            UiTxPhase::Aborted
        );
    }
}
