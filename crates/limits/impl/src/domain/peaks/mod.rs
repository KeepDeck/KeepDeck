//! The peaks' machine: the one owner of every limit window's highest reading
//! of every day. The readings themselves are kept for about one and a half
//! of a window's lengths, so a week-old five-hour window has none left; its
//! peak stays.
//!
//! The rules it holds:
//!
//! - A READING RAISES A DAY'S HIGHEST OR CHANGES NOTHING. So the same
//!   readings may be handed in any number of times.
//! - A WINDOW IS COVERED FROM ITS EARLIEST READING when it was first seen,
//!   in the file or in the first hand-in of a start, which is all readings
//!   kept: the earlier of the two, whichever came first. What came before is
//!   not known, and a week that began before says so.
//! - A LIMIT THAT MOVED TO ANOTHER METER IS TOLD OF AS ONE, by the name it
//!   moved from. Every move is kept. Of several between two meters the latest
//!   counts, whichever way it went, and only while no peak of the meter it
//!   left was read after it: then they are two. Peaks stay filed as they were
//!   reported, so a move that was none spoils nothing.
//! - THE FILE IS WRITTEN ANEW ONLY ONCE IT WAS READ. Every raise adds a
//!   line, so at each start the file is brought back to one line per window
//!   and day — from what it held and what the readings add. One that is
//!   there and cannot be read is only added to, and read again later:
//!   written anew, it would lose every peak whose readings are gone.
//! - WHAT DID NOT LAND STAYS OWED, and is tried again. Whoever holds the
//!   readings must not drop any while [`State::owes`] says so.
//! - ONE WRITE AT A TIME, and no read beside it: a read would find the line
//!   being written half there.

#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet};

use keepdeck_fsm::{stay, to, Next, Owed};

use super::pause::pause;
use super::port::{Contents, Line};
use super::reading::{Day, LimitWindow, Peak, Reading};
use super::slots::Move;

/// How far ahead of the clock a reading may be stamped and still be
/// believed: beyond it, the stamp is wrong and so is the day.
const AHEAD_MS: i64 = 60_000;

/// A caller waiting for its readings to be taken in, by a number of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Ask(pub u64);

/// What is known of one window.
#[derive(Clone, Debug, PartialEq)]
struct Known {
    since: i64,
    days: BTreeMap<Day, Peak>,
}

/// The file, as far as it was read.
#[derive(Clone, Debug, PartialEq)]
enum File {
    Reading { attempt: u64, tries: u32 },
    /// It is there and could not be read; it is tried again.
    Unread { attempt: u64, tries: u32 },
    /// To be read again as soon as no write is under way.
    Due { tries: u32 },
    /// Read, and still to be written anew once the readings are in.
    Read,
    /// One line per window and day was written since it was read.
    Tidy,
}

/// What the file lacks.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Lacks {
    Since(LimitWindow),
    Highest(LimitWindow, Day),
    Moved(Move),
}

#[derive(Clone, Debug, PartialEq)]
enum Write {
    Idle,
    /// Under way, the `tries` before it in a row having failed.
    Flight { attempt: u64, tries: u32, write: Save, covers: BTreeSet<Lacks> },
    /// The last one failed; the next waits.
    Failed { attempt: u64, tries: u32 },
}

/// One write of the file.
#[derive(Clone, Debug, PartialEq)]
pub enum Save {
    Append(Vec<Line>),
    Rewrite(Contents),
}

#[derive(Clone, Debug, PartialEq)]
pub struct State {
    known: BTreeMap<LimitWindow, Known>,
    moves: BTreeSet<Move>,
    /// The file's lines this build cannot read.
    foreign: Vec<String>,
    file: File,
    /// The readings kept were handed in since the start.
    seeded: bool,
    lacks: BTreeSet<Lacks>,
    write: Write,
    waiting: Vec<Ask>,
    /// The last portion of readings that was handed in, and the last by
    /// which nothing was owed.
    heard: u64,
    settled: u64,
    /// The next attempt; never used twice.
    next: u64,
}

impl Default for State {
    fn default() -> State {
        State {
            known: BTreeMap::new(),
            moves: BTreeSet::new(),
            foreign: Vec::new(),
            file: File::Reading { attempt: 0, tries: 0 },
            seeded: false,
            lacks: BTreeSet::new(),
            write: Write::Idle,
            waiting: Vec::new(),
            heard: 0,
            settled: 0,
            next: 1,
        }
    }
}

/// A limit's highest reading over some days.
#[derive(Clone, Debug, PartialEq)]
pub struct WindowPeak {
    /// The first window it was filed under, as far as its moves are followed.
    pub window: LimitWindow,
    pub peak: Peak,
    /// Since when the window's readings are known: days before it may have
    /// seen a higher one.
    pub since: i64,
}

