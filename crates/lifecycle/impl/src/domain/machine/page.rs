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
        #[serde(default)]
        roster: Option<super::Roster>,
    },
    /// A physical save, distinct from a page acknowledging equal bytes.
    MembershipsSaved { ask: AskId, revision: Revision, write: super::MembershipWrite },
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
        // An edit has no dependent steps until durable. A replacement
        // must compare its hydrated copy and may explicitly reject it.
        if let crate::domain::command::Cmd::ApplyWorkspaceEdit { instance, .. } = &mut sent.cmd {
            *instance = None;
            sent.outcome = None;
            sent.needs_receipt = false;
        }
        if sent.cmd.owner() == Owner::Deck && sent.answered() && !sent.settled(state.saved) {
            // A removal and a conversation clear both hold their next step
            // until saved. The restored pane can now be parked: its stale
            // answer has no receipt and must go through start validation.
            // Other commands may already have handed a seat or plan to a start.
            if rows::row_write(&sent.cmd) || sent.clears_conversation() {
                sent.outcome = None;
                sent.needs_receipt = false;
            } else {
                sent.needs_receipt = true;
            }
        }
    }
    fx.answer(ask, Answer::PageActivated { page, revision });
}

impl State {
    pub fn accepts_revision(&self, revision: Revision) -> bool {
        revision.0 <= MAX_SAFE_INTEGER && Some(revision) > self.revision_floor
    }

    pub fn accepts_handshake(&self, page: u64, starts: Option<&start::StartFacts>) -> bool {
        page == self.page && matches!(self.boot, boot::Boot::Waiting { .. })
            && starts.is_none_or(|facts| self.accepts_revision(facts.deck_rev))
    }
}

pub(super) fn receive(state: &mut State, page: u64, event: PageEvent, fx: &mut Fx) {
    let accepts = |revision: Revision| state.accepts_revision(revision);
    match event {
        PageEvent::Handshake { ask, deck, load, starts, candidates, roster } => {
            if !state.accepts_handshake(page, starts.as_ref()) {
                return fx.answer(ask, Answer::refused(Refusal::Busy));
            }
            state.registration.loaded(roster);
            boot::handshake(state, ask, deck, load, starts, candidates, fx);
        }
        PageEvent::MembershipsSaved { ask, revision, write } => {
            if page != state.page || !accepts(revision) {
                return fx.answer(ask, Answer::refused(Refusal::Busy));
            }
            state.registration.published(write);
            state.saved = state.saved.max(Some(revision));
            fx.answer(ask, Answer::MembershipsSaved);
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
