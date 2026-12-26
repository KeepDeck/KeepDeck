//! One terminal generation's history directory, from the terminal's opening
//! until nothing of it is left: whether records may go into it, when what is
//! left of it is removed again, and when it is left alone.
//!
//! A generation is known only from its opening until its directory is gone, or
//! until its closing, if none was made. One not known writes nothing, so a
//! write that comes behind its terminal's closing makes no directory anew. No
//! generation is used twice, and none that is leaving opens again.
//!
//! The first attempt to remove the directory may leave files behind, as a read
//! holds them or their removal failed, or both: a failure does not mean that
//! nothing is held. While a read holds any, the closing waits; with none, or
//! once none does, it tries once more, by itself. What that attempt leaves is
//! retained: nothing but the clean-up someone asks for tries it again, once
//! each time it is asked.
//!
//! The machine is of one generation, and none of it is what it keeps of one
//! not known. It does no work of its own: whoever holds the directory carries
//! out what a phase owes ([`work`]) and tells what came of it.

use keepdeck_fsm::{stay, to, Next, Owed};

/// Which attempt to remove the directory it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Attempt {
    First,
    /// The one made again: by itself, or for a clean-up.
    Repeat,
}

/// Where a generation known stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// Its terminal is open: the one phase records are written, read and
    /// removed one by one in. The directory is there once a write made it.
    Live,
    /// The directory and its files are being removed.
    Removing(Attempt),
    /// Files are left, some of them held by reads: they are removed again once
    /// none is.
    Held,
    /// Files are left, and stay until a clean-up is asked for.
    Retained,
}

/// What an attempt came to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The directory is gone with all its files, or never was.
    Gone,
    /// Something is left, whether an error was told or not; `held` by a read
    /// still, or by none.
    Left { held: bool },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// Its terminal opens: told once, before anything else of it.
    Opened,
    /// Its terminal is gone.
    Closed,
    /// The attempt is over.
    Tried(Attempt, Outcome),
    /// A read of it ended; `held` by another read still, or by none.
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

pub fn update(phase: &Option<Phase>, event: Event) -> Next<Option<Phase>, Effect> {
    let again = to(Some(Phase::Removing(Attempt::Repeat)));
    match (*phase, event) {
        (None, Event::Opened) => to(Some(Phase::Live)),
        (Some(Phase::Live), Event::Closed) => to(Some(Phase::Removing(Attempt::First))),
        (Some(Phase::Removing(asked)), Event::Tried(tried, outcome)) if tried == asked => {
            match (tried, outcome) {
                (_, Outcome::Gone) => to(None),
                (Attempt::First, Outcome::Left { held: true }) => to(Some(Phase::Held)),
                (Attempt::First, Outcome::Left { held: false }) => again,
                (Attempt::Repeat, Outcome::Left { .. }) => to(Some(Phase::Retained)),
            }
        }
        (Some(Phase::Held), Event::Released { held: false } | Event::Cleaned { held: false }) => {
            again
        }
        (Some(Phase::Retained), Event::Cleaned { .. }) => again,
        (
            None | Some(Phase::Live | Phase::Removing(_) | Phase::Held | Phase::Retained),
            Event::Opened
            | Event::Closed
            | Event::Tried(..)
            | Event::Released { .. }
            | Event::Cleaned { .. },
        ) => stay(),
    }
}

/// What `phase` owes: its attempt, while it is out.
pub fn work(phase: &Option<Phase>) -> Owed<Effect, Event> {
    match *phase {
        Some(Phase::Removing(attempt)) => Owed::nothing().run(Effect::Remove(attempt)),
        None | Some(Phase::Live | Phase::Held | Phase::Retained) => Owed::nothing(),
    }
}

#[cfg(test)]
mod tests;
