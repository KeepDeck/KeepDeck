//! The machine of the days an agent reported on. A first report often books
//! nothing yet, so the ledger learns of a day late, or never.
//!
//! The rules it holds:
//!
//! - A DAY IS NEVER TAKEN BACK, neither by a closed pane nor by a restart.
//! - OF EACH DAY THE EARLIEST AND THE LATEST REPORT ARE KEPT, with the day as
//!   it was called then. Read in another zone, a day that was seen in one
//!   becomes parts of two, and each of the two holds one of them.
//! - A NEW DAY IS WRITTEN AT ONCE, a new earliest or latest report every five
//!   minutes at most: only a change of zone could ever show it.
//! - A file that is not understood is kept before it is written over; one
//!   that cannot be read is waited for; one of a newer build is neither read
//!   nor written over.

#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::time::Duration;

use keepdeck_calendar::{Day, Zone};
use keepdeck_fsm::{stay, to, Next, Owed};

use super::files::{OnDisk, Read, Trouble, Turns};

/// How long a change without a new day waits after a write.
const REST: Duration = Duration::from_secs(5 * 60);

/// The reports of a day, unix ms.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reports {
    pub first: i64,
    pub last: i64,
}

pub type Days = BTreeMap<Day, Reports>;

/// What the file is.
#[derive(Clone, Debug, PartialEq)]
pub enum Filed {
    Days(Days),
    /// Of a newer build.
    Newer,
}

/// The days of these reports, told at `now` by whoever saw them. One dated
/// ahead of the clock counts as now; one that carries no time is none.
pub fn days(reports: &[f64], now: i64, zone: &Zone) -> Days {
    let mut days = Days::new();
    for at in reports.iter().filter(|at| at.is_finite() && **at >= 1.0).map(|at| (*at as i64).min(now)) {
        if let Some(day) = Day::of(at, zone) {
            add(&mut days, day, Reports { first: at, last: at });
        }
    }
    days
}

fn add(days: &mut Days, day: Day, more: Reports) {
    let held = days.entry(day).or_insert(more);
    *held = Reports { first: held.first.min(more.first), last: held.last.max(more.last) };
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Read { ticket: u64, file: Read<Filed> },
    /// None when no copy could be made.
    DamagedKept { ticket: u64, kept_as: Option<String> },
    Written { ticket: u64, landed: bool },
    /// The next try with the file.
    Rested(u64),
    /// The write of this number is long enough ago for the next.
    WriteAgain(u64),
    Reported(Days),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    Read { ticket: u64 },
    /// Keep a copy of what is not understood, before it is written over.
    KeepDamaged { ticket: u64 },
    Write { ticket: u64, days: Days },
}

#[derive(Clone, Debug, PartialEq)]
enum Op {
    Read,
    KeepDamaged,
    Write(Days),
}

#[derive(Clone, Debug, PartialEq)]
pub struct State {
    lies: OnDisk<Filed>,
    turns: Turns<Op>,
    /// Under this name lies what was not understood.
    damaged: Option<String>,
    days: Days,
    writes: u64,
    /// The last write is not long ago.
    rests: bool,
}

impl State {
    /// At the start of the app: the file is to be read.
    pub fn started() -> State {
        let mut state = State { lies: OnDisk::Unread, turns: Turns::default(), damaged: None, days: Days::new(), writes: 0, rests: false };
        state.go_on();
        state
    }

    /// The earliest and the latest report of each day; none while the file is
    /// not read.
    pub fn days(&self) -> Option<&Days> {
        (self.lies != OnDisk::Unread).then_some(&self.days)
    }

    /// What the user should know of the file.
    pub fn trouble(&self) -> Option<Trouble> {
        match self.lies {
            OnDisk::Unread if self.turns.is_failing() => Some(Trouble::Unreadable),
            OnDisk::Holds(Filed::Newer) => Some(Trouble::NotWritten),
            _ if self.turns.is_failing() => Some(Trouble::NotWritten),
            _ => Some(Trouble::Damaged { kept_as: self.damaged.clone()? }),
        }
    }

    fn hear(&mut self, event: Event) {
        match event {
            Event::Read { ticket, file } => {
                if self.turns.over(ticket, file != Read::Refused).is_none() || file == Read::Refused {
                    return;
                }
                if let Read::Held(Filed::Days(days)) = &file {
                    self.join(days);
                }
                self.lies = file.into();
            }
            Event::DamagedKept { ticket, kept_as } => {
                if self.turns.over(ticket, kept_as.is_some()).is_some() && kept_as.is_some() {
                    self.lies = OnDisk::Nothing;
                    self.damaged = kept_as;
                }
            }
            Event::Written { ticket, landed } => {
                if let (Some(Op::Write(days)), true) = (self.turns.over(ticket, landed), landed) {
                    self.lies = OnDisk::Holds(Filed::Days(days));
                    self.writes += 1;
                    self.rests = true;
                }
            }
            Event::Rested(ticket) => self.turns.rested(ticket),
            Event::WriteAgain(write) => self.rests &= write != self.writes,
            Event::Reported(days) => self.join(&days),
        }
    }

    fn join(&mut self, days: &Days) {
        for (day, reports) in days {
            add(&mut self.days, *day, *reports);
        }
    }

    fn go_on(&mut self) {
        if !self.turns.is_free() {
            return;
        }
        let op = match &self.lies {
            OnDisk::Unread => Op::Read,
            OnDisk::Damaged => Op::KeepDamaged,
            OnDisk::Holds(Filed::Newer) => return,
            OnDisk::Nothing if self.days.is_empty() => return,
            OnDisk::Holds(Filed::Days(held)) if *held == self.days || (self.rests && held.len() == self.days.len()) => return,
            OnDisk::Nothing | OnDisk::Holds(Filed::Days(_)) => Op::Write(self.days.clone()),
        };
        self.turns.start(op);
    }
}

pub fn update(state: &State, event: Event) -> Next<State, Effect> {
    let mut next = state.clone();
    next.hear(event);
    next.go_on();
    if next == *state {
        return stay();
    }
    to(next)
}

pub fn work(state: &State) -> Owed<Effect, Event> {
    let mut owed = Owed::nothing();
    if let Some((ticket, op)) = state.turns.doing() {
        owed = owed.run(match op.clone() {
            Op::Read => Effect::Read { ticket },
            Op::KeepDamaged => Effect::KeepDamaged { ticket },
            Op::Write(days) => Effect::Write { ticket, days },
        });
    }
    if let Some((ticket, pause)) = state.turns.resting() {
        owed = owed.after(pause, Event::Rested(ticket));
    }
    if state.rests {
        owed = owed.after(REST, Event::WriteAgain(state.writes));
    }
    owed
}
