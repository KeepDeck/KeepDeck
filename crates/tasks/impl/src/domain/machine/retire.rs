//! Turning the boards off (Р5, §5 Retire and CheckedOut): a board takes no
//! new intent, writes what it took while there is something to write, and
//! ends with a last step the store answers under its lock, in one order with
//! a replacement of its file — the point after which no replacement can pass
//! the board by.

use keepdeck_fsm::{stay, Next};

use super::write::{NotSaved, Phase};
use super::{settle, Condition, Effect, Ended, Facts, Held, Stage, State, Store, Writable};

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
    let mut facts = state.facts.clone();
    let rose = generation > facts.generation;
    if rose {
        facts.generation = generation;
        // Whether the new file takes writes is not known yet: wait to hear.
        facts.store = Store::Ready { writable: Writable::Pending };
    }
    let stage = match &state.stage {
        Stage::Loading { .. } | Stage::Unreadable { .. } => Stage::Done { why: Ended::Off },
        Stage::Ready(held) => Stage::Retiring { held: overlaid(held, rose, generation), checkout: None, checkouts: 0 },
        Stage::Retiring { held, checkout, checkouts } => Stage::Retiring { held: overlaid(held, rose, generation), checkout: *checkout, checkouts: *checkouts },
        // A forget is not stopped by the turn-off: the delete goes to its end.
        Stage::Forgetting(_) | Stage::Done { .. } => return stay(),
    };
    settle(State { facts, stage, ..state.clone() }, Vec::new())
}

fn overlaid(held: &Held, rose: bool, generation: u64) -> Box<Held> {
    let mut held = Held::clone(held);
    if rose {
        held.overlay = Some(generation);
    }
    Box::new(held)
}

/// Whether a retiring board is done writing, and how: with nothing in
/// flight or being read, a refusal gives up — in the generation it came
/// under — and nothing left to write is all written. While the store moves
/// its boards into a recovered file, the board waits.
pub(super) fn exit(held: &Held, facts: &Facts) -> Option<(Exit, u64)> {
    if held.reread.is_some() {
        return None;
    }
    if let Some(flight) = &held.flight {
        // A write held for its receipt is read again after the pause; one
        // whose receipt can be read no more is given up.
        return match &held.fault {
            Some(fault) if flight.phase == Phase::Confirming && !fault.retries() => Some((Exit::GivingUp, fault.generation)),
            _ => None,
        };
    }
    if let Some(fault) = &held.fault {
        return Some((Exit::GivingUp, fault.generation));
    }
    let owes = held.overlay.is_some() || held.rev > held.saved;
    match facts.store.read_only() {
        Some(Condition::Pending) if owes => None,
        Some(_) if owes => Some((Exit::GivingUp, facts.generation)),
        _ if owes => None,
        _ => Some((Exit::AllWritten, held.confirmed.generation)),
    }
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
    let mut facts = state.facts.clone();
    if generation > facts.generation {
        facts.generation = generation;
        facts.store = Store::Ready { writable: Writable::Pending };
    }
    settle(State { facts, stage: Stage::Retiring { held: Box::new(held), checkout: None, checkouts: *checkouts }, ..state.clone() }, Vec::new())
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
