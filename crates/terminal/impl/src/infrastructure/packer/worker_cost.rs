//! What the one worker was busy with, in a bench build only: each job from
//! its leaving the queue to its reply sent, under its kind. The wait for a
//! job is in none of them, nor is a job's own wait in the queue.
//!
//! The worker does one job at a time, so the kinds' times add up to the time
//! it was busy. Everything else told is inside those jobs and is never added
//! to them: a write's two parts, and the calls on the files
//! ([`FileOp`](crate::infrastructure::spill_file::cost::FileOp)). The sums
//! are the process's, for a bench with one packer: they are of the worker
//! all terminals share, not of any one terminal.

use std::array;
use std::fmt::Write;
use std::sync::atomic::Ordering::Relaxed;
use std::time::Instant;

use super::queue::QueueEvent;
use super::{write_cost, Job};
use crate::infrastructure::bench_clock::{nanos, Clock, Running, Spent};
use crate::infrastructure::spill_file::cost;

/// What the worker takes from its queue, by kind.
#[derive(Clone, Copy)]
enum Kind {
    Pack,
    Write,
    Remove,
    Read,
    Copy,
    Retry,
    Close,
    Open,
    /// The path of the history's files handed over.
    Path,
}

/// The names the kinds are told under, in [`Kind`]'s order.
const NAMES: [&str; 9] = [
    "pack", "write", "remove", "read", "copy", "retry", "close", "open", "path",
];

static KINDS: [Clock; NAMES.len()] = [const { Clock::new() }; NAMES.len()];

/// The work `event` brings begun now, over as what this returns is dropped.
pub(super) fn begin(event: &QueueEvent<Job>) -> Running<'static> {
    let kind = match event {
        QueueEvent::Work(Job::Pack(..)) => Kind::Pack,
        QueueEvent::Work(Job::Write(_)) => Kind::Write,
        QueueEvent::Work(Job::Remove(_)) => Kind::Remove,
        QueueEvent::Work(Job::Read(..)) => Kind::Read,
        QueueEvent::Work(Job::Copy(_)) => Kind::Copy,
        QueueEvent::Work(Job::Retry(_)) => Kind::Retry,
        QueueEvent::Close(_) => Kind::Close,
        QueueEvent::Open(_) => Kind::Open,
        QueueEvent::History(_) => Kind::Path,
    };
    KINDS[kind as usize].begin()
}

/// The packing jobs done so far.
pub(crate) fn packing() -> Spent {
    KINDS[Kind::Pack as usize].spent()
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Sums {
    kinds: [Spent; NAMES.len()],
    /// The writes' own two parts: the record prepared, then its file made.
    prepare_ns: u64,
    file_ns: u64,
    files: [Spent; cost::NAMES.len()],
    /// The records let go of, whether or not a file went with each.
    records_removed: u64,
}

impl Sums {
    fn since(&self, earlier: &Sums) -> Sums {
        Sums {
            kinds: array::from_fn(|at| self.kinds[at].since(earlier.kinds[at])),
            prepare_ns: self.prepare_ns - earlier.prepare_ns,
            file_ns: self.file_ns - earlier.file_ns,
            files: array::from_fn(|at| self.files[at].since(earlier.files[at])),
            records_removed: self.records_removed - earlier.records_removed,
        }
    }

    fn busy_ns(&self) -> u64 {
        self.kinds.iter().map(|kind| kind.ns).sum()
    }

    /// The sums as `name=value` words: the time busy, each kind's jobs and
    /// time, each file operation's calls and time, the writes' two parts,
    /// then the records removed. Times are in ms.
    fn fields(&self) -> String {
        let ms = |ns: u64| ns as f64 / 1e6;
        let mut told = format!("busy_ms={:.1}", ms(self.busy_ns()));
        let mut tell = |name: &str, spent: &Spent| {
            let _ = write!(told, " {name}={} {name}_ms={:.1}", spent.calls, ms(spent.ns));
        };
        for (name, kind) in NAMES.iter().zip(&self.kinds) {
            tell(name, kind);
        }
        for (name, file) in cost::NAMES.iter().zip(&self.files) {
            tell(name, file);
        }
        let _ = write!(
            told,
            " write_prepare_ms={:.1} write_file_ms={:.1} records_removed={}",
            ms(self.prepare_ns),
            ms(self.file_ns),
            self.records_removed,
        );
        told
    }
}

/// What the worker had done by one moment.
pub struct WorkerCost {
    at: Instant,
    sums: Sums,
}

impl WorkerCost {
    /// Read now, with no wait for the worker. What it is in the middle of is
    /// not counted yet, so two readings may be off by one job at each end.
    pub fn read() -> WorkerCost {
        WorkerCost {
            at: Instant::now(),
            sums: Sums {
                kinds: array::from_fn(|at| KINDS[at].spent()),
                prepare_ns: write_cost::PREPARE_NS.load(Relaxed),
                file_ns: write_cost::FILE_NS.load(Relaxed),
                files: cost::spent(),
                records_removed: cost::records_removed(),
            },
        }
    }

    /// What came since `earlier`, as `name=value` words: the time between
    /// the two readings, `window_ms`, then the sums.
    pub fn fields_since(&self, earlier: &WorkerCost) -> String {
        format!(
            "window_ms={:.1} {}",
            nanos(earlier.at, self.at) as f64 / 1e6,
            self.sums.since(&earlier.sums).fields(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spent(calls: u64, ms: u64) -> Spent {
        Spent {
            calls,
            ns: ms * 1_000_000,
        }
    }

    #[test]
    fn the_time_busy_is_the_kinds_alone_and_counts_nothing_inside_them_again() {
        let mut before = Sums::default();
        before.kinds[Kind::Write as usize] = spent(1, 5);
        before.files[cost::FileOp::Create as usize] = spent(1, 2);
        before.records_removed = 1;
        let mut after = before;
        after.kinds[Kind::Pack as usize] = spent(4, 20);
        after.kinds[Kind::Write as usize] = spent(3, 35);
        after.kinds[Kind::Remove as usize] = spent(2, 10);
        after.prepare_ns = 4_000_000;
        after.file_ns = 25_000_000;
        after.files[cost::FileOp::Create as usize] = spent(3, 12);
        after.files[cost::FileOp::Remove as usize] = spent(2, 9);
        after.records_removed = 8;

        let told = after.since(&before).fields();
        let words: Vec<&str> = told.split(' ').collect();
        for word in [
            "busy_ms=60.0",
            "pack=4",
            "pack_ms=20.0",
            "write=2",
            "write_ms=30.0",
            "remove=2",
            "remove_ms=10.0",
            "write_prepare_ms=4.0",
            "write_file_ms=25.0",
            "file_create=2",
            "file_create_ms=10.0",
            "file_remove=2",
            "file_remove_ms=9.0",
            "records_removed=7",
        ] {
            assert!(words.contains(&word), "{word} in {told}");
        }
    }
}
