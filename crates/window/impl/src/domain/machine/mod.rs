//! The window's machine: the one owner of the window's frame. It reads the
//! frame kept before the window is built, builds the window in it, and keeps
//! the window's phase — whether it is settled, which settled window it is,
//! and its web view's size — there for whoever subscribes.
//!
//! The rules it holds:
//!
//! - ONE FRAME. What is kept is one frame for every launch, or none — then
//!   the default; the window is built in it, and full screen is entered
//!   once the window is shown, when the frame kept says so. A window asked
//!   into full screen is in it, as the window itself says from the moment
//!   it is asked, until a reading says otherwise.
//! - THE FIRST READING SHOWS THE WINDOW. The window built is shown by its
//!   first reading, whichever way it comes: the one taken as it is built,
//!   or, when that one could not be taken, the first after it changed.
//! - QUIET SETTLES, AND QUIET SAVES. A window that changes is moving; once
//!   it has not changed for its quiet ([`QUIET`]), it is settled, its number goes up,
//!   and what is kept of it is saved — in full screen, only the flag. A
//!   reading equal to the last is no change.
//! - KEEPDECK NEVER MOVES THE WINDOW. Once built, the window is the
//!   person's and the system's: there is no effect that moves it.
//! - WHAT THE SYSTEM DOES AFTER A DISPLAY CHANGE IS NOT KEPT. A change that
//!   comes within [`DISPLAY_GRACE`] of a display change, or was still
//!   waiting for quiet when the display change was told, is not saved, even
//!   once it settles after the grace. The next change after the grace is.

#[cfg(test)]
mod tests;

use std::time::Duration;

use keepdeck_fsm::{stay, to, Next, Owed};

use super::frame::{Frame, Seen};
use super::phase::WindowPhase;

/// How long the app's window stays unchanged before it is settled.
pub const QUIET: Duration = Duration::from_millis(500);

/// How long after a display change a change of the window is the system's.
pub const DISPLAY_GRACE: Duration = Duration::from_secs(2);

/// Where the window is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Phase {
    /// The frame kept is being read.
    Loading,
    /// The window is being built.
    Building,
    /// The window changed; `quiet` is the attempt of the quiet it waits for.
    Moving { quiet: u64 },
    /// The window has been quiet since it last changed.
    Settled,
}

#[derive(Clone, Debug, PartialEq)]
pub struct State {
    /// How long the window stays unchanged before it is settled.
    pub quiet: Duration,
    /// The frame last asked to be kept: the one read, or the default when
    /// none was, until a quiet asks for another. A save that did not land is
    /// not told: the same frame settled again asks no save, so it reaches
    /// the disk only once the window changes.
    pub saved: Frame,
    pub phase: Phase,
    /// How many times the window has settled.
    pub n: u32,
    /// The window as last read; none before it is built.
    pub seen: Option<Seen>,
    /// The attempt of the grace after a display change; none outside one.
    pub grace: Option<u64>,
    /// The window's change since it last settled is the system's: it came
    /// within a grace, or before the display change was told.
    pub by_system: bool,
    /// The next attempt a quiet or a grace takes; never used twice.
    pub next: u64,
}

impl State {
    /// The frame kept is being read, and no window is built; once it is, it
    /// is settled after `quiet` unchanged.
    pub fn new(quiet: Duration) -> State {
        State {
            quiet,
            saved: Frame::default(),
            phase: Phase::Loading,
            n: 0,
            seen: None,
            grace: None,
            by_system: false,
            next: 0,
        }
    }

    /// The window's phase, as the page reads it.
    pub fn phase(&self) -> WindowPhase {
        WindowPhase {
            settled: self.phase == Phase::Settled,
            n: self.n,
            view: self.seen.map(|seen| seen.page),
        }
    }

    /// A new attempt, for a quiet or a grace.
    fn attempt(&mut self) -> u64 {
        let attempt = self.next;
        self.next += 1;
        attempt
    }

    /// The window changed to `seen`: it is moving, and waits for quiet anew.
    fn moved(&mut self, seen: Seen) {
        self.seen = Some(seen);
        self.by_system = self.grace.is_some();
        self.phase = Phase::Moving {
            quiet: self.attempt(),
        };
    }

    /// The window built, shown as first read, `seen`: it is moving, and
    /// asked into full screen when the frame kept says so. Asked into it,
    /// it is read as in it from now on — the window's own word from the
    /// moment it is asked, which no event brings until the window changes
    /// — so a quiet before its first reading in full screen keeps the flag,
    /// not the frame it was built in.
    fn shown(mut self, seen: Seen) -> Next<State, Effect> {
        let fullscreen = self.saved.fullscreen;
        self.moved(Seen {
            fullscreen: seen.fullscreen || fullscreen,
            ..seen
        });
        let shown = to(self);
        if fullscreen {
            shown.run(Effect::EnterFullscreen)
        } else {
            shown
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// The frame kept, or none — never kept, or not readable as one.
    Loaded(Option<Frame>),
    /// The window is built and shown, as first read.
    Built(Seen),
    /// The window, read after it changed. While the window is being built,
    /// the first reading of it: the one taken as it was built did not come.
    Changed(Seen),
    /// The system changed the displays connected.
    DisplaysChanged,
    /// The window has not changed for its quiet since the attempt named.
    Quiet(u64),
    /// The grace of the attempt named is over.
    GraceOver(u64),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    /// Read the frame kept.
    Load,
    /// Build the window from the frame.
    Build(Frame),
    /// Turn the window to full screen.
    EnterFullscreen,
    /// Keep the frame.
    Save(Frame),
}

pub fn update(state: &State, event: Event) -> Next<State, Effect> {
    let mut next = state.clone();
    match event {
        Event::Loaded(frame) => {
            if state.phase != Phase::Loading {
                return stay();
            }
            next.saved = frame.unwrap_or_default();
            next.phase = Phase::Building;
            to(next)
        }
        Event::Built(seen) => {
            if state.phase != Phase::Building {
                return stay();
            }
            next.shown(seen)
        }
        Event::Changed(seen) => match state.phase {
            Phase::Loading => stay(),
            Phase::Building => next.shown(seen),
            Phase::Moving { .. } | Phase::Settled => {
                if state.seen == Some(seen) {
                    return stay();
                }
                next.moved(seen);
                to(next)
            }
        },
        Event::Quiet(quiet) => {
            let (Phase::Moving { quiet: awaited }, Some(seen)) = (state.phase, state.seen) else {
                return stay();
            };
            if awaited != quiet {
                return stay();
            }
            next.phase = Phase::Settled;
            next.n += 1;
            let after = state.saved.after(&seen);
            if state.by_system || after == state.saved {
                return to(next);
            }
            next.saved = after;
            to(next).run(Effect::Save(after))
        }
        Event::DisplaysChanged => {
            next.grace = Some(next.attempt());
            next.by_system = true;
            to(next)
        }
        Event::GraceOver(grace) => {
            if state.grace != Some(grace) {
                return stay();
            }
            next.grace = None;
            to(next)
        }
    }
}

pub fn work(state: &State) -> Owed<Effect, Event> {
    let owed = match state.phase {
        Phase::Loading => Owed::nothing().run(Effect::Load),
        Phase::Building => Owed::nothing().run(Effect::Build(state.saved)),
        Phase::Moving { quiet } => Owed::nothing().after(state.quiet, Event::Quiet(quiet)),
        Phase::Settled => Owed::nothing(),
    };
    match state.grace {
        Some(grace) => owed.after(DISPLAY_GRACE, Event::GraceOver(grace)),
        None => owed,
    }
}
