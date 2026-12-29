//! A page can be replaced while its writes and answers are in flight.
//! Only activation moves the boundary between two publishers.

use super::{answered, boot, rows, start, Fx, Load, Sent, State};
use crate::domain::command::{Outcome, Owner, Revision};
use crate::domain::ids::{AskId, CommandId};
use crate::domain::model::{Answer, Refusal};
use crate::domain::world::DeckFacts;
use serde::{Deserialize, Serialize};

const MAX_SAFE_INTEGER: u64 = (1 << 53) - 1;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum PageEvent {
    Handshake {
        ask: AskId, deck: DeckFacts, load: Load, starts: Option<start::StartFacts>,
        #[serde(default)]
        candidates: Vec<String>,
    },
    StartFacts { facts: start::StartFacts },
    Answered { id: CommandId, outcome: Outcome },
    DeckSaved { revision: Revision },
}

pub(super) fn activate(state: &mut State, ask: AskId, page: u64, fx: &mut Fx) {
    if page <= state.page || page > MAX_SAFE_INTEGER {
        return fx.answer(ask, Answer::refused(Refusal::Busy));
    }
    // A write can be ahead of both the disk and the latest facts, and a
    // start can still await a revision after its command has gone.
    let mut floor = state.revision_floor.max(state.saved);
    floor = floor.max(state.starts.facts.as_ref().map(|facts| facts.deck_rev));
    floor = floor.max(state.starts.rows.values().filter_map(|row| row.need_rev).max());
    for sent in state.ops.values().flat_map(|op| &op.sent) {
        if sent.cmd.owner() == Owner::Deck {
            floor = floor.max(sent.outcome.as_ref().and_then(Outcome::revision));
        }
    }
    let revision = floor.unwrap_or(Revision(0));
    if revision.0 >= MAX_SAFE_INTEGER {
        return fx.answer(ask, Answer::refused(Refusal::Busy));
    }
    state.page = page;
    state.revision_floor = floor;
    state.assignments.page_changed(state.saved);
    for sent in state.ops.values_mut().flat_map(|op| &mut op.sent) {
        if sent.cmd.owner() == Owner::Deck && sent.answered() && !sent.settled(state.saved) {
            // Row removals have no effects until settled. Ask again through
            // their normal validation and refusal/retry path. Other commands
            // may already have handed a seat or a plan to a start.
            if rows::row_write(&sent.cmd) {
                sent.outcome = None;
            } else {
                sent.needs_receipt = true;
            }
        }
    }
    fx.answer(ask, Answer::PageActivated { page, revision });
}

pub(super) fn receive(state: &mut State, page: u64, event: PageEvent, fx: &mut Fx) {
    let accepts = |revision: Revision| {
        revision.0 <= MAX_SAFE_INTEGER && Some(revision) > state.revision_floor
    };
    match event {
        PageEvent::Handshake { ask, deck, load, starts, candidates } => {
            if page != state.page || starts.as_ref().is_some_and(|facts| !accepts(facts.deck_rev)) {
                return fx.answer(ask, Answer::refused(Refusal::Busy));
            }
            boot::handshake(state, ask, deck, load, starts, candidates, fx);
        }
        _ if page != state.page => {}
        PageEvent::StartFacts { facts } => {
            if accepts(facts.deck_rev) {
                start::observe(state, facts);
            }
        }
        PageEvent::Answered { id, outcome } => {
            if outcome.revision().is_none_or(accepts) {
                answered(state, id, outcome, true, fx);
            }
        }
        PageEvent::DeckSaved { revision } => {
            if accepts(revision) {
                state.saved = state.saved.max(Some(revision));
            }
        }
    }
}

/// A repeat can find the seat already present. Keep the original panes
/// and remote membership, and never run the start transition a second time.
pub(super) fn confirm(sent: &mut Sent, outcome: Outcome) {
    let Some(receipt) = outcome.revision() else { return };
    if start::seat(&sent.cmd, &outcome).is_some_and(|seat| seat.is_err()) {
        return;
    }
    if let Some(Outcome::Applied { revision } | Outcome::Seated { revision, .. } | Outcome::Unchanged { revision }) = &mut sent.outcome {
        *revision = Some(receipt);
        sent.needs_receipt = false;
    }
}
