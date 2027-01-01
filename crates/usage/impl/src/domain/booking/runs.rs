//! The processes of a count, as its totals tell of them: which calls no
//! total will ever hold.
//!
//! A process that is killed writes no total, and the next one goes on from
//! the last total written. The calls of the killed one are LOST FOR THE
//! COUNT: they are booked as any call, and no total has them.
//!
//! A total says how long the processes of its count ran so far, so how long
//! its own one ran, and with it when that began. What is dated after the end
//! of the process before and no later than that was made by one that left no
//! total. Two that were killed in a row leave one such stretch.
//!
//! The log is kept: a call can be read long after both totals around it.

mod ends;
#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::ops::Bound::{Excluded, Unbounded};

use rpds::RedBlackTreeMapSync;

use self::ends::{End, Ends};
use super::index::Time;
use crate::domain::model::Tally;

/// How much earlier than its total says a process may have started.
const EARLY_MS: f64 = 1_000.0;

/// How long after a process began the row of its start is dated at the most.
/// A start found later than that belongs to a process whose total before it is
/// missing in the log.
const LATE_MS: f64 = 15_000.0;

/// A process, known by the total it wrote.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Process {
    /// When its count began, unix ms.
    pub count: f64,
    /// How long the processes of the count ran by its total, in ms: it names
    /// the total within the count.
    pub running: f64,
    /// The total's own date, or that of the last doubtful call it holds.
    pub ended: f64,
    /// Up to when a call dated after the total may be in it.
    pub until: Option<f64>,
    /// When it began. None where a total before it is missing in the log:
    /// then nothing is taken for lost.
    pub begun: Option<f64>,
}

/// After the one, and no later than the other.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stretch {
    pub after: f64,
    pub up_to: f64,
}

impl Stretch {
    pub fn has(&self, at: f64) -> bool {
        at > self.after && at <= self.up_to
    }
}

/// The processes of every count of a session.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Runs {
    counts: RedBlackTreeMapSync<Time, Log>,
}

/// One count, ordered by running time for entering totals and by end date
/// for looking up calls.
#[derive(Clone, Debug, Default, PartialEq)]
struct Log {
    processes: RedBlackTreeMapSync<Time, Process>,
    ends: Ends,
}

/// Only a batch needs a record of what changed. Keep the original value on
/// the first touch, even when a later call holds the same process again.
pub(super) struct Edit {
    current: Runs,
    original: BTreeMap<(Time, Time), Option<Process>>,
}

/// A process as the batch leaves it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RunChange {
    pub process: Process,
    /// Its total was not in the log.
    pub new: bool,
}

impl Log {
    fn before(&self, running: Time) -> Option<Process> {
        self.processes.range(..running).next_back().map(|(_, process)| *process)
    }

    fn keep(&mut self, process: Process) {
        let end = End::of(&process);
        let old = self.processes.get(&end.running);
        if old == Some(&process) {
            return;
        }
        // Only the two stretches next to this total can have changed.
        if old.is_none_or(|old| old.begun != process.begun) {
            if let Some(before) = self.before(end.running) {
                self.ends.keep(End::of(&before), process.begun);
            }
        }
        if let Some(old) = old {
            self.ends.remove(End::of(old));
        }
        let next = self.processes.range((Excluded(end.running), Unbounded)).next();
        self.ends.keep(end, next.and_then(|(_, next)| next.begun));
        self.processes.insert_mut(end.running, process);
    }
}

impl Runs {
    /// Put it in, instead of the one its total names.
    pub fn keep(&mut self, process: Process) {
        let count = Time::of(process.count);
        if let Some(log) = self.counts.get_mut(&count) {
            log.keep(process);
        } else {
            let mut log = Log::default();
            log.keep(process);
            self.counts.insert_mut(count, log);
        }
    }

    pub(super) fn edit(&self) -> Edit {
        Edit { current: self.clone(), original: BTreeMap::new() }
    }

    /// The process before the first stretch that contains the call.
    pub fn lost_after(&self, count: f64, at: f64) -> Option<Process> {
        if count.is_nan() || at.is_nan() {
            return None;
        }
        let log = self.counts.get(&Time::of(count))?;
        let running = log.ends.lost_after(Time::of(at))?;
        log.processes.get(&running).copied()
    }

    pub fn is_lost(&self, count: f64, at: f64) -> bool {
        self.lost_after(count, at).is_some()
    }
}

impl Edit {
    pub fn lost_after(&self, count: f64, at: f64) -> Option<Process> {
        self.current.lost_after(count, at)
    }

    pub fn is_lost(&self, count: f64, at: f64) -> bool {
        self.current.is_lost(count, at)
    }

    /// Enter the total dated `at`; when it is the latest of its count, the
    /// stretch lost before it. One that does not say how long its processes
    /// ran is not entered, nor one that is there.
    pub fn enter(&mut self, total: &Tally, at: f64) -> Option<Stretch> {
        let running = total.running?;
        let key = (Time::of(total.began), Time::of(running));
        let log = self.current.counts.get(&key.0);
        if log.is_some_and(|log| log.processes.contains_key(&key.1)) {
            return None;
        }
        let before = log.and_then(|log| log.before(key.1));
        let is_latest = log.and_then(|log| log.processes.last()).is_none_or(|(last, _)| *last < key.1);
        let ran = running - before.map_or(0.0, |before| before.running);
        let until = total.until.map(|until| until.max(at));
        let (earliest, latest) = (at - ran, total.latest.map_or(at, |latest| latest.max(at)) - ran);
        let begun = match total.started {
            Some(started) if started > latest + LATE_MS => None,
            Some(started) if started >= earliest - EARLY_MS => Some(started),
            _ => Some(earliest),
        };
        self.original.insert(key, None);
        self.current.keep(Process { count: total.began, running, ended: at, until, begun });
        let (before, begun) = (before.filter(|_| is_latest)?, begun?);
        Some(Stretch { after: before.ended, up_to: begun })
    }

    /// The total dated `own_at` holds a doubtful call dated `at`. Each model
    /// of a count has a date of its own, and they share its processes: an end
    /// only ever moves on.
    pub fn hold(&mut self, count: f64, own_at: f64, at: f64) {
        if count.is_nan() || own_at.is_nan() || at.is_nan() {
            return;
        }
        let count = Time::of(count);
        let Some(log) = self.current.counts.get(&count) else { return };
        let Some(first) = log.ends.from(Time::of(own_at)) else { return };
        if first.ended >= Time::of(at) {
            return;
        }
        // Every move removes one end from this date, including ties between
        // processes. Do not follow it on to the next date.
        let log = self.current.counts.get_mut(&count).expect("the count just found");
        let mut end = first;
        loop {
            let process = log.processes[&end.running];
            self.original.entry((count, end.running)).or_insert(Some(process));
            log.keep(Process { ended: at, ..process });
            let Some(next) = log.ends.from(first.ended).filter(|next| next.ended == first.ended) else { break };
            end = next;
        }
    }

    pub fn changes(&self) -> Vec<RunChange> {
        self.original
            .iter()
            .filter_map(|(&(count, running), original)| {
                let process = self.current.counts[&count].processes[&running];
                (*original != Some(process)).then_some(RunChange { process, new: original.is_none() })
            })
            .collect()
    }
}