/// A limit nothing was known of yet in the days asked for.
#[derive(Clone, Debug, PartialEq)]
pub struct LaterKnown {
    /// As of a [`WindowPeak`].
    pub window: LimitWindow,
    pub since: i64,
}

/// What is known of a limit under every name it had.
#[derive(Default)]
struct Limit<'a> {
    since: Option<i64>,
    days: Vec<&'a BTreeMap<Day, Peak>>,
}

impl State {
    /// Some peak is not in the file yet, or may not be: the readings kept
    /// were not handed in since the start, so what they hold is not known.
    /// Dropped from where its reading is kept, it would be in neither place.
    pub fn owes(&self) -> bool {
        !self.seeded || !self.lacks.is_empty() || matches!(self.write, Write::Flight { .. })
    }

    /// The last portion of readings of which the file has all there was to
    /// take: it and every one before it may be dropped where they are kept.
    /// It never falls, though a later portion is owed.
    pub fn settled(&self) -> u64 {
        self.settled
    }

    /// Every limit read from `from` to `to`, both days included, with its
    /// highest reading of them.
    pub fn between(&self, from: Day, to: Day) -> Vec<WindowPeak> {
        if from > to {
            return Vec::new();
        }
        let higher = |top: Peak, peak: Peak| if peak.used_pct > top.used_pct { peak } else { top };
        self.limits()
            .into_iter()
            .filter_map(|(window, Limit { since, days })| {
                let peak = days.iter().flat_map(|days| days.range(from..=to)).map(|(_, peak)| *peak).reduce(higher)?;
                Some(WindowPeak { window: window.clone(), peak, since: since? })
            })
            .collect()
    }

    /// Every limit first read on a day after `to`: that it is missing among
    /// the peaks up to `to` does not say that it had no reading. None until
    /// the file was read and the readings kept were handed in: either may
    /// hold an earlier one.
    pub fn later_known(&self, to: Day) -> Option<Vec<LaterKnown>> {
        let read = matches!(self.file, File::Read | File::Tidy);
        (read && self.seeded).then(|| {
            self.limits()
                .into_iter()
                .filter_map(|(window, Limit { since, days })| {
                    let first = days.iter().filter_map(|days| days.keys().next()).min()?;
                    (*first > to).then_some(LaterKnown { window: window.clone(), since: since? })
                })
                .collect()
        })
    }

