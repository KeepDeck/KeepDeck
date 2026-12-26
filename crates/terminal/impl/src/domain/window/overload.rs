//! How long the bodies that wait outside one Pane's protected window may stay
//! over their allowance ([`MAX_BEYOND_WINDOW_BYTES`](super)) before the
//! oldest history goes for it. One wait is for every cut made for memory's
//! sake: to grow past a further limit meanwhile starts none.
//!
//! A burst of output gets ahead of the packing and the writing, and they catch
//! up by themselves. So the overload is given [`OVERLOAD_WAIT`] from its start,
//! and as much again from each progress on what waits: a body of it packed, or
//! one written and let go of. Once that passes with none, the overload is
//! overdue ([`Overload::overdue`]) until it ends or makes progress, and the
//! window is looked at anew, with no output to wait for. Whether history goes
//! for it is for [`decide`](super::decide) to say, from the bodies as they are
//! then.
//!
//! Output is no progress, nor is a write tried in vain. A window back within
//! the allowance ends the wait, and the next overload gets one of its own.
//!
//! The same bodies tell whether the Pane's output is let in or held back
//! ([`Overload::held`]), so that the writing catches up before anything is
//! cut. It is held once they are over the allowance and writing them may go
//! on, and let in once they are well below it, or nothing can be written now.
//! A hold trusts the writing no longer than it gets somewhere: only a body
//! written and let go of tells that. Not one packed, not a write begun, and
//! not fewer bytes, which a cut gives as well. [`HOLD_WAIT`] with none lets
//! the output in, and it is not held again until one comes. Where nothing can
//! be written now, the output goes in but the wait goes on: held again, it is
//! for what is left of it, so a worker that hangs gets one wait, however often
//! frames open or the size changes. No way out needs any output to come.

use std::time::Duration;

use keepdeck_fsm::{stay, to, Next, Owed};

/// How long an overload lasts with no progress before it is overdue.
/// Provisional until the measurements of stage 05 tune it.
pub const OVERLOAD_WAIT: Duration = Duration::from_secs(1);

/// How long after the output is held it is let in, with no body written and let
/// go of. The time it is hindered counts. Provisional as well.
pub const HOLD_WAIT: Duration = Duration::from_secs(1);

/// The overload of one Pane's window, if there is one, and whether the Pane's
/// output is held for it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Overload {
    wait: Option<Wait>,
    intake: Intake,
    /// The wait that starts next: each has its own number.
    next: u64,
}

/// Whether the Pane's output is let in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Intake {
    #[default]
    Open,
    /// Held back, for the wait of this number since it was, or since the last
    /// body let go of.
    Held { wait: u64 },
    /// Let in while nothing can be written, that wait still under way: held
    /// again, it is for the same one.
    Hindered { wait: u64 },
    /// Let in once that wait passed, and not held until a body written is let
    /// go of.
    Spent,
}

/// The wait since the overload began, or since the last progress on it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Wait {
    number: u64,
    over: bool,
}

/// What reaches it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// The bodies that wait are found over their allowance.
    Over,
    /// They are found within it, or there are none any more.
    Within,
    /// One of them was packed. One written and let go of is
    /// [`Released`](Event::Released).
    Progress,
    /// The wait of this number lasted [`OVERLOAD_WAIT`].
    Passed { wait: u64 },
    /// They are over what the output is held at, and writing them may go on.
    Crowded,
    /// They are down to what it is let in again at.
    Drained,
    /// Writing them cannot go on now, or it cannot be told: no writing, a
    /// frame open, the size not settled, no screen any more.
    Hindered,
    /// One written was let go of, its bytes gone by that and by no cut:
    /// progress as a packing is, and what a hold waits for.
    Released,
    /// The hold's wait of this number lasted [`HOLD_WAIT`].
    Stalled { wait: u64 },
}

/// What it asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    /// Decide by the window as it is now.
    Look,
}

impl Overload {
    /// Whether it lasted its wait with no progress.
    pub fn overdue(&self) -> bool {
        self.wait.is_some_and(|wait| wait.over)
    }

