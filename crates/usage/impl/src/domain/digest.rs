//! The machine of the weekly digest: once a week the user is told how the
//! last week went.
//!
//! The rules it holds:
//!
//! - ONE DIGEST A WEEK, for the week before this one. Those missed while the
//!   app was off are not made up, and a clock set back tells nothing twice.
//! - IT WAITS WHILE USAGE IS LATE, but at most until a day after Monday
//!   began, and at least an hour from when this run found it due. Then it is
//!   told with the figures there are, and says that some are missing. The
//!   day is counted from Monday: whoever quits every evening would else never
//!   hear of the week while something is stuck.
//! - ENTRIES SET ASIDE do not hold it up; it says that they are missing.
//! - THE FIGURES ARE THOSE OF THE WEEKLY TAB, by the same questions, and are
//!   made anew for each ask.
//! - A WEEK WITHOUT USAGE is passed over, and counts as told. While usage is
//!   late nobody knows that it had none: it stays due, and is looked at again
//!   with the clock, and once nothing is late any more.
//! - IT COUNTS AS TOLD once the page says that it showed it, however late.
//!   What it did not show is made and asked again when the page listens anew,
//!   and what it gave no answer to, at the next look at the clock as well.
//! - Its file is never written over without a copy where it is not
//!   understood, or where a build from before this one wrote it. One that
//!   cannot be read is waited for.

#[cfg(test)]
mod tests;

use std::time::Duration;

use keepdeck_calendar::{Day, Zone};
use keepdeck_fsm::{stay, to, Next, Owed};
use serde_json::{Map, Value};

use super::figures::ask::{Answer, By, List, Question, Reply};
use super::figures::spans::{Date, Period};
use super::figures::sums::Measure;
use super::files::{Read, Trouble, Turns};

const HOUR_MS: i64 = 60 * 60 * 1_000;
const DAY_MS: i64 = 24 * HOUR_MS;

/// The clock is looked at this often: a computer that slept, or was moved to
/// another zone, tells nobody.
const LOOK: i64 = HOUR_MS;

/// How long the page may take to say whether it showed it.
const ANSWER: Duration = Duration::from_secs(10);

/// What the file says.
#[derive(Clone, Debug, PartialEq)]
pub struct Filed {
    /// The Monday of the week told last.
    pub week: Day,
    /// What a newer build wrote beside it.
    pub beside: Map<String, Value>,
}

/// The clock, on the reader's calendar.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Moment {
    /// Unix ms, as all of these.
    pub now: i64,
    /// Of this week.
    pub monday: Day,
    pub monday_began: i64,
    pub next_monday: i64,
}

/// None past the years the calendar covers.
pub fn moment(now: i64, zone: &Zone) -> Option<Moment> {
    let monday = Day::of(now, zone)?.monday()?;
    Some(Moment { now, monday, monday_began: monday.begins(zone)?, next_monday: monday.plus(7)?.begins(zone)? })
}

impl Moment {
    /// When it is worth another look.
    fn again(&self) -> Duration {
        let until = [LOOK, self.next_monday - self.now, self.monday_began + DAY_MS - self.now];
        Duration::from_millis(until.into_iter().filter(|ms| *ms > 0).min().unwrap_or(LOOK).unsigned_abs())
    }
}

