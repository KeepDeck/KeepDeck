//! The facts a board follows (§5 Facts, §6 point 4, §10): the store's state
//! and generation from its housekeeping, the workspace's live teams and
//! whether it is forgotten from the lifecycle — each the last value of its
//! own stream.

use std::collections::BTreeSet;

use keepdeck_fsm::Next;

use super::reread::{Rereading, Why};
use super::{settle, Effect, Facts, Held, Stage, State, Store, Writable};

/// The store said how it is, and under which generation. A risen
/// generation is a replaced file: a held board owes it an overlay — every
/// board, even one that held itself written, since memory is newer than a
/// backup — and a board not read whole is read again.
pub(super) fn store(state: &State, store: Store, generation: u64) -> Next<State, Effect> {
    let rose = generation > state.facts.generation;
    let facts = Facts { store, generation: generation.max(state.facts.generation), ..state.facts.clone() };
    let stage = match &state.stage {
        Stage::Ready(held) if rose => {
            let mut held = Held::clone(held);
            held.overlay = Some(facts.generation);
            Stage::Ready(Box::new(held))
        }
        Stage::Unreadable { attempt, .. } if rose => Stage::Loading { attempt: attempt + 1 },
        other => other.clone(),
    };
    settle(State { facts, stage, ..state.clone() }, Vec::new())
}

/// The lifecycle said which of the workspace's teams live, and whether it
/// is forgotten. A team gone takes its tasks off the board; with no fact
/// about the teams, none is touched.
pub(super) fn workspace(state: &State, teams: Option<BTreeSet<String>>, forgotten: bool) -> Next<State, Effect> {
    let stage = match (&state.stage, &teams) {
        (Stage::Ready(held), Some(live)) => {
            let mut held = Held::clone(held);
            if held.data.keep_teams(live) {
                held.rev += 1;
            }
            Stage::Ready(Box::new(held))
        }
        (other, _) => other.clone(),
    };
    settle(State { facts: Facts { teams, forgotten, ..state.facts.clone() }, stage, ..state.clone() }, Vec::new())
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
