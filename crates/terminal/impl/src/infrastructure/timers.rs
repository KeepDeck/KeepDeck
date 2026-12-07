//! The timers a machine owes when it runs off the runtime — on a feeder's
//! thread, on the main thread — kept by the runtime's rules
//! (`keepdeck-fsm-runtime`): a timer owed again, equal in delay and event,
//! goes on and is not restarted; a new one counts from when it is first
//! owed; one no longer owed is dropped, so its event never comes; and one
//! that fired does not fire again while it stays owed. Whoever runs the
//! machine waits until [`Timers::next`] and steps each event [`Timers::due`]
//! gives, owing the machine's work again after each.
//!
//! Plain bookkeeping on `Instant`s handed in: no thread, no clock of its own.
//! The machines run this way owe only timers, so a `Work::Run` is not taken.

use std::time::{Duration, Instant};

use keepdeck_fsm::{Owed, Work};

/// One owed timer: its delay and event, its identity, and when it fires —
/// `None` once it has fired.
struct Timer<E> {
    delay: Duration,
    event: E,
    at: Option<Instant>,
}

/// The timers a machine owes now.
pub(crate) struct Timers<E> {
    owed: Vec<Timer<E>>,
}

impl<E: Clone + PartialEq> Timers<E> {
    /// None owed.
    pub fn new() -> Timers<E> {
        Timers { owed: Vec::new() }
    }

    /// The timers `owed` names, as of `now`: one already owed goes on, a new
    /// one fires its delay after `now`, and one not named is dropped.
    pub fn owe<F>(&mut self, owed: Owed<F, E>, now: Instant) {
        let wanted: Vec<(Duration, E)> = owed
            .into_iter()
            .filter_map(|work| match work {
                Work::After(delay, event) => Some((delay, event)),
                Work::Run(_) => None,
            })
            .collect();
        self.owed.retain(|timer| {
            wanted
                .iter()
                .any(|(delay, event)| timer.delay == *delay && timer.event == *event)
        });
        for (delay, event) in wanted {
            let already = self
                .owed
                .iter()
                .any(|timer| timer.delay == delay && timer.event == event);
            if !already {
                self.owed.push(Timer {
                    delay,
                    event,
                    at: Some(now + delay),
                });
            }
        }
    }

    /// When the soonest timer still to fire fires; `None` when none is.
    pub fn next(&self) -> Option<Instant> {
        self.owed.iter().filter_map(|timer| timer.at).min()
    }

    /// The event of the soonest timer that has fired by `now`, which then
    /// fires no more; `None` when none has. Taken one at a time, the work
    /// owed again between them: a timer the step of an earlier one stopped
    /// owing never comes.
    pub fn due(&mut self, now: Instant) -> Option<E> {
        let soonest = self
            .owed
            .iter_mut()
            .filter(|timer| timer.at.is_some_and(|at| at <= now))
            .min_by_key(|timer| timer.at)?;
        soonest.at = None;
        Some(soonest.event.clone())
    }
}

#[cfg(test)]
mod tests;