/// How a week went. Which of it is said is the page's to choose.
#[derive(Clone, Debug, PartialEq)]
pub struct Digest {
    pub week: Day,
    /// What it cost, against the week before.
    pub totals: Answer,
    /// The model that cost the most, first and alone.
    pub models: Answer,
    /// Some usage could not be counted yet.
    pub incomplete: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Made {
    NoUsage,
    Digest(Box<Digest>),
}

/// What the ledger is asked for the digest of the week of `monday`.
pub fn questions(monday: Day) -> [Question; 2] {
    let (span, measure) = (Period::Week { of: Some(Date(monday)) }, Measure::Spend);
    [
        Question::Totals { span, scope: None, measure, compare: true },
        Question::Groups { by: By::Model, within: None, span, scope: None, measure, list: List::Top { n: 1 }, compare: false },
    ]
}

/// The digest of it, by what the ledger answered to [`questions`].
pub fn made(monday: Day, reply: Reply) -> Option<Made> {
    let [totals, models] = <[Answer; 2]>::try_from(reply.answers).ok()?;
    if !totals.used {
        return Some(Made::NoUsage);
    }
    Some(Made::Digest(Box::new(Digest { week: monday, totals, models, incomplete: reply.held_back > 0 })))
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Read { ticket: u64, file: Read<Filed> },
    /// None when no copy could be made.
    DamagedKept { ticket: u64, kept_as: Option<String> },
    WayBackKept { ticket: u64, kept: bool },
    Written { ticket: u64, landed: bool },
    /// The next try with the file.
    Rested(u64),
    /// None past the years the calendar covers.
    Clock { look: u64, at: Option<Moment> },
    LookAgain(u64),
    /// The ledger is loaded, and whether some usage waits to be booked for
    /// longer than usual.
    Ledger { delayed: bool },
    /// None when there are no figures at the moment.
    Made { ticket: u64, made: Option<Made> },
    /// The next try to make it.
    MakeAgain(u64),
    /// The page can show notices now, or by other settings than before.
    PageListens,
    Answered { attempt: u64, shown: bool },
    AnswerOverdue(u64),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    Read { ticket: u64 },
    /// Keep a copy of what is not understood, before it is written over.
    KeepDamaged { ticket: u64 },
    /// Keep a copy of the file as the build before this one left it.
    KeepWayBack { ticket: u64 },
    Write { ticket: u64, content: Filed },
    ReadClock { look: u64 },
    Make { ticket: u64, week: Day },
    /// Tell the user.
    Ask { attempt: u64, digest: Box<Digest> },
}

#[derive(Clone, Debug, PartialEq)]
enum Op {
    Read,
    KeepDamaged,
    KeepWayBack,
    Write(Filed),
}

#[derive(Clone, Debug, PartialEq)]
enum OnDisk {
    Unread,
    /// Nothing, or nothing worth keeping.
    Nothing,
    /// What was not understood, and has no copy yet.
    Damaged,
    Holds(Filed),
}

#[derive(Clone, Debug, PartialEq)]
struct Clock {
    look: u64,
    /// The hands are being read, for the first time or again.
    is_read: bool,
    /// As it was read last.
    at: Option<Moment>,
}

/// A week the user was not told of yet.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Due {
    week: Day,
    /// When this run found it, unix ms.
    since: i64,
    /// An answer to this attempt, or a later one, is about this week.
    from_attempt: u64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Making {
    week: Day,
    /// Some usage was late when it was begun.
    delayed: bool,
}

#[derive(Clone, Debug, PartialEq)]
struct Asked {
    attempt: u64,
    digest: Box<Digest>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct State {
    lies: OnDisk,
    file: Turns<Op>,
    /// The file is from before this run, and no copy of it is known.
    way_back: bool,
    /// Under this name lies what was not understood.
    damaged: Option<String>,
    /// The Monday of the week told last.
    told: Option<Day>,
    beside: Map<String, Value>,
    clock: Clock,
    /// Whether usage is late; none before the ledger is loaded.
    delayed: Option<bool>,
    due: Option<Due>,
    making: Turns<Making>,
    listening: bool,
    asked: Option<Asked>,
    next_attempt: u64,
    /// Something happened since the last ask that is worth another one.
    worth_asking: bool,
    /// The last ask, if it had no answer.
    unanswered: Option<u64>,
    /// No usage was found in the week that is due, and some was late.
    found_none: bool,
}

impl State {
    /// At the start of the app.
    pub fn started() -> State {
        let mut state = State {
            lies: OnDisk::Unread,
            file: Turns::default(),
            way_back: false,
            damaged: None,
            told: None,
            beside: Map::new(),
            clock: Clock { look: 0, is_read: false, at: None },
            delayed: None,
            due: None,
            making: Turns::default(),
            listening: false,
            asked: None,
            next_attempt: 0,
            worth_asking: false,
            unanswered: None,
            found_none: false,
        };
        state.go_on();
        state
    }

    /// What the user should know of the file.
    pub fn trouble(&self) -> Option<Trouble> {
        match self.lies {
            OnDisk::Unread if self.file.is_failing() => Some(Trouble::Unreadable),
            _ if self.file.is_failing() => Some(Trouble::NotWritten),
            _ => Some(Trouble::Damaged { kept_as: self.damaged.clone()? }),
        }
    }

