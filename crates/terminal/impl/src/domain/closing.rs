//! The closing of one terminal generation's history directory, once its terminal
//! is gone: when what is left of it is removed again, and when it is left alone.
//!
//! The first attempt may leave files behind, as a read holds them or their
//! removal failed, or both: a failure does not mean that nothing is held. While
//! a read holds any, the closing waits; with none, or once none does, it tries
//! once more, by itself. What that attempt leaves is retained: nothing but the
//! clean-up someone asks for tries it again, once each time it is asked.
//!
//! The machine does no work of its own: whoever holds the directory carries out
//! what a phase owes ([`work`]) and tells what came of it.

use keepdeck_fsm::{stay, to, Next, Owed};

/// Which attempt to remove the directory it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Attempt {
    First,
    /// The one made again: by itself, or for a clean-up.
    Repeat,
}

/// Where the closing stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// The directory and its files are being removed.
    Removing(Attempt),
    /// Files are left, some of them held by reads: they are removed again once
    /// none is.
    Held,
    /// Files are left, and stay until a clean-up is asked for.
    Retained,
    /// Nothing is left.
    Gone,
}

/// What an attempt came to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The directory is gone with all its files.
    Gone,
    /// Something is left, whether an error was told or not; `held` by a read
    /// still, or by none.
    Left { held: bool },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// The attempt is over.
    Tried(Attempt, Outcome),
    /// A read of it ended, or its closing was asked for again; `held` by
    /// another read still, or by none.
    Released { held: bool },
    /// What the histories left behind is asked to be removed again; `held` as
    /// above.
    Cleaned { held: bool },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    /// The directory and what is left in it removed; [`Event::Tried`] tells
    /// what came of it.
    Remove(Attempt),
}

impl Phase {
    /// A closing just begun.
    pub fn begun() -> Self {
        Self::Removing(Attempt::First)
    }
}

pub fn update(phase: &Phase, event: Event) -> Next<Phase, Effect> {
    let again = to(Phase::Removing(Attempt::Repeat));
    match (*phase, event) {
        (Phase::Removing(asked), Event::Tried(tried, outcome)) if tried == asked => {
            match (tried, outcome) {
                (_, Outcome::Gone) => to(Phase::Gone),
                (Attempt::First, Outcome::Left { held: true }) => to(Phase::Held),
                (Attempt::First, Outcome::Left { held: false }) => again,
                (Attempt::Repeat, Outcome::Left { .. }) => to(Phase::Retained),
            }
        }
        (Phase::Held, Event::Released { held: false } | Event::Cleaned { held: false }) => again,
        (Phase::Retained, Event::Cleaned { .. }) => again,
        (
            Phase::Removing(_) | Phase::Held | Phase::Retained | Phase::Gone,
            Event::Tried(..) | Event::Released { .. } | Event::Cleaned { .. },
        ) => stay(),
    }
}

/// What `phase` owes: its attempt, while it is out.
pub fn work(phase: &Phase) -> Owed<Effect, Event> {
    match *phase {
        Phase::Removing(attempt) => Owed::nothing().run(Effect::Remove(attempt)),
        Phase::Held | Phase::Retained | Phase::Gone => Owed::nothing(),
    }
}

#[cfg(test)]
mod tests;
