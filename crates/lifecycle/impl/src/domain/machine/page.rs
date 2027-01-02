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
        bindings: Option<Box<super::migration::BindingFacts>>,
        #[serde(default)]
        roster: Option<super::Roster>,
    },
    /// A physical save, distinct from a page acknowledging equal bytes.
    MembershipsSaved { ask: AskId, revision: Revision, write: super::MembershipWrite },
    StartFacts { facts: start::StartFacts },
    Answered { id: CommandId, outcome: Outcome },
    DeckSaved { revision: Revision },
    /// A page reports equal bytes. Only the native writer can open a migration.
    SameDeck { revision: Revision },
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
    floor = floor.max(state.migration.as_ref().map(|pending| pending.plan.revision));
    let revision = floor.unwrap_or(Revision(0));
    if revision.0 >= MAX_SAFE_INTEGER {
        return fx.answer(ask, Answer::refused(Refusal::Busy));
    }
    if let Some(pending) = state.migration.take() {
        state.usage = super::migration::Usage::default();
        fx.answer(pending.ask, Answer::refused(Refusal::Busy));
    }
    state.page = page;
    state.revision_floor = floor;
    state.assignments.page_changed(state.saved);
    for op in state.ops.values_mut() {
        op.kind.replay_target(&mut op.sent);
    }
    for sent in state.ops.values_mut().flat_map(|op| &mut op.sent) {
        // An edit has no dependent steps until durable. A replacement
        // must compare its hydrated copy and may explicitly reject it.
        if let crate::domain::command::Cmd::ApplyProjectEdit { instance, .. }
            | crate::domain::command::Cmd::AddFolder { instance, .. }
            | crate::domain::command::Cmd::ChangeFolder { instance, .. }
            | crate::domain::command::Cmd::DetachFolder { instance, .. } = &mut sent.cmd
        {
            *instance = None;
            sent.outcome = None;
            sent.needs_receipt = false;
        }
        // No dependent operation starts before a creation or a move is
        // saved. The replacement page can therefore compare again.
        if matches!(sent.cmd, crate::domain::command::Cmd::AddProject { .. } | crate::domain::command::Cmd::MoveTeam { .. }) {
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

    pub fn accepts_save(&self, revision: Revision) -> bool {
        self.accepts_revision(revision) && self.migration.as_ref().map_or_else(|| self.open(), |pending| pending.plan.revision == revision)
    }

    pub fn accepts_handshake(&self, page: u64, starts: Option<&start::StartFacts>) -> bool {
        page == self.page && self.migration.is_none() && matches!(self.boot, boot::Boot::Waiting { .. })
            && starts.is_none_or(|facts| self.accepts_revision(facts.deck_rev))
    }
}

fn saved(state: &mut State, revision: Revision, fx: &mut Fx) {
    state.saved = state.saved.max(Some(revision));
    if let Some(mut pending) = state.migration.take() {
        // The old facts predate the starts the page just saved. Keep the
        // page's launch input separate until it reports the new facts.
        for pane in pending.deck.projects.iter_mut().flat_map(|project_record| &mut project_record.panes) {
            if let Some(super::migration::PaneStart::Fixed { cwd, .. }) = pending.plan.starts.get(&pane.id) {
                pane.start = Some(crate::domain::dir::Dir::new(cwd));
            }
        }
        boot::handshake(state, pending.ask, pending.deck, Load::Loaded, Some(pending.starts), pending.candidates, fx);
    }
}

pub(super) fn receive(state: &mut State, page: u64, event: PageEvent, fx: &mut Fx) {
    let accepts = |revision: Revision| state.accepts_revision(revision);
    match event {
        PageEvent::Handshake { ask, deck, load, starts, candidates, roster, bindings } => {
            if !state.accepts_handshake(page, starts.as_ref()) {
                return fx.answer(ask, Answer::refused(Refusal::Busy));
            }
            if deck.projects.iter().any(|project_record| !project_record.valid_folders()) {
                return fx.answer(ask, Answer::refused(Refusal::Changed));
            }
            if let Some(bindings) = bindings.filter(|_| load == Load::Loaded) {
                let Some(starts) = starts else { return fx.answer(ask, Answer::refused(Refusal::Changed)) };
                let Ok((plan, usage)) = bindings.plan(state, &deck, &starts) else { return fx.answer(ask, Answer::refused(Refusal::Changed)) };
                state.registration.loaded(roster);
                state.usage = usage;
                if let Some(plan) = plan {
                    state.migration = Some(Box::new(super::migration::Pending { ask, plan, deck, starts, candidates }));
                } else {
                    boot::handshake(state, ask, deck, load, Some(starts), candidates, fx);
                }
                return;
            }
            state.registration.loaded(roster);
            boot::handshake(state, ask, deck, load, starts, candidates, fx);
        }
        PageEvent::MembershipsSaved { ask, revision, write } => {
            if page != state.page || !state.accepts_save(revision) {
                return fx.answer(ask, Answer::refused(Refusal::Busy));
            }
            state.registration.published(write);
            saved(state, revision, fx);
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
            if state.accepts_save(revision) {
                saved(state, revision, fx);
            }
        }
        PageEvent::SameDeck { revision } => {
            if state.open() && accepts(revision) {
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
