//! Turning the boards off (Р5, §5 Retire and CheckedOut): a board takes no
//! new intent, writes what it took while there is something to write, and
//! ends with a last step the store answers under its lock, in one order with
//! a replacement of its file — the point after which no replacement can pass
//! the board by.

use keepdeck_fsm::{stay, Next};

use super::facts::learned;
use super::write::{Fault, NotSaved, Phase};
use super::{settle, Condition, Effect, Ended, Facts, Held, Stage, State};

/// Why a retiring board checks out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Exit {
    /// Everything it took is written.
    AllWritten,
    /// Its writes do not get through: the last outcome is a refusal.
    GivingUp,
}

/// The last step asked of the store: is `generation` still its file?
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Checkout {
    pub attempt: u32,
    pub generation: u64,
    pub exit: Exit,
}

/// The boards are being turned off; `generation` is the store's, read under
/// its lock once a recovery in progress had closed — so a board learns of a
/// replaced file from this event itself, even while the fact is on its way.
pub(super) fn retire(state: &State, generation: u64) -> Next<State, Effect> {
    // A forget is not stopped by the turn-off: the delete goes to its end.
    if matches!(state.stage, Stage::Forgetting(_) | Stage::Done { .. }) {
        return stay();
    }
    let mut next = state.clone();
    learned(&mut next, generation);
    let stage = match next.stage {
        Stage::Loading { .. } | Stage::Unreadable { .. } => Stage::Done { why: Ended::Off },
        Stage::Ready(held) => Stage::Retiring { held, checkout: None, checkouts: 0 },
        retiring @ (Stage::Retiring { .. } | Stage::Forgetting(_) | Stage::Done { .. }) => retiring,
    };
    settle(State { stage, ..next }, Vec::new())
}

/// Whether a retiring board is done writing, and how: with nothing in
/// flight or being read, a refusal gives up — in the generation it came
/// under — and nothing left to write is all written. While the store moves
/// its boards into a recovered file, the board waits; once its facts say it
/// lastingly takes no write, the board gives up under the file it knows.
pub(super) fn exit(held: &Held, facts: &Facts) -> Option<(Exit, u64)> {
    if held.reread.is_some() {
        return None;
    }
    if let Some(flight) = &held.flight {
        // A write held for its receipt is read again after the pause, and one
        // whose outcome is lost is sent again — until the receipt can be read
        // no more, or the store lastingly takes no write: then the board
        // gives up, the write kept as it was, its outcome not known.
        return match &held.fault {
            Some(fault) if flight.phase == Phase::Confirming && !fault.retries() => Some((Exit::GivingUp, fault.generation)),
            _ if flight.phase != Phase::Flying && lastingly_read_only(facts) => Some((Exit::GivingUp, facts.generation)),
            _ => None,
        };
    }
    if let Some(fault) = &held.fault {
        return (!waits_out(fault, facts)).then_some((Exit::GivingUp, fault.generation));
    }
    // What it owes is what was asked of it: a team pruned with nobody asking
    // is pruned again at the next load, and never holds a turn-off.
    let owes = held.overlay.is_some() || !held.unsaved.is_empty();
    match (owes, lastingly_read_only(facts)) {
        (true, true) => Some((Exit::GivingUp, facts.generation)),
        (true, false) => None,
        (false, _) => Some((Exit::AllWritten, held.confirmed.generation)),
    }
}

/// Whether the facts say the store lastingly takes no write: damaged,
/// missing, too new, or its boards' move failed — not while they are moving.
fn lastingly_read_only(facts: &Facts) -> bool {
    facts.store.read_only().is_some_and(|condition| condition != Condition::Pending)
}

/// Whether a retiring board waits out a write refused by a store that takes
/// none now: while its boards are moving in, or while its facts still say
/// it takes them, the pause tries again; once they say it lastingly takes
/// none, the board gives up.
pub(super) fn waits_out(fault: &Fault, facts: &Facts) -> bool {
    fault.code == NotSaved::ReadOnly && !lastingly_read_only(facts)
}

/// The store answered the last step `attempt`: its file is of `generation`.
/// The one the board wrote in, or gave up in — the board's life ends, and
/// what is still owed is not saved. Another — a recovery came after a quick
/// turn on: the refusal was the old file's, the board's changes stay, and
/// it owes the new file an overlay first.
pub(super) fn checked_out(state: &State, attempt: u32, generation: u64) -> Next<State, Effect> {
    let Stage::Retiring { held, checkout: Some(checkout), checkouts } = &state.stage else { return stay() };
    if checkout.attempt != attempt {
        return stay();
    }
    if generation == checkout.generation {
        let mut held = Held::clone(held);
        let mut effects = Vec::new();
        let rev = held.rev;
        super::write::tell_not_saved(&mut held, rev, &NotSaved::Off, &mut effects);
        return settle(State { stage: Stage::Done { why: Ended::Off }, ..state.clone() }, effects);
    }
    let mut held = Held::clone(held);
    held.fault = None;
    held.overlay = Some(generation.max(state.facts.generation));
    let mut next = State { stage: Stage::Retiring { held: Box::new(held), checkout: None, checkouts: *checkouts }, ..state.clone() };
    learned(&mut next, generation);
    settle(next, Vec::new())
}

/// The last step a retiring board owes now, if it is done writing: a new
/// attempt when there is none, or when how it is done has changed.
pub(super) fn check(held: &Held, facts: &Facts, checkout: &mut Option<Checkout>, checkouts: &mut u32) {
    let Some((exit, generation)) = exit(held, facts) else {
        *checkout = None;
        return;
    };
    if checkout.is_some_and(|owed| owed.exit == exit && owed.generation == generation) {
        return;
    }
    *checkouts += 1;
    *checkout = Some(Checkout { attempt: *checkouts, generation, exit });
}
