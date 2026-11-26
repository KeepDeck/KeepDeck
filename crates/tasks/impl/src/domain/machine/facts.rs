//! The facts a board follows (§5 Facts, §6 point 4, §10): the store's state
//! and generation from its housekeeping, the workspace's live teams and
//! whether it is forgotten from the lifecycle — each the last value of its
//! own stream.

use std::collections::BTreeSet;

use keepdeck_fsm::{stay, Next};

use super::reread::{Rereading, Why};
use super::{meeting_store, settle, Effect, Facts, Held, Stage, State, Store, Writable};

/// The store said how it is, and under which generation. A risen
/// generation is a replaced file: a held board owes it an overlay — every
/// board, even one that held itself written, since memory is newer than a
/// backup — and a board not read whole is read again.
pub(super) fn store(state: &State, store: Store, generation: u64) -> Next<State, Effect> {
    // A fact about a file older than the one the board knows — learned from
    // an answer under the store's lock before this fact came — says nothing
    // of the file in place.
    if generation < state.facts.generation {
        return stay();
    }
    let mut next = state.clone();
    replaced(&mut next, generation);
    next.facts.store = store;
    next.stage = meeting_store(next.stage, store);
    settle(next, Vec::new())
}

/// The store said, under its lock, that its file is of `generation` — in
/// the answer to a call, not in its facts: a newer file is learned from it
/// at once, the fact about it maybe still on its way, and whether that file
/// takes writes is not known until the fact says. Answers whether it was
/// newer.
pub(super) fn learned(state: &mut State, generation: u64) -> bool {
    if !replaced(state, generation) {
        return false;
    }
    state.facts.store = Store::Ready { writable: Writable::Pending };
    true
}

/// A file newer than the one the board knows is in place: a held board owes
/// it an overlay — every board, even one that held itself written, since
/// memory is newer than a backup — and a board not read whole is read again.
/// Answers whether it was newer.
fn replaced(state: &mut State, generation: u64) -> bool {
    if generation <= state.facts.generation {
        return false;
    }
    state.facts.generation = generation;
    if let Stage::Unreadable { attempt, .. } = state.stage {
        state.stage = Stage::Loading { attempt: attempt + 1 };
    } else if let Some(held) = state.stage.held_mut() {
        held.overlay = Some(generation);
    }
    true
}

/// The lifecycle said which of the workspace's teams live, and whether it
/// is forgotten. A team gone takes its tasks off the board; with no fact
/// about the teams, none is touched.
pub(super) fn workspace(state: &State, teams: Option<BTreeSet<String>>, forgotten: bool) -> Next<State, Effect> {
    let mut next = State { facts: Facts { teams, forgotten, ..state.facts.clone() }, ..state.clone() };
    if let (Some(live), Some(held)) = (&next.facts.teams, next.stage.held_mut()) {
        if held.data.keep_teams(live) {
            held.rev += 1;
        }
    }
    settle(next, Vec::new())
}

/// Starts the overlay a held board owes once the store takes writes under
/// the generation it is owed to and no write is in flight: the board is
/// read again under it.
pub(super) fn begin_overlay(held: &mut Held, facts: &Facts) {
    let writable = facts.store == Store::Ready { writable: Writable::Writable };
    if held.overlay == Some(facts.generation) && held.reread.is_none() && held.flight.is_none() && writable {
        held.rereads += 1;
        held.reread = Some(Rereading { generation: facts.generation, attempt: held.rereads, why: Why::Overlay });
    }
}
