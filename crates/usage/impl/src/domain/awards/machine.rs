//! The machine of the awards: which ones were won, which ones the user was
//! told of, and when they are told of one.
//!
//! The rules it holds:
//!
//! - NOTHING IS EVER TAKEN FROM WHAT WAS WON, neither by a ledger that earns
//!   less nor by a file that was lost or damaged.
//! - EACH IS TOLD ONCE. It counts as told once the page says that it showed
//!   it, however late. What it did not show is asked for again when the page
//!   listens anew or another award is won, and what it gave no answer to, at
//!   the next measuring as well: never in a loop.
//! - WHAT ONLY A CHANGE OF OURS WINS COMES QUIETLY. The first measuring after
//!   an update, and after the file was lost, records what is new without a
//!   notice, and that is written before anything is told. The version then
//!   says that it was done. What only days of UTC earn is won all the same:
//!   it was, by the builds that counted so.
//! - A FILE THAT CANNOT BE READ IS NO MISSING ONE. Until it can be, nothing
//!   is told and nothing written.
//! - THE FILE HAS A COPY WITH THE SAME CONTENT, written just before it, and
//!   both are read at every start: what one lacks the other has. Each is
//!   written for itself, so one that cannot be holds up neither the other nor
//!   a notice.
//! - A FILE OF AN OLDER VERSION IS COPIED before it is first written over,
//!   and so is one that was not understood.
//! - A LEDGER WITH GAPS is measured like any other: it only earns less.

#[cfg(test)]
mod tests;

use std::collections::BTreeSet;
use std::time::Duration;

use keepdeck_fsm::{stay, to, Next, Owed};
use serde_json::{Map, Value};

use super::catalogue::{Ladder, LADDERS};
use super::filed::{Filed, LOCAL_DAYS, VERSION};
use super::measures::OF_A_DAY;
use crate::domain::files::{Read, Trouble, Turns};

/// How long the page may take to say what it showed.
const ANSWER: Duration = Duration::from_secs(10);

/// What the ledger earns, all of it from one state of the ledger.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Earning {
    pub earned: BTreeSet<String>,
    /// What the day ladders earn by days of UTC.
    pub by_utc: BTreeSet<String>,
    /// Some usage waits to be booked for longer than usual.
    pub delayed: bool,
}

/// The older copies beside the file.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Older {
    /// There is a copy of whatever kind, understood or not.
    pub any: bool,
    /// Those kept from before an update that are understood.
    pub understood: Vec<Filed>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Read { ticket: u64, file: Read<Filed>, copy: Read<Filed> },
    /// None when one of them could not be read.
    OlderRead { ticket: u64, older: Option<Older> },
    /// None when no copy could be made.
    DamagedKept { which: Which, ticket: u64, kept_as: Option<String> },
    WayBackKept { ticket: u64, kept: bool },
    Written { which: Which, ticket: u64, landed: bool },
    Rested { which: Which, ticket: u64 },
    Measured(Earning),
    /// The page can show notices now, or by other settings than before.
    PageListens,
    /// The page showed these.
    Answered { attempt: u64, shown: BTreeSet<String> },
    AnswerOverdue(u64),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    /// Read the file and its copy.
    Read { ticket: u64 },
    ReadOlder { ticket: u64 },
    /// Keep a copy of what is not understood, before it is written over.
    KeepDamaged { which: Which, ticket: u64 },
    /// Keep a copy of the file as this version left it.
    KeepWayBack { ticket: u64, version: u64 },
    Write { which: Which, ticket: u64, content: Filed },
    /// Tell the user that they won these.
    Ask { attempt: u64, ids: Vec<String> },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Which {
    File,
    /// What was written last, once more.
    Copy,
}

#[derive(Clone, Debug, PartialEq)]
enum Op {
    Read,
    ReadOlder,
    KeepDamaged,
    KeepWayBack(u64),
    Write(Filed),
}

/// How far the start has come.
#[derive(Clone, Debug, PartialEq)]
enum Stage {
    Unread,
    /// There is no file that is understood. Whether there never was one, and
    /// what was in it, the older copies say.
    Lost { copy: Option<Filed> },
    /// It is known what was won until now. What the first measuring shows is
    /// recorded by a rule of its own.
    Read(First),
    /// That was done, and neither the file nor its copy says so yet.
    Recorded,
    Settled,
}