    /// Every limit by its first name.
    fn limits(&self) -> BTreeMap<&LimitWindow, Limit<'_>> {
        let mut limits: BTreeMap<&LimitWindow, Limit> = BTreeMap::new();
        for (window, known) in &self.known {
            let limit = limits.entry(self.first_name(window)).or_default();
            limit.since = limit.since.into_iter().chain([known.since]).min();
            limit.days.push(&known.days);
        }
        limits
    }

    /// Since when any window's readings are known. Days after it without a
    /// peak had no reading; of days before it nothing is known.
    pub fn known_since(&self) -> Option<i64> {
        self.known.values().map(|known| known.since).min()
    }

    /// The window `window`'s limit was filed under first. Where two moves
    /// lead to one window or from one, neither is followed; and where they
    /// lead back to `window`, none came first and each keeps its own name.
    fn first_name<'a>(&'a self, window: &'a LimitWindow) -> &'a LimitWindow {
        let mut name = window;
        loop {
            let mut into = self.held_moves().filter(|(_, to)| *to == name);
            let (Some((from, _)), None) = (into.next(), into.next()) else { break };
            if self.held_moves().filter(|(of, _)| *of == from).count() > 1 {
                break;
            }
            // With one way into a window and one out of it, a ring always
            // comes back to where it was entered.
            if from == window {
                return window;
            }
            name = from;
        }
        name
    }

    /// The moves that count: the latest between two windows, if no peak of
    /// the one it left was read after it.
    fn held_moves(&self) -> impl Iterator<Item = (&LimitWindow, &LimitWindow)> {
        let overtaken = |held: &Move| {
            self.moves.iter().any(|other| {
                let again = other.from == held.from && other.to == held.to;
                let back = other.from == held.to && other.to == held.from;
                (again || back) && other.at > held.at
            })
        };
        let left = |held: &Move| {
            self.known.get(&held.from).is_some_and(|old| old.days.values().all(|peak| peak.at <= held.at))
        };
        self.moves.iter().filter(move |held| !overtaken(held) && left(held)).map(|held| (&held.from, &held.to))
    }

    fn note_move(&mut self, moved: Move) {
        if self.moves.insert(moved.clone()) {
            self.lacks.insert(Lacks::Moved(moved));
        }
    }

    fn attempt(&mut self) -> u64 {
        let attempt = self.next;
        self.next += 1;
        attempt
    }

    /// The window is known since this instant, or since an earlier one.
    fn cover(&mut self, window: LimitWindow, since: i64) {
        match self.known.get_mut(&window) {
            Some(known) if known.since <= since => return,
            Some(known) => known.since = since,
            None => {
                self.known.insert(window.clone(), Known { since, days: BTreeMap::new() });
            }
        }
        self.lacks.insert(Lacks::Since(window));
    }

    /// Take in what was handed in at `now`: at a start's first time, all
    /// that is kept.
    fn hand_in(&mut self, readings: Vec<Reading>, now: i64) {
        let whole = !self.seeded;
        self.take(readings.into_iter().filter(|reading| reading.peak.at <= now + AHEAD_MS).collect(), whole);
        self.seeded = true;
    }

    /// Take the readings in, and note what the file lacks for it. `whole`
    /// says that they are all that is kept.
    fn take(&mut self, readings: Vec<Reading>, whole: bool) {
        let mut earliest: BTreeMap<LimitWindow, i64> = BTreeMap::new();
        for Reading { window, peak, .. } in &readings {
            let first = earliest.entry(window.clone()).or_insert(peak.at);
            *first = peak.at.min(*first);
        }
        for (window, since) in earliest {
            // One older reading alone does not cover the time after it.
            if whole || !self.known.contains_key(&window) {
                self.cover(window, since);
            }
        }
        for Reading { window, day, peak } in readings {
            let Some(known) = self.known.get_mut(&window) else { continue };
            if known.days.get(&day).is_some_and(|held| held.used_pct >= peak.used_pct) {
                continue;
            }
            known.days.insert(day, peak);
            self.lacks.insert(Lacks::Highest(window, day));
        }
    }

    /// The file was read: what it holds comes first, and what was taken in
    /// meanwhile is taken in again on top, so the file lacks just that.
    fn read(&mut self, contents: Contents) {
        self.foreign = contents.foreign;
        self.lacks.clear();
        let meanwhile = std::mem::take(&mut self.known);
        let moved_meanwhile = std::mem::take(&mut self.moves);
        let mut since: BTreeMap<LimitWindow, i64> = BTreeMap::new();
        let mut held = Vec::new();
        for line in contents.lines {
            match line {
                Line::Covered { window, since: at } => {
                    let first = since.entry(window).or_insert(at);
                    *first = at.min(*first);
                }
                Line::Highest { window, day, peak } => held.push(Reading { window, day, peak }),
                Line::Moved(moved) => self.note_move(moved),
            }
        }
        for (window, since) in since {
            self.known.insert(window, Known { since, days: BTreeMap::new() });
        }
        self.take(held, false);
        // All of it came from the file, but for the start of a window whose
        // line of it was lost.
        self.lacks.retain(|lacks| matches!(lacks, Lacks::Since(_)));
        moved_meanwhile.into_iter().for_each(|moved| self.note_move(moved));
        for (window, Known { since, days }) in meanwhile {
            self.cover(window.clone(), since);
            self.take(days.into_iter().map(|(day, peak)| Reading { window: window.clone(), day, peak }).collect(), false);
        }
    }

    fn line(&self, lacks: &Lacks) -> Option<Line> {
        match lacks {
            Lacks::Since(window) => {
                let since = self.known.get(window)?.since;
                Some(Line::Covered { window: window.clone(), since })
            }
            Lacks::Highest(window, day) => {
                let peak = *self.known.get(window)?.days.get(day)?;
                Some(Line::Highest { window: window.clone(), day: *day, peak })
            }
            Lacks::Moved(moved) => Some(Line::Moved(moved.clone())),
        }
    }

    /// One line per window for its start, one for each of its days, and one
    /// for each move.
    fn all(&self) -> Vec<Line> {
        self.known
            .iter()
            .flat_map(|(window, known)| {
                let days = known.days.keys().map(|day| Lacks::Highest(window.clone(), *day));
                std::iter::once(Lacks::Since(window.clone())).chain(days)
            })
            .chain(self.moves.iter().cloned().map(Lacks::Moved))
            .filter_map(|line| self.line(&line))
            .collect()
    }

    /// The write that is due now, if one is.
    fn due(&self) -> Option<Save> {
        let append = || Save::Append(self.lacks.iter().filter_map(|lacks| self.line(lacks)).collect());
        match self.file {
            File::Reading { .. } => None,
            File::Read if self.seeded => {
                let contents = Contents { lines: self.all(), foreign: self.foreign.clone() };
                (contents != Contents::default()).then_some(Save::Rewrite(contents))
            }
            File::Unread { .. } | File::Due { .. } | File::Read | File::Tidy => (!self.lacks.is_empty()).then(append),
        }
    }

    /// Start the write that is due, unless one is under way or waits, the
    /// `tries` before it having failed; and answer whoever waited, once
    /// their readings are in the file or it is plain they are not yet.
    fn go_on(mut self, tries: u32) -> Next<State, Effect> {
        if let (File::Due { tries }, false) = (&self.file, matches!(self.write, Write::Flight { .. })) {
            self.file = File::Reading { tries: *tries, attempt: self.attempt() };
        }
        if self.write == Write::Idle {
            if let Some(write) = self.due() {
                let covers = std::mem::take(&mut self.lacks);
                self.write = Write::Flight { attempt: self.attempt(), tries, write, covers };
            }
        }
        if !self.owes() {
            self.settled = self.heard;
        }
        let first_read = matches!(self.file, File::Reading { tries: 0, .. });
        let waits = first_read || matches!(self.write, Write::Flight { .. });
        let answered = if waits { Vec::new() } else { std::mem::take(&mut self.waiting) };
        answered.into_iter().fold(to(self), |next, ask| next.run(Effect::Taken(ask)))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// The file's read of the attempt named: what it holds, or that it is
    /// there and could not be read.
    Loaded { attempt: u64, contents: Option<Contents> },
    /// The time to read again, of the attempt named.
    ReadDue(u64),
    /// Every reading still kept, at `now` by the clock.
    Kept { ask: Ask, readings: Vec<Reading>, now: i64 },
    /// The readings of the portion named, at `now` by the clock, and what
    /// they show to have moved. The first of a start holds every reading
    /// still kept, each next one what is new.
    Handed { portion: u64, readings: Vec<Reading>, moves: Vec<Move>, now: i64 },
    /// The write of the attempt named landed, or did not.
    Written { attempt: u64, landed: bool },
    /// The time to write again, of the attempt named.
    WriteDue(u64),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    Load { attempt: u64 },
    Write { attempt: u64, write: Save },
    /// The readings of the ask are in the file, or stay owed.
    Taken(Ask),
}

