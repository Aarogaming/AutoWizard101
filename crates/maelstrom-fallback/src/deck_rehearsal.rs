//! Cooperative, single-pass traversal of borrowed decks for offline rehearsal.
//! The caller owns leaf execution and returns its outcome before traversal continues.

use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "fallback.deck.rehearse",
        inputs: &["borrowed-deck", "leaf-outcomes"],
        outputs: &["next-leaf", "checkpoint"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

use crate::RunnerError;
use maelstrom_core::{CardPayload, Deck, FailPolicy, MacroCard};
use std::collections::HashMap;
use uuid::Uuid;

const MAX_SUBDECK_DEPTH: usize = 8;

#[derive(Clone, Copy)]
pub struct PendingLeaf<'a> {
    /// Unique to this invocation, including repeat calls to the same card.
    pub receipt_id: Uuid,
    pub card: &'a MacroCard,
}

struct Frame<'a> {
    deck: &'a Deck,
    slot: usize,
}

/// Trusted offline caller state captured before submitting a pending leaf.
#[derive(serde::Serialize, serde::Deserialize)]
pub struct PendingCheckpoint {
    version: u8,
    frames: Vec<(Deck, usize)>,
    remaining: usize,
    invocation: Uuid,
    card_id: Uuid,
}

pub struct DeckRehearsal<'a> {
    catalog: &'a HashMap<Uuid, Deck>,
    stack: Vec<Frame<'a>>,
    remaining: usize,
    pending: Option<PendingLeaf<'a>>,
    failure: Option<RunnerError>,
}

impl<'a> DeckRehearsal<'a> {
    /// The step budget counts visited cards across calls and jumps. Waiting costs no steps.
    pub fn new(root: &'a Deck, catalog: &'a HashMap<Uuid, Deck>, step_budget: usize) -> Self {
        Self {
            catalog,
            stack: vec![Frame {
                deck: root,
                slot: 0,
            }],
            remaining: step_budget,
            pending: None,
            failure: None,
        }
    }

    pub fn checkpoint(&self) -> Option<PendingCheckpoint> {
        let leaf = self.pending?;
        Some(PendingCheckpoint {
            version: 1,
            frames: self
                .stack
                .iter()
                .map(|f| (f.deck.clone(), f.slot))
                .collect(),
            remaining: self.remaining,
            invocation: leaf.receipt_id,
            card_id: leaf.card.id,
        })
    }

    /// Restore only the identical active decks and call edges. Preserve the invocation
    /// ID so an already completed host operation can settle without resubmission.
    pub fn restore_pending(
        root: &'a Deck,
        catalog: &'a HashMap<Uuid, Deck>,
        checkpoint: PendingCheckpoint,
    ) -> Result<Self, RunnerError> {
        let invalid =
            || RunnerError::ExecutionFailed("Invalid or changed pending deck checkpoint".into());
        if checkpoint.version != 1
            || checkpoint.frames.is_empty()
            || checkpoint.frames.len() > MAX_SUBDECK_DEPTH + 1
            || checkpoint.invocation.is_nil()
        {
            return Err(invalid());
        }
        let mut deck = root;
        let mut stack = Vec::new();
        let mut frames = checkpoint.frames.into_iter().peekable();
        while let Some((saved, slot)) = frames.next() {
            if &saved != deck || stack.iter().any(|f: &Frame| f.deck.id == deck.id) {
                return Err(invalid());
            }
            let card = deck.cards.get(slot).ok_or_else(invalid)?;
            stack.push(Frame { deck, slot });
            if frames.peek().is_some() {
                let CardPayload::SubDeck { deck_id } = &card.payload else {
                    return Err(invalid());
                };
                deck = catalog
                    .get(deck_id)
                    .filter(|d| d.id == *deck_id)
                    .ok_or_else(invalid)?;
            } else if card.id == checkpoint.card_id
                && !matches!(card.payload, CardPayload::SubDeck { .. })
            {
                return Ok(Self {
                    catalog,
                    stack,
                    remaining: checkpoint.remaining,
                    pending: Some(PendingLeaf {
                        receipt_id: checkpoint.invocation,
                        card,
                    }),
                    failure: None,
                });
            }
        }
        Err(invalid())
    }