    fn hear(&mut self, event: Event) {
        match event {
            Event::Read { ticket, file } => {
                if self.file.over(ticket, file != Read::Refused).is_none() {
                    return;
                }
                self.lies = match file {
                    Read::Refused => return,
                    Read::Missing => OnDisk::Nothing,
                    Read::NotUnderstood => OnDisk::Damaged,
                    Read::Held(filed) => {
                        self.told = Some(filed.week);
                        self.beside.clone_from(&filed.beside);
                        self.way_back = true;
                        OnDisk::Holds(filed)
                    }
                };
            }
            Event::DamagedKept { ticket, kept_as } => {
                if self.file.over(ticket, kept_as.is_some()).is_some() && kept_as.is_some() {
                    self.lies = OnDisk::Nothing;
                    self.damaged = kept_as;
                }
            }
            Event::WayBackKept { ticket, kept } => {
                if self.file.over(ticket, kept).is_some() && kept {
                    self.way_back = false;
                }
            }
            Event::Written { ticket, landed } => {
                if let (Some(Op::Write(content)), true) = (self.file.over(ticket, landed), landed) {
                    self.lies = OnDisk::Holds(content);
                }
            }
            Event::Rested(ticket) => self.file.rested(ticket),
            Event::Clock { look, at } => {
                if look == self.clock.look && !self.clock.is_read {
                    self.clock = Clock { look, is_read: true, at };
                    self.worth_asking |= self.unanswered.is_some() || self.found_none;
                }
            }
            Event::LookAgain(look) => {
                if look == self.clock.look && self.clock.is_read {
                    self.clock = Clock { look: look + 1, is_read: false, at: self.clock.at };
                }
            }
            Event::Ledger { delayed } => {
                self.delayed = Some(delayed);
                self.worth_asking |= self.found_none && !delayed;
            }
            Event::Made { ticket, made } => {
                let Some(Making { week, delayed }) = self.making.over(ticket, made.is_some()) else { return };
                // A new week may have begun while it was made.
                if self.due.is_none_or(|due| due.week != week) {
                    return;
                }
                let is_late = self.delayed == Some(true);
                match made {
                    None => {}
                    Some(Made::NoUsage) if is_late => {
                        self.found_none = true;
                        self.worth_asking = false;
                    }
                    // What was late is booked by now: it is made once more.
                    Some(Made::NoUsage) if delayed => {}
                    Some(Made::NoUsage) => self.told = Some(week),
                    Some(Made::Digest(mut digest)) => {
                        digest.incomplete |= delayed || is_late;
                        self.asked = Some(Asked { attempt: self.next_attempt, digest });
                        self.next_attempt += 1;
                        self.worth_asking = false;
                        self.unanswered = None;
                    }
                }
            }
            Event::MakeAgain(ticket) => self.making.rested(ticket),
            Event::PageListens => {
                self.listening = true;
                self.worth_asking = true;
            }
            Event::Answered { attempt, shown } => {
                if let Some(due) = self.due.filter(|due| shown && (due.from_attempt..self.next_attempt).contains(&attempt)) {
                    self.told = Some(due.week);
                }
                self.asked.take_if(|asked| asked.attempt == attempt);
                self.unanswered.take_if(|unanswered| *unanswered == attempt);
            }
            Event::AnswerOverdue(attempt) => {
                if self.asked.take_if(|asked| asked.attempt == attempt).is_some() {
                    self.unanswered = Some(attempt);
                }
            }
        }
    }

    /// Whatever is due now.
    fn go_on(&mut self) {
        self.see_what_is_due();
        self.see_to_the_file();
        if self.asked.is_some() || !self.listening || !self.worth_asking || !self.making.is_free() {
            return;
        }
        let (Some(due), Some(delayed), Some(at)) = (self.due, self.delayed, self.clock.at) else { return };
        let waits_until = (at.monday_began + DAY_MS).max(due.since + HOUR_MS);
        if !delayed || at.now >= waits_until {
            self.found_none = false;
            self.making.start(Making { week: due.week, delayed });
        }
    }

    fn see_what_is_due(&mut self) {
        let Some(at) = self.clock.at.filter(|_| self.lies != OnDisk::Unread) else { return };
        let last = at.monday.plus(-7).filter(|last| self.told.is_none_or(|told| told < *last));
        if self.due.map(|due| due.week) == last {
            return;
        }
        self.due = last.map(|week| Due { week, since: at.now, from_attempt: self.next_attempt });
        self.worth_asking = self.due.is_some();
        self.found_none = false;
    }

    fn see_to_the_file(&mut self) {
        if !self.file.is_free() {
            return;
        }
        let content = self.told.map(|week| Filed { week, beside: self.beside.clone() });
        let op = match (&self.lies, content) {
            (OnDisk::Unread, _) => Op::Read,
            (OnDisk::Damaged, _) => Op::KeepDamaged,
            (_, None) => return,
            (OnDisk::Holds(held), Some(content)) if *held == content => return,
            (_, Some(_)) if self.way_back => Op::KeepWayBack,
            (_, Some(content)) => Op::Write(content),
        };
        self.file.start(op);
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
    if let Some((ticket, op)) = state.file.doing() {
        owed = owed.run(match op.clone() {
            Op::Read => Effect::Read { ticket },
            Op::KeepDamaged => Effect::KeepDamaged { ticket },
            Op::KeepWayBack => Effect::KeepWayBack { ticket },
            Op::Write(content) => Effect::Write { ticket, content },
        });
    }
    if let Some((ticket, pause)) = state.file.resting() {
        owed = owed.after(pause, Event::Rested(ticket));
    }
    let Clock { look, is_read, at } = &state.clock;
    owed = match is_read {
        false => owed.run(Effect::ReadClock { look: *look }),
        true => owed.after(at.map_or(Duration::from_millis(LOOK.unsigned_abs()), |at| at.again()), Event::LookAgain(*look)),
    };
    if let Some((ticket, making)) = state.making.doing() {
        owed = owed.run(Effect::Make { ticket, week: making.week });
    }
    if let Some((ticket, pause)) = state.making.resting() {
        owed = owed.after(pause, Event::MakeAgain(ticket));
    }
    if let Some(Asked { attempt, digest }) = &state.asked {
        owed = owed.run(Effect::Ask { attempt: *attempt, digest: digest.clone() }).after(ANSWER, Event::AnswerOverdue(*attempt));
    }
    owed
}
