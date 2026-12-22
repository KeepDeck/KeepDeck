//! What the operations on the history's files cost, in a bench build only:
//! the calls the worker makes anyway, each timed alone. None of them runs
//! inside another, so their times may be added up. The sums are the
//! process's, whichever terminal's file it was.

use std::array;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use crate::infrastructure::bench_clock::{Clock, Running, Spent};

/// One kind of call on the history's files.
#[derive(Clone, Copy)]
pub(crate) enum FileOp {
    /// The free space of the disk asked for, before a record is written.
    FreeSpace,
    /// A new file created and opened: a record's own, or a segment's.
    Create,
    /// A record's bytes written to its file or its segment, in one piece of
    /// work however many calls it takes.
    Data,
    /// A written file closed: a record's own at once, a segment's as nothing
    /// more goes into it.
    Close,
    /// The metadata of a written file read, for the room it takes.
    Metadata,
    /// A registered file removed, or tried to be: at its terminal's word,
    /// after the read that held it, or as its terminal closes. The clean-up
    /// of a write that failed midway is not counted, nor is a record that
    /// goes from a segment and leaves its file ([`record_removed`]).
    Remove,
}

/// The names the operations are told under, in [`FileOp`]'s order.
pub(crate) const NAMES: [&str; 6] = [
    "file_free_space",
    "file_create",
    "file_data",
    "file_close",
    "file_metadata",
    "file_remove",
];

static OPS: [Clock; NAMES.len()] = [const { Clock::new() }; NAMES.len()];

/// The records gone from their registries, a file with them or not.
static RECORDS_REMOVED: AtomicU64 = AtomicU64::new(0);

pub(super) fn record_removed() {
    RECORDS_REMOVED.fetch_add(1, Relaxed);
}

pub(crate) fn records_removed() -> u64 {
    RECORDS_REMOVED.load(Relaxed)
}

/// One `op` begun now, over as what this returns is dropped.
pub(super) fn begin(op: FileOp) -> Running<'static> {
    OPS[op as usize].begin()
}

/// Every operation's sums now, in [`NAMES`]' order.
pub(crate) fn spent() -> [Spent; NAMES.len()] {
    array::from_fn(|at| OPS[at].spent())
}
