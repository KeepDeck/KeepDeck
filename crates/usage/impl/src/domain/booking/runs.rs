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

#[cfg(test)]
mod tests;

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
    /// By count, then in the order their totals were written.
    processes: Vec<Process>,
}

/// A process as the batch leaves it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RunChange {
    pub process: Process,
    /// Its total was not in the log.
    pub new: bool,
}

impl Runs {
    /// Put it in, instead of the one its total names.
    pub fn keep(&mut self, process: Process) {
        self.processes.retain(|known| (known.count, known.running) != (process.count, process.running));
        self.processes.push(process);
        self.processes.sort_by(|a, b| a.count.total_cmp(&b.count).then(a.running.total_cmp(&b.running)));
    }

    /// Enter the total dated `at`; when it is the latest of its count, the
    /// stretch lost before it. One that does not say how long its processes
    /// ran is not entered, nor one that is there.
    pub fn enter(&mut self, total: &Tally, at: f64) -> Option<Stretch> {
        let running = total.running?;
        let of_it = || self.processes.iter().filter(|process| process.count == total.began);
        if of_it().any(|process| process.running == running) {
            return None;
        }
        let before = of_it().rfind(|process| process.running < running).copied();
        let is_latest = of_it().all(|process| process.running < running);
        let ran = running - before.map_or(0.0, |before| before.running);
        let until = total.until.map(|until| until.max(at));
        let (earliest, latest) = (at - ran, total.latest.map_or(at, |latest| latest.max(at)) - ran);
        let begun = match total.started {
            Some(started) if started > latest + LATE_MS => None,
            Some(started) if started >= earliest - EARLY_MS => Some(started),
            _ => Some(earliest),
        };
        self.keep(Process { count: total.began, running, ended: at, until, begun });
        let (before, begun) = (before.filter(|_| is_latest)?, begun?);
        Some(Stretch { after: before.ended, up_to: begun })
    }

    /// Of a call dated `at` that is lost for the count: the last process
    /// before it that wrote a total. None of a call that is not lost.
    pub fn lost_after(&self, count: f64, at: f64) -> Option<Process> {
        let lost = |pair: &&[Process]| {
            let (before, next) = (&pair[0], &pair[1]);
            let of_it = before.count == count && next.count == count;
            of_it && next.begun.is_some_and(|begun| Stretch { after: before.ended, up_to: begun }.has(at))
        };
        self.processes.windows(2).find(lost).map(|pair| pair[0])
    }

    pub fn is_lost(&self, count: f64, at: f64) -> bool {
        self.lost_after(count, at).is_some()
    }

    /// The total dated `own_at` holds a doubtful call dated `at`. Each model
    /// of a count has a date of its own, and they share its processes: an end
    /// only ever moves on.
    pub fn hold(&mut self, count: f64, own_at: f64, at: f64) {
        let ends = || self.processes.iter().filter(|process| process.count == count).map(|process| process.ended);
        let Some(ended) = ends().filter(|ended| *ended >= own_at).reduce(f64::min) else { return };
        for process in self.processes.iter_mut().filter(|process| process.count == count && process.ended == ended) {
            process.ended = ended.max(at);
        }
    }

    /// What is not in `before`, or was otherwise there.
    pub fn changes_since(&self, before: &Runs) -> Vec<RunChange> {
        let known = |process: &Process| before.processes.iter().find(|known| (known.count, known.running) == (process.count, process.running));
        let change = |process: &Process| match known(process) {
            Some(known) if known == process => None,
            known => Some(RunChange { process: *process, new: known.is_none() }),
        };
        self.processes.iter().filter_map(change).collect()
    }
}