pub fn update(state: &State, event: Event) -> Next<State, Effect> {
    let mut next = state.clone();
    match event {
        Event::Loaded { attempt, contents } => {
            let File::Reading { attempt: awaited, tries } = state.file else {
                return stay();
            };
            if awaited != attempt {
                return stay();
            }
            match contents {
                Some(contents) => {
                    next.read(contents);
                    next.file = File::Read;
                }
                None => next.file = File::Unread { attempt: next.attempt(), tries: tries + 1 },
            }
            next.go_on(0)
        }
        Event::ReadDue(attempt) => match state.file {
            File::Unread { attempt: awaited, tries } if awaited == attempt => {
                next.file = File::Due { tries };
                next.go_on(0)
            }
            _ => stay(),
        },
        Event::Kept { ask, readings, now } => {
            next.hand_in(readings, now);
            next.waiting.push(ask);
            next.go_on(0)
        }
        Event::Handed { portion, readings, moves, now } => {
            next.hand_in(readings, now);
            moves.into_iter().for_each(|moved| next.note_move(moved));
            next.heard = portion.max(next.heard);
            next.go_on(0)
        }
        Event::Written { attempt, landed } => {
            let Write::Flight { attempt: awaited, tries, write, covers } = &state.write else {
                return stay();
            };
            if *awaited != attempt {
                return stay();
            }
            if landed {
                if matches!(write, Save::Rewrite(_)) {
                    next.file = File::Tidy;
                }
                next.write = Write::Idle;
            } else {
                next.lacks.extend(covers.iter().cloned());
                next.write = Write::Failed { attempt: next.attempt(), tries: tries + 1 };
            }
            next.go_on(0)
        }
        Event::WriteDue(attempt) => match state.write {
            Write::Failed { attempt: awaited, tries } if awaited == attempt => {
                next.write = Write::Idle;
                next.go_on(tries)
            }
            _ => stay(),
        },
    }
}

pub fn work(state: &State) -> Owed<Effect, Event> {
    let owed = match state.file {
        File::Reading { attempt, .. } => Owed::nothing().run(Effect::Load { attempt }),
        File::Unread { attempt, tries } => Owed::nothing().after(pause(tries), Event::ReadDue(attempt)),
        File::Due { .. } | File::Read | File::Tidy => Owed::nothing(),
    };
    match &state.write {
        Write::Idle => owed,
        Write::Flight { attempt, write, .. } => owed.run(Effect::Write { attempt: *attempt, write: write.clone() }),
        Write::Failed { attempt, tries } => owed.after(pause(*tries), Event::WriteDue(*attempt)),
    }
}
