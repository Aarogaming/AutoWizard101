//! Cooperative, single-pass traversal of borrowed decks for offline rehearsal.
//! The caller owns leaf execution and returns its outcome before traversal continues.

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
        let frame = self.stack.last_mut().expect("pending leaf owns a frame");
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