    /// Whether the Pane's output is held back.
    pub fn held(&self) -> bool {
        matches!(self.intake, Intake::Held { .. })
    }

    /// Whether the output is let in for want of writing, not because it caught
    /// up: nothing could be written, or the hold's wait passed. The next look
    /// at the window may hold it again.
    pub fn gave_way(&self) -> bool {
        matches!(self.intake, Intake::Hindered { .. } | Intake::Spent)
    }

    /// The same overload with a wait that starts now.
    fn anew(self) -> Self {
        Self {
            wait: Some(Wait {
                number: self.next,
                over: false,
            }),
            next: self.next + 1,
            ..self
        }
    }

    /// The output held, for a wait that starts now.
    fn hold(self) -> Self {
        Self {
            intake: Intake::Held { wait: self.next },
            next: self.next + 1,
            ..self
        }
    }

    /// The same overload with the output's `intake`.
    fn taking(self, intake: Intake) -> Self {
        Self { intake, ..self }
    }

    /// A body written was let go of: the overload's wait starts anew, and the
    /// hold's as well while the output is held; let in, no wait of a hold is
    /// left, passed or under way.
    fn released(self) -> Self {
        let waiting = if self.wait.is_some() { self.anew() } else { self };
        match self.intake {
            Intake::Held { .. } => waiting.hold(),
            Intake::Open | Intake::Hindered { .. } | Intake::Spent => {
                waiting.taking(Intake::Open)
            }
        }
    }
}

/// The timers of the waits under way: the overload's, and the hold's.
pub fn work(state: &Overload) -> Owed<Effect, Event> {
    let owed = match state.wait {
        Some(Wait {
            number,
            over: false,
        }) => Owed::nothing().after(OVERLOAD_WAIT, Event::Passed { wait: number }),
        Some(Wait { over: true, .. }) | None => Owed::nothing(),
    };
    match state.intake {
        Intake::Held { wait } | Intake::Hindered { wait } => {
            owed.after(HOLD_WAIT, Event::Stalled { wait })
        }
        Intake::Open | Intake::Spent => owed,
    }
}

/// What `event` does to the overload, and the effects it asks for.
pub fn update(state: &Overload, event: Event) -> Next<Overload, Effect> {
    match (event, state.wait) {
        (Event::Crowded | Event::Drained | Event::Hindered | Event::Stalled { .. }, _) => {
            take(state, event)
        }
        (Event::Released, _) => match state.released() {
            released if released == *state => stay(),
            released => to(released),
        },
        (Event::Over, None) | (Event::Progress, Some(_)) => to(state.anew()),
        (Event::Within, Some(_)) => to(Overload {
            wait: None,
            ..*state
        }),
        (
            Event::Passed { wait },
            Some(Wait {
                number,
                over: false,
            }),
        ) if wait == number => to(Overload {
            wait: Some(Wait { number, over: true }),
            ..*state
        })
        .run(Effect::Look),
        // It waits already, or there is nothing to wait for.
        (Event::Over | Event::Within | Event::Progress | Event::Passed { .. }, _) => stay(),
    }
}

/// What `event`, one that is the output's alone, does to its intake.
fn take(state: &Overload, event: Event) -> Next<Overload, Effect> {
    match (event, state.intake) {
        (Event::Crowded, Intake::Open) => to(state.hold()),
        (Event::Crowded, Intake::Hindered { wait }) => to(state.taking(Intake::Held { wait })),
        (Event::Hindered, Intake::Held { wait }) => to(state.taking(Intake::Hindered { wait })),
        (Event::Drained, Intake::Held { .. } | Intake::Hindered { .. }) => {
            to(state.taking(Intake::Open))
        }
        (
            Event::Stalled { wait: passed },
            Intake::Held { wait } | Intake::Hindered { wait },
        ) if passed == wait => to(state.taking(Intake::Spent)),
        // It is held or let in already, not to be held yet, or the wait that
        // passed is not the one under way.
        _ => stay(),
    }
}

#[cfg(test)]
mod tests;
