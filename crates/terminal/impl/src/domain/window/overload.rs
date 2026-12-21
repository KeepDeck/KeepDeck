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

use std::time::Duration;

use keepdeck_fsm::{stay, to, Next, Owed};

/// How long an overload lasts with no progress before it is overdue.
/// Provisional until the measurements of stage 05 tune it.
pub const OVERLOAD_WAIT: Duration = Duration::from_secs(1);

/// The overload of one Pane's window, if there is one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Overload {
    wait: Option<Wait>,
    /// The wait that starts next: each has its own number.
    next: u64,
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
    /// One of them was packed, or written and let go of.
    Progress,
    /// The wait of this number lasted [`OVERLOAD_WAIT`].
    Passed { wait: u64 },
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

    /// The same overload with a wait that starts now.
    fn anew(self) -> Self {
        Self {
            wait: Some(Wait {
                number: self.next,
                over: false,
            }),
            next: self.next + 1,
        }
    }
}

/// The timer of the wait under way.
pub fn work(state: &Overload) -> Owed<Effect, Event> {
    match state.wait {
        Some(Wait {
            number,
            over: false,
        }) => Owed::nothing().after(OVERLOAD_WAIT, Event::Passed { wait: number }),
        Some(Wait { over: true, .. }) | None => Owed::nothing(),
    }
}

/// What `event` does to the overload, and the effects it asks for.
pub fn update(state: &Overload, event: Event) -> Next<Overload, Effect> {
    match (event, state.wait) {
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

#[cfg(test)]
mod tests;
