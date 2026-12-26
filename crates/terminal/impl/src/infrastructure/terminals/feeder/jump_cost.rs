//! What the thumb jumps cost the feeder, in a bench build only: how often
//! each stretch of a pass came, how long it took in all and at the longest,
//! and how the passes ended. The sums are the process's, for a bench of one
//! terminal.
//!
//! How many bodies a pass unpacks is not counted: keepdeck-vt tells it to no
//! one. A portion unpacks one at the most, and may unpack none; finding the
//! row a view goes to, which may unpack too, is within [`ANSWER`], or within
//! a later draw when a record was missing for it.

use std::fmt::Write;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering::{Acquire, Relaxed, Release};
use std::time::Instant;

use crate::infrastructure::bench_clock::nanos;

/// One kind of stretch, since it was last taken.
pub(super) struct Stretch {
    count: AtomicU64,
    ns: AtomicU64,
    longest: AtomicU64,
}

impl Stretch {
    const fn new() -> Self {
        Self {
            count: AtomicU64::new(0),
            ns: AtomicU64::new(0),
            longest: AtomicU64::new(0),
        }
    }

    /// One begun now, counted as what this returns is dropped.
    pub(super) fn begin(&'static self) -> Running {
        Running {
            stretch: self,
            started: Instant::now(),
        }
    }

    fn take(&self) -> Sum {
        Sum {
            count: self.count.swap(0, Relaxed),
            ns: self.ns.swap(0, Relaxed),
            longest: self.longest.swap(0, Relaxed),
        }
    }
}

/// A stretch under way.
#[must_use]
pub(super) struct Running {
    stretch: &'static Stretch,
    started: Instant,
}

impl Drop for Running {
    fn drop(&mut self) {
        let ns = nanos(self.started, Instant::now());
        self.stretch.count.fetch_add(1, Relaxed);
        self.stretch.ns.fetch_add(ns, Relaxed);
        self.stretch.longest.fetch_max(ns, Relaxed);
    }
}

/// One call of `count_exact`, whatever it came to: a missing record too.
pub(super) static PORTION: Stretch = Stretch::new();
/// All a pass does at one go: a portion with what begins the count before it
/// and, after the last one, the row chosen and the view answered.
pub(super) static TURN: Stretch = Stretch::new();
/// From a pass's going behind whatever waits in the inbox to its next turn,
/// or to its end if it is dropped before that.
pub(super) static QUEUE: Stretch = Stretch::new();
/// From a record found missing to the pass's next turn, or to its end.
pub(super) static NEED: Stretch = Stretch::new();
/// A view told its place, or that it gets none, and what that asks for at
/// once: its row found and its Frame made and shown, unless a record is
/// missing for them.
pub(super) static ANSWER: Stretch = Stretch::new();

/// How a pass ended.
#[derive(Clone, Copy)]
pub(super) enum End {
    /// All was counted.
    Done,
    /// It was wanted no more, or not at that width or on that screen.
    Cancelled,
    Refused,
}

/// The passes that ended since they were last taken, in [`End`]'s order.
static ENDED: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];
/// The passes begun and not ended.
static UNDER_WAY: AtomicU64 = AtomicU64::new(0);
/// The places told to views since the process began.
static PLACED: AtomicU64 = AtomicU64::new(0);

pub(super) fn begun() {
    UNDER_WAY.fetch_add(1, Relaxed);
}

/// A pass ended so, its stretches all counted by now.
pub(super) fn ended(end: End) {
    ENDED[end as usize].fetch_add(1, Release);
    UNDER_WAY.fetch_sub(1, Release);
}

/// A view is about to be told its place.
pub(super) fn placing() {
    PLACED.fetch_add(1, Relaxed);
}

/// How many places the exact height told views so far, the one being told
/// among them: a Frame shown after it went up may be the jump's own.
pub fn jumps_placed() -> u64 {
    PLACED.load(Relaxed)
}

/// What one kind of stretch came to.
#[derive(Clone, Copy)]
struct Sum {
    count: u64,
    ns: u64,
    longest: u64,
}

/// What the passes ended since the last taking came to.
#[derive(Clone, Copy)]
pub struct JumpCost {
    pub done: u64,
    pub cancelled: u64,
    pub refused: u64,
    portion: Sum,
    turn: Sum,
    queue: Sum,
    need: Sum,
    answer: Sum,
}

impl JumpCost {
    /// All counted since it was last taken, and the counts begun anew; none,
    /// and nothing taken, until a pass has ended and while one is under way.
    pub fn take() -> Option<JumpCost> {
        // In this order: a pass seen to end was seen to begin.
        if ENDED.iter().all(|ended| ended.load(Acquire) == 0) || UNDER_WAY.load(Acquire) > 0 {
            return None;
        }
        let ended = |end: End| ENDED[end as usize].swap(0, Relaxed);
        Some(JumpCost {
            done: ended(End::Done),
            cancelled: ended(End::Cancelled),
            refused: ended(End::Refused),
            portion: PORTION.take(),
            turn: TURN.take(),
            queue: QUEUE.take(),
            need: NEED.take(),
            answer: ANSWER.take(),
        })
    }

    /// The counts as `name=value` words: how the passes ended, then each
    /// kind of stretch, how many, their time and the longest, in ms.
    pub fn fields(&self) -> String {
        let ms = |ns: u64| ns as f64 / 1e6;
        let mut told = format!(
            "done={} cancelled={} refused={}",
            self.done, self.cancelled, self.refused
        );
        for (name, sum) in [
            ("portion", self.portion),
            ("turn", self.turn),
            ("queue", self.queue),
            ("need", self.need),
            ("answer", self.answer),
        ] {
            let _ = write!(
                told,
                " {name}={} {name}_ms={:.3} {name}_longest_ms={:.3}",
                sum.count,
                ms(sum.ns),
                ms(sum.longest),
            );
        }
        told
    }
}
