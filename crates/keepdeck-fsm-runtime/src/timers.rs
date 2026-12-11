//! The timers a machine owes when it runs off the runtime — on a thread of
//! its own, on the main thread — kept by the runtime's rule for owed work
//! (`keep_owed`): a timer owed again, equal in delay and event, goes on and
//! is not restarted; a new one counts from when it is first owed; one no
//! longer owed is dropped, so its event never comes; and one that fired does
//! not fire again while it stays owed. Whoever runs the machine waits until
//! [`Timers::next`] and steps each event [`Timers::due`] gives, owing the
//! machine's work again after each.
//!
//! Plain bookkeeping on `Instant`s handed in: no task, no thread, no clock of
//! its own. The machines run this way owe only timers, so a `Work::Run` is
//! not taken.

use std::time::{Duration, Instant};

use keepdeck_fsm::{Owed, Work};

use super::keep_owed;

/// The timers a machine owes now: each one's delay and event, and when it
/// fires — `None` once it has fired.
pub struct Timers<E> {
    owed: Vec<((Duration, E), Option<Instant>)>,
}

impl<E> Default for Timers<E> {
    /// None owed.
    fn default() -> Timers<E> {
        Timers { owed: Vec::new() }
    }
}

impl<E: Clone + PartialEq> Timers<E> {
    /// The timers `owed` names, as of `now`: one already owed goes on, a new
    /// one fires its delay after `now`, and one not named is dropped.
    pub fn owe<F>(&mut self, owed: Owed<F, E>, now: Instant) {
        let wanted = owed
            .into_iter()
            .filter_map(|work| match work {
                Work::After(delay, event) => Some((delay, event)),
                Work::Run(_) => None,
            })
            .collect();
        keep_owed(
            &mut self.owed,
            wanted,
            |_| {},
            |(delay, _)| Some(now + *delay),
        );
    }

    /// When the soonest timer still to fire fires; `None` when none is.
    pub fn next(&self) -> Option<Instant> {
        self.owed.iter().filter_map(|(_, at)| *at).min()
    }

    /// The event of the soonest timer that has fired by `now`, which then
    /// fires no more; `None` when none has. Taken one at a time, the work
    /// owed again between them: a timer the step of an earlier one stopped
    /// owing never comes.
    pub fn due(&mut self, now: Instant) -> Option<E> {
        let ((_, event), at) = self
            .owed
            .iter_mut()
            .filter(|(_, at)| at.is_some_and(|at| at <= now))
            .min_by_key(|(_, at)| *at)?;
        *at = None;
        Some(event.clone())
    }
}

#[cfg(test)]
mod tests;
