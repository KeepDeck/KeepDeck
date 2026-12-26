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
//! - **What was selected.** A copy of a selection a word or a line of which is
//!   still read waits for that: nothing is copied once the selection is
//!   dropped meanwhile, and one that could not be read is copied by the cells
//!   it shows. A copy of the whole buffer waits for none.
//! - **Taken whole.** What it reads is taken once, when the screen is shown
//!   whole: never half an update.
//! - **A part at a time.** The next part goes once the one before is added,
//!   and waits for room when there is none.
//! - **Its end** is told once: when no part is left or wanted, when one
//!   cannot be read, when it is given up for the files it keeps, when its
//!   selection is dropped, when another copy is asked for, or when the screen
//!   falls.
//!
//! Whatever names a copy that is over changes nothing.

pub mod gathering;
pub mod portion;
pub(super) mod rectangle;

use keepdeck_fsm::{stay, to, Next};

use super::clipboard::Turn;
use super::layout::ViewId;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Current {
    turn: Turn,
    phase: Phase,
}

/// What a copy goes on by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    /// By what is still read of this view's selection.
    Selected(ViewId),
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
    /// A copy is asked for, at `turn`: of the selection of `reading`, when a
    /// word or a line of it is still read.
    Asked {
        turn: Turn,
        reading: Option<ViewId>,
    },
    /// The selection of `view` is read no more: it `stands` as it is now, or
    /// is dropped.
    Selected { view: ViewId, stands: bool },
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
    /// Tell once the screen is shown whole ([`Event::Shown`]).
    Show,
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

    /// Whether the copy being made is `turn`'s, and its lines are taken.
    fn taken(&self, turn: Turn) -> bool {
        self.reads(turn) || *self == Self::at(turn, Phase::Waiting)
    }
}

/// What `event` does to the copies, and the effects it asks for.
pub fn update(state: &Copies, event: Event) -> Next<Copies, Effect> {
    match (event, state.copy) {
        (Event::Asked { turn, reading }, before) => {
            let asked = to(Copies::at(
                turn,
                reading.map_or(Phase::Asked, Phase::Selected),
            ));
            let ends = before.map(|before| Effect::End(before.turn));
            let shows = reading.is_none().then_some(Effect::Show);
            ends.into_iter().chain(shows).fold(asked, Next::run)
        }
        (
            Event::Selected { view, stands },
            Some(Current {
                turn,
                phase: Phase::Selected(of),
            }),
        ) if of == view => {
            if stands {
                to(Copies::at(turn, Phase::Asked)).run(Effect::Show)
            } else {
                to(Copies::default()).run(Effect::End(turn))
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
        (Event::Over(turn), _) if state.taken(turn) => {
            to(Copies::default()).run(Effect::End(turn))
        }
        (Event::Fell, Some(Current { turn, .. })) => to(Copies::default()).run(Effect::End(turn)),
        // Nothing waits for it, or it is of a copy that is over.
        (
            Event::Selected { .. }
            | Event::Shown
            | Event::More(_)
            | Event::Full(_)
            | Event::Room
            | Event::Over(_)
            | Event::Fell,
            _,
        ) => stay(),
    }
}
