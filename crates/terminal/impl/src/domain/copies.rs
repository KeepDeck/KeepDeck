//! One terminal's copies: the one being made, if any.
//!
//! A copy is made of the lines as they stood when it was taken, a part of
//! them at a time, apart from the screen: output goes on meanwhile. Only how
//! far it is is kept here; what it has still to read ([`portion`]), the text
//! it has so far ([`gathering`]) and who waits for it stay with whoever
//! carries it out, under the [`Turn`] it was asked at.
//!
//! - **One at a time.** A copy asked for ends the one before, however far
//!   that is.
//! - **Taken whole.** What it reads is taken once, when the screen is shown
//!   whole: never half an update.
//! - **A part at a time.** The next part goes once the one before is added,
//!   and waits for room when there is none.
//! - **Its end** is told once: when no part is left or wanted, when one
//!   cannot be read, when another copy is asked for, or when the screen falls.
//!
//! Whatever names a copy that is over changes nothing.

pub mod gathering;
pub mod portion;

use keepdeck_fsm::{stay, to, Next};

use super::clipboard::Turn;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Current {
    turn: Turn,
    phase: Phase,
}

/// What a copy goes on by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    /// By the screen shown whole; nothing of it is taken yet.
    Asked,
    /// By what its lines, or the part of them sent, come to.
    Reading,
    /// By room for its next part.
    Waiting,
}

/// The copy being made.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Copies {
    copy: Option<Current>,
}

/// What reaches a terminal's copies.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// A copy is asked for, at this turn.
    Asked(Turn),
    /// The screen is shown whole.
    Shown,
    /// The copy's lines are taken, or the part sent is added to its text:
    /// the next part may go.
    More(Turn),
    /// There is no room for its next part now.
    Full(Turn),
    /// There may be room for the part that waits.
    Room,
    /// Nothing more of the copy is read: its text is whole, or never will be.
    Over(Turn),
    /// The screen fell.
    Fell,
}

/// What the copies ask for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    /// Take what the copy reads, all of it, as it stands now.
    Take(Turn),
    /// Send its next part to be read.
    Part(Turn),
    /// The copy is over: let go of what it holds, and tell who waits for it
    /// what it came to.
    End(Turn),
}

impl Copies {
    /// The copy at `turn` in `phase`.
    fn at(turn: Turn, phase: Phase) -> Self {
        Self {
            copy: Some(Current { turn, phase }),
        }
    }

    /// Whether the copy being made is `turn`'s, and is being read.
    fn reads(&self, turn: Turn) -> bool {
        *self == Self::at(turn, Phase::Reading)
    }
}

/// What `event` does to the copies, and the effects it asks for.
pub fn update(state: &Copies, event: Event) -> Next<Copies, Effect> {
    match (event, state.copy) {
        (Event::Asked(turn), before) => {
            let asked = to(Copies::at(turn, Phase::Asked));
            match before {
                Some(before) => asked.run(Effect::End(before.turn)),
                None => asked,
            }
        }
        (Event::Shown, Some(Current { turn, phase: Phase::Asked })) => {
            to(Copies::at(turn, Phase::Reading)).run(Effect::Take(turn))
        }
        (Event::More(turn), _) if state.reads(turn) => stay().run(Effect::Part(turn)),
        (Event::Full(turn), _) if state.reads(turn) => to(Copies::at(turn, Phase::Waiting)),
        (Event::Room, Some(Current { turn, phase: Phase::Waiting })) => {
            to(Copies::at(turn, Phase::Reading)).run(Effect::Part(turn))
        }
        (Event::Over(turn), _) if state.reads(turn) => {
            to(Copies::default()).run(Effect::End(turn))
        }
        (Event::Fell, Some(Current { turn, .. })) => to(Copies::default()).run(Effect::End(turn)),
        // Nothing waits for it, or it is of a copy that is over.
        (
            Event::Shown
            | Event::More(_)
            | Event::Full(_)
            | Event::Room
            | Event::Over(_)
            | Event::Fell,
            _,
        ) => stay(),
    }
}
