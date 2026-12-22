//! The price list's machine: the one owner of when the makers' prices are
//! looked at. What a look brings is the ledger's to write, and what a line of
//! the list means is [`super::catalogue`]'s.
//!
//! The rules it holds:
//!
//! - ONCE A DAY, AND WITHIN THE HOUR FOR A MODEL NEW TO THE LIST. A booked
//!   model no maker lists has no cost until the list names it.
//! - ONE THAT STAYS UNLISTED IS ASKED FOR EVER MORE RARELY, down to once a
//!   day. The pause is as long as the model had been in use at the last look,
//!   so it doubles from look to look, and a restart does not begin it anew.
//! - THE CLOCK DECIDES, NOT A TIMER. A timer stands still while the machine
//!   sleeps, so the clock is read every few minutes.
//! - THE VALIDATOR IS THE LEDGER'S. A list that was fetched and never written
//!   must be fetched whole again: "not changed" would then hide its prices.

#[cfg(test)]
mod tests;

use std::time::Duration;

use keepdeck_fsm::{stay, to, Next, Owed};

use super::catalogue::CatalogueEntry;
use super::ledger::Looked;

const MINUTE_MS: f64 = 60.0 * 1000.0;

/// How long the list is good for.
const DAY_MS: f64 = 24.0 * 60.0 * MINUTE_MS;

/// The shortest pause between two looks. With the time between two readings
/// of the clock it stays within the hour.
const SOON_MS: f64 = 45.0 * MINUTE_MS;

/// The first look waits for the app to finish starting.
const AT_START: Duration = Duration::from_secs(60);

/// How often the clock is read.
const CLOCK: Duration = Duration::from_secs(10 * 60);

/// How long to wait after a look that failed.
const AFTER_FAILURE: Duration = Duration::from_secs(60 * 60);

/// How long a look may take before its answer is given up on.
const DEADLINE: Duration = Duration::from_secs(2 * 60);

#[derive(Clone, Debug, PartialEq)]
enum Step {
    /// The ledger has not said yet when the list was last looked at.
    Unknown,
    Waiting { ticket: u64, pause: Duration },
    ReadingClock { ticket: u64 },
    Looking { ticket: u64, etag: Option<String> },
}

#[derive(Clone, Debug, PartialEq)]
pub struct State {
    step: Step,
    /// As the ledger last wrote it.
    looked: Looked,
    unlisted: Option<f64>,
    /// The last look of this run, written or not.
    answered: Option<f64>,
    /// The next ticket; never used twice.
    next: u64,
}

impl Default for State {
    fn default() -> State {
        State { step: Step::Unknown, looked: Looked::default(), unlisted: None, answered: None, next: 0 }
    }
}

/// What a look brought.
#[derive(Clone, Debug, PartialEq)]
pub struct Answer {
    /// None when the list has not changed.
    pub entries: Option<Vec<CatalogueEntry>>,
    pub etag: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// What the ledger holds: the last look it wrote, and when the newest of
    /// the booked models no maker lists was first used.
    Ledger { looked: Looked, unlisted: Option<f64> },
    ClockDue(u64),
    Clock { ticket: u64, now: f64 },
    /// The list was looked at, at `at` by the clock.
    Looked { ticket: u64, answer: Answer, at: f64 },
    Failed(u64),
    NoAnswer(u64),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    ReadClock { ticket: u64 },
    /// Ask for the list, unless it is still the one of `etag`.
    Look { ticket: u64, etag: Option<String> },
    /// This is for the ledger to write.
    HandOver { answer: Answer, at: f64 },
}

impl State {
    fn ticket(&mut self) -> u64 {
        let ticket = self.next;
        self.next += 1;
        ticket
    }

    fn wait(&mut self, pause: Duration) {
        self.step = Step::Waiting { ticket: self.ticket(), pause };
    }

    fn due(&self, now: f64) -> bool {
        let Some(last) = self.answered.or(self.looked.at) else { return true };
        let pause = self.unlisted.map_or(DAY_MS, |first_used| (last - first_used).clamp(SOON_MS, DAY_MS));
        // A look dated ahead of the clock was dated by a wrong one.
        now < last || now >= last + pause
    }
}

pub fn update(state: &State, event: Event) -> Next<State, Effect> {
    let mut next = state.clone();
    match (event, &state.step) {
        (Event::Ledger { looked, unlisted }, step) => {
            next.looked = looked;
            next.unlisted = unlisted;
            if *step == Step::Unknown {
                next.wait(AT_START);
            }
            to(next)
        }
        (Event::ClockDue(ticket), Step::Waiting { ticket: awaited, .. }) if ticket == *awaited => {
            next.step = Step::ReadingClock { ticket: next.ticket() };
            to(next)
        }
        (Event::Clock { ticket, now }, Step::ReadingClock { ticket: awaited }) if ticket == *awaited => {
            if next.due(now) {
                next.step = Step::Looking { ticket: next.ticket(), etag: next.looked.etag.clone() };
            } else {
                next.wait(CLOCK);
            }
            to(next)
        }
        (Event::Looked { ticket, answer, at }, Step::Looking { ticket: awaited, .. }) if ticket == *awaited => {
            next.answered = Some(at);
            next.wait(CLOCK);
            to(next).run(Effect::HandOver { answer, at })
        }
        (Event::Failed(ticket) | Event::NoAnswer(ticket), Step::Looking { ticket: awaited, .. }) if ticket == *awaited => {
            next.wait(AFTER_FAILURE);
            to(next)
        }
        // Answers and timers of a ticket that is over.
        (Event::ClockDue(_) | Event::Clock { .. } | Event::Looked { .. } | Event::Failed(_) | Event::NoAnswer(_), _) => stay(),
    }
}

pub fn work(state: &State) -> Owed<Effect, Event> {
    match &state.step {
        Step::Unknown => Owed::nothing(),
        Step::Waiting { ticket, pause } => Owed::nothing().after(*pause, Event::ClockDue(*ticket)),
        Step::ReadingClock { ticket } => Owed::nothing().run(Effect::ReadClock { ticket: *ticket }),
        Step::Looking { ticket, etag } => {
            Owed::nothing().run(Effect::Look { ticket: *ticket, etag: etag.clone() }).after(DEADLINE, Event::NoAnswer(*ticket))
        }
    }
}