/// What the first measuring means.
#[derive(Clone, Copy, Debug, PartialEq)]
enum First {
    /// The file is of an older version.
    Update { from: u64 },
    /// There never was a file.
    NewUser,
    /// The file was lost.
    Lost,
}

/// The file, or its copy: each is written for itself, and one that cannot be
/// does not hold up the other.
#[derive(Clone, Debug, PartialEq)]
struct Kept {
    lies: OnDisk,
    turns: Turns<Op>,
}

#[derive(Clone, Debug, PartialEq)]
enum OnDisk {
    Holds(Filed),
    /// Nothing, or nothing worth keeping.
    Nothing,
    /// What was not understood, and has no copy yet.
    Damaged,
}

impl OnDisk {
    fn is(&self, content: &Filed) -> bool {
        matches!(self, OnDisk::Holds(held) if held == content)
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Asked {
    attempt: u64,
    ids: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct State {
    stage: Stage,
    won: BTreeSet<String>,
    told: BTreeSet<String>,
    version: u64,
    beside: Map<String, Value>,
    /// The two are read by the turns of the file.
    file: Kept,
    copy: Kept,
    /// The file is of this version, and no copy of it from then is known.
    way_back: Option<u64>,
    /// Under this name lies what was not understood.
    damaged: Option<String>,
    /// There was none at the start, understood or not.
    without_file: bool,
    /// What was measured before it was known what was won until then, the
    /// first of it first.
    unrecorded: Vec<Earning>,
    /// Day awards are recorded without a notice, for a late row can still win
    /// one that only the reader's days earn.
    days_are_quiet: bool,
    listening: bool,
    asked: Option<Asked>,
    next_attempt: u64,
    /// Something happened since the last ask that is worth another one.
    worth_asking: bool,
    /// The last ask, if it had no answer.
    unanswered: Option<u64>,
}

impl State {
    /// At the start of the app: the files are to be read.
    pub fn started() -> State {
        let kept = || Kept { lies: OnDisk::Nothing, turns: Turns::default() };
        let mut state = State {
            stage: Stage::Unread,
            won: BTreeSet::new(),
            told: BTreeSet::new(),
            version: VERSION,
            beside: Map::new(),
            file: kept(),
            copy: kept(),
            way_back: None,
            damaged: None,
            without_file: false,
            unrecorded: Vec::new(),
            days_are_quiet: false,
            listening: false,
            asked: None,
            next_attempt: 0,
            worth_asking: false,
            unanswered: None,
        };
        state.go_on();
        state
    }

    /// The ids of what was won; none while the file is not read.
    pub fn won(&self) -> Option<&BTreeSet<String>> {
        match self.stage {
            Stage::Unread | Stage::Lost { .. } => None,
            Stage::Read(_) | Stage::Recorded | Stage::Settled => Some(&self.won),
        }
    }

    /// What the user should know of the files: whether what they won is being
    /// saved.
    pub fn trouble(&self) -> Option<Trouble> {
        match self.stage {
            Stage::Unread | Stage::Lost { .. } if self.file.turns.is_failing() => Some(Trouble::Unreadable),
            _ if self.file.turns.is_failing() => Some(Trouble::NotWritten),
            _ if self.copy.turns.is_failing() => Some(Trouble::NoCopy),
            _ => Some(Trouble::Damaged { kept_as: self.damaged.clone()? }),
        }
    }

    /// Won and not told, in the order of the ladders. An id of a newer build
    /// is none of them.
    fn owed(&self) -> Vec<String> {
        let ids = LADDERS.iter().flat_map(Ladder::tiers).map(|tier| tier.id());
        ids.filter(|id| self.won.contains(id) && !self.told.contains(id)).collect()
    }

    fn content(&self) -> Filed {
        Filed { version: self.version, notified: self.told.clone(), kept: self.won.clone(), beside: self.beside.clone() }
    }

    fn kept(&mut self, which: Which) -> &mut Kept {
        match which {
            Which::File => &mut self.file,
            Which::Copy => &mut self.copy,
        }
    }

    /// Two that are understood, or one: what either says was won was won, and
    /// what either says was told was told.
    fn take_over(&mut self, file: Option<Filed>, copy: Option<Filed>) {
        for of in [file, copy].into_iter().flatten() {
            if of.version > self.version || self.beside.is_empty() {
                self.beside.clone_from(&of.beside);
            }
            self.version = self.version.max(of.version);
            // Each by its own version: one may be older than the other.
            let of = of.carried();
            self.won.extend(of.won());
            self.told.extend(of.notified);
        }
    }

    fn read(&mut self, file: Read<Filed>, copy: Read<Filed>) {
        let lies = |read: &Read<Filed>| match read {
            Read::Held(filed) => OnDisk::Holds(filed.clone()),
            Read::NotUnderstood => OnDisk::Damaged,
            Read::Missing | Read::Refused => OnDisk::Nothing,
        };
        (self.file.lies, self.copy.lies) = (lies(&file), lies(&copy));
        self.without_file = file == Read::Missing;
        let copy = if let Read::Held(copy) = copy { Some(copy) } else { None };
        let Read::Held(file) = file else {
            self.stage = Stage::Lost { copy };
            return;
        };
        let version = file.version.max(copy.as_ref().map_or(0, |copy| copy.version));
        self.way_back = (file.version < VERSION).then_some(file.version);
        self.take_over(Some(file), copy);
        self.stage = if version < VERSION { Stage::Read(First::Update { from: version }) } else { Stage::Settled };
        self.worth_asking = true;
    }

    fn taken_from_copies(&mut self, copy: Option<Filed>, older: Older) {
        if self.without_file && self.copy.lies == OnDisk::Nothing && !older.any {
            self.stage = Stage::Read(First::NewUser);
            return;
        }
        let newest = copy.clone().map(|copy| copy.carried().won()).unwrap_or_default();
        self.take_over(None, copy);
        // Whether the user was told of these nobody knows any more.
        for id in older.understood.into_iter().flat_map(|older| older.carried().won()).filter(|id| !newest.contains(id)) {
            self.won.insert(id.clone());
            self.told.insert(id);
        }
        self.stage = Stage::Read(First::Lost);
    }

    fn first_measured(&mut self, first: First, Earning { earned, by_utc, delayed }: Earning) {
        match first {
            First::Update { from } => {
                if from < LOCAL_DAYS {
                    self.won.extend(by_utc);
                    self.days_are_quiet = delayed;
                }
                self.record_quietly(earned);
            }
            First::NewUser => {
                self.told.extend(earned.iter().filter(|id| is_of_a_day(id) && !by_utc.contains(*id)).cloned());
                self.won.extend(earned);
                self.record_quietly(by_utc);
                self.days_are_quiet = delayed;
            }
            First::Lost => {
                self.record_quietly(by_utc);
                self.record_quietly(earned);
            }
        }
        // One of the two may say all of it as it is.
        let content = self.content();
        let is_said = [&self.file, &self.copy].into_iter().any(|kept| kept.lies.is(&content));
        self.stage = if is_said { Stage::Settled } else { Stage::Recorded };
    }

    fn record_quietly(&mut self, earned: BTreeSet<String>) {
        for id in earned {
            if self.won.insert(id.clone()) {
                self.told.insert(id);
            }
        }
    }

    fn measured(&mut self, Earning { earned, delayed, .. }: Earning) {
        for id in earned {
            if !self.won.insert(id.clone()) {
                continue;
            }
            if self.days_are_quiet && is_of_a_day(&id) {
                self.told.insert(id);
            } else {
                self.worth_asking = true;
            }
        }
        // A batch is no longer delayed in the state that has its rows, so
        // this measuring was still a quiet one.
        self.days_are_quiet &= delayed;
        self.worth_asking |= self.unanswered.is_some();
    }

    fn hear(&mut self, event: Event) {
        match event {
            Event::Read { ticket, file, copy } => {
                let refused = file == Read::Refused || copy == Read::Refused;
                if self.file.turns.over(ticket, !refused).is_some() && !refused {
                    self.read(file, copy);
                }
            }
            Event::OlderRead { ticket, older } => {
                if self.file.turns.over(ticket, older.is_some()).is_none() {
                    return;
                }
                if let (Some(older), Stage::Lost { copy }) = (older, &self.stage) {
                    self.taken_from_copies(copy.clone(), older);
                }
            }
            Event::DamagedKept { which, ticket, kept_as } => {
                let kept = self.kept(which);
                if kept.turns.over(ticket, kept_as.is_some()).is_none() || kept_as.is_none() {
                    return;
                }
                kept.lies = OnDisk::Nothing;
                // A damaged copy beside a good file has cost nothing.
                if which == Which::File || self.without_file {
                    self.damaged = kept_as;
                }
            }
            Event::WayBackKept { ticket, kept } => {
                if self.file.turns.over(ticket, kept).is_some() && kept {
                    self.way_back = None;
                }
            }
            Event::Written { which, ticket, landed } => {
                let kept = self.kept(which);
                let (Some(Op::Write(content)), true) = (kept.turns.over(ticket, landed), landed) else { return };
                kept.lies = OnDisk::Holds(content);
                if self.stage == Stage::Recorded {
                    self.stage = Stage::Settled;
                    self.worth_asking = true;
                }
            }
            Event::Rested { which, ticket } => self.kept(which).turns.rested(ticket),
            Event::Measured(earning) => {
                if self.unrecorded.last() != Some(&earning) {
                    self.unrecorded.push(earning);
                }
            }
            Event::PageListens => {
                self.listening = true;
                self.worth_asking = true;
            }
            Event::Answered { attempt, shown } => {
                self.told.extend(shown.into_iter().filter(|id| self.won.contains(id)));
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
        if !matches!(self.stage, Stage::Unread | Stage::Lost { .. }) {
            for earning in std::mem::take(&mut self.unrecorded) {
                match self.stage {
                    Stage::Read(first) => self.first_measured(first, earning),
                    _ => self.measured(earning),
                }
            }
        }
        self.see_to_the_files();
        if self.stage == Stage::Settled && self.listening && self.worth_asking && self.asked.is_none() {
            let ids = self.owed();
            if !ids.is_empty() {
                self.asked = Some(Asked { attempt: self.next_attempt, ids });
                self.next_attempt += 1;
                self.worth_asking = false;
                self.unanswered = None;
            }
        }
    }

    /// One thing at a time, and the copy first: whatever ends the app in
    /// between, one of the two is whole and holds the newest.
    fn see_to_the_files(&mut self) {
        if self.file.turns.doing().is_some() || self.copy.turns.doing().is_some() {
            return;
        }
        let (which, op) = match self.stage {
            Stage::Unread => (Which::File, Op::Read),
            Stage::Lost { .. } => (Which::File, Op::ReadOlder),
            // What there is to write only the first measuring says.
            Stage::Read(_) => return,
            Stage::Recorded | Stage::Settled => {
                let content = self.content();
                let is_due = |kept: &Kept| kept.turns.is_free() && !kept.lies.is(&content);
                let damaged = |kept: &Kept| kept.lies == OnDisk::Damaged;
                match self.way_back {
                    _ if is_due(&self.copy) => (Which::Copy, if damaged(&self.copy) { Op::KeepDamaged } else { Op::Write(content) }),
                    _ if !is_due(&self.file) => return,
                    Some(version) => (Which::File, Op::KeepWayBack(version)),
                    None => (Which::File, if damaged(&self.file) { Op::KeepDamaged } else { Op::Write(content) }),
                }
            }
        };
        let turns = &mut self.kept(which).turns;
        if turns.is_free() {
            turns.start(op);
        }
    }
}

fn is_of_a_day(id: &str) -> bool {
    id.split_once('-').is_some_and(|(metric, _)| OF_A_DAY.iter().any(|of| of.name() == metric))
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
    for (which, kept) in [(Which::Copy, &state.copy), (Which::File, &state.file)] {
        if let Some((ticket, op)) = kept.turns.doing() {
            owed = owed.run(match op.clone() {
                Op::Read => Effect::Read { ticket },
                Op::ReadOlder => Effect::ReadOlder { ticket },
                Op::KeepDamaged => Effect::KeepDamaged { which, ticket },
                Op::KeepWayBack(version) => Effect::KeepWayBack { ticket, version },
                Op::Write(content) => Effect::Write { which, ticket, content },
            });
        }
        if let Some((ticket, pause)) = kept.turns.resting() {
            owed = owed.after(pause, Event::Rested { which, ticket });
        }
    }
    if let Some(Asked { attempt, ids }) = &state.asked {
        owed = owed.run(Effect::Ask { attempt: *attempt, ids: ids.clone() }).after(ANSWER, Event::AnswerOverdue(*attempt));
    }
    owed
}