    /// Deck IDs from the root to the currently executing deck, for review and attribution.
    pub fn call_path(&self) -> impl Iterator<Item = Uuid> + '_ {
        self.stack.iter().map(|frame| frame.deck.id)
    }

    /// Polling before a receipt returns the same pending leaf. None means the root returned.
    pub fn next_leaf(&mut self) -> Result<Option<PendingLeaf<'a>>, RunnerError> {
        if let Some(error) = &self.failure {
            return Err(error.clone());
        }
        if self.pending.is_some() {
            return Ok(self.pending);
        }
        while let Some(frame) = self.stack.last() {
            let Some(card) = frame.deck.cards.get(frame.slot) else {
                self.stack.pop();
                if let Some(parent) = self.stack.last_mut() {
                    parent.slot += 1;
                }
                continue;
            };
            if self.remaining == 0 {
                return self.stop("Deck rehearsal exhausted its step budget".into());
            }
            self.remaining -= 1;
            if let CardPayload::SubDeck { deck_id } = &card.payload {
                if self.call_path().any(|id| id == *deck_id) {
                    return self.stop(format!("SubDeck cycle at {deck_id}"));
                }
                if self.stack.len() > MAX_SUBDECK_DEPTH {
                    return self.stop(format!("SubDeck depth exceeded at {deck_id}"));
                }
                let Some(child) = self.catalog.get(deck_id).filter(|d| d.id == *deck_id) else {
                    return self.stop(format!("Unresolved SubDeck {deck_id}"));
                };
                self.stack.push(Frame {
                    deck: child,
                    slot: 0,
                });
            } else {
                self.pending = Some(PendingLeaf {
                    receipt_id: Uuid::new_v4(),
                    card,
                });
                return Ok(self.pending);
            }
        }
        Ok(None)
    }

    /// Consume the file host's paired admission and receipt for the pending leaf.
    /// Returns false for unrelated, incomplete, or nonterminal evidence.
    pub fn settle_file_host_receipt(
        &mut self,
        admission: &serde_json::Value,
        receipt: &serde_json::Value,
    ) -> Result<bool, RunnerError> {
        let Some(leaf) = self.pending else {
            return Ok(false);
        };
        let Some(op) = admission["operationId"].as_str() else {
            return Ok(false);
        };
        if Uuid::parse_str(op).is_err()
            || admission["schemaVersion"] != 1
            || receipt["SchemaVersion"] != 1
            || admission["runRequestId"] != leaf.receipt_id.simple().to_string()
            || admission["card"]["Id"] != leaf.card.id.simple().to_string()
            || receipt["Request"]["Id"] != op
            || receipt["Request"]["WritesGame"] != false
            || admission["card"]["RoutineId"].as_str().is_none()
            || admission["card"]["RoutineId"] != receipt["Request"]["Operation"]
        {
            return Ok(false);
        }
        let result = match receipt["State"].as_str() {
            Some("Completed") => Ok(()),
            Some("Cancelled") => Err(RunnerError::Cancelled),
            Some("Failed" | "TimedOut") => Err(RunnerError::ExecutionFailed(format!(
                "Host operation {op} failed"
            ))),
            _ => return Ok(false),
        };
        self.settle(leaf.receipt_id, result)?;
        Ok(true)
    }

    /// A late or duplicate receipt leaves the current invocation untouched. An unhandled
    /// leaf failure unwinds to the calling card's failure policy, then to its caller.
    pub fn settle(
        &mut self,
        receipt_id: Uuid,
        outcome: Result<(), RunnerError>,
    ) -> Result<(), RunnerError> {
        if self.pending.map(|p| p.receipt_id) != Some(receipt_id) {
            return Err(RunnerError::ExecutionFailed(
                "Receipt does not match pending leaf".into(),
            ));
        }
        self.pending = None;
        let Some(frame) = self.stack.last_mut() else {
            return Err(RunnerError::ExecutionFailed(
                "Pending leaf missing active stack frame".into(),
            ));
        };
        let Err(error) = outcome else {
            frame.slot += 1;
            return Ok(());
        };
        while let Some(frame) = self.stack.last_mut() {
            if matches!(error, RunnerError::Cancelled) {
                break;
            }
            let next = match frame.deck.cards[frame.slot].default_enchantment.on_fail {
                FailPolicy::SkipCard => Some(frame.slot + 1),
                FailPolicy::JumpToSlot(slot) => Some(slot).filter(|s| *s < frame.deck.cards.len()),
                FailPolicy::JumpToRelative(offset) => frame
                    .slot
                    .checked_add_signed(offset as isize)
                    .filter(|s| *s < frame.deck.cards.len()),
                FailPolicy::Retry { .. } | FailPolicy::AbortDeck => None,
            };
            if let Some(slot) = next {
                frame.slot = slot;
                return Ok(());
            }
            self.stack.pop();
        }
        self.failure = Some(error.clone());
        Err(error)
    }

    fn stop(&mut self, reason: String) -> Result<Option<PendingLeaf<'a>>, RunnerError> {
        let error = RunnerError::ExecutionFailed(reason);
        self.failure = Some(error.clone());
        Err(error)
    }
}
