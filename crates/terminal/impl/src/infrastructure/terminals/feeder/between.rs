//! A trial of a record written accepted in the middle of the output being
//! read, in a bench build and only where the bench asks for it: the output is
//! read in slices, and between two of them the write's answer waiting ahead of
//! the inbox is taken, so the next write goes out before the rest is read.
//!
//! Only that answer is: every other reply keeps its place. Nothing is shown in
//! the middle of the output: the steps the window's turn owes wait until the
//! screen is told it was fed.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::OnceLock;

use super::{Feeder, Step};

/// The most bytes read before the answer is looked for again.
pub(super) const SLICE: usize = 16 * 1024;

/// The most bytes a PTY's output comes in: its queue joins what was read up to
/// 64 KiB and no further. A bench's piece ends with a whole line, a little past
/// that.
const PTY_PIECE: usize = 64 * 1024;

/// Whether the answer is looked for once `read` bytes of a piece are read and
/// more are left: only where a PTY's piece could have more left too, or a
/// bench would count answers the app has no place to take.
pub(super) fn looked_for(read: usize) -> bool {
    read < PTY_PIECE
}

static BETWEEN: OnceLock<bool> = OnceLock::new();

/// Whether every terminal of the process takes a write's answer between two
/// slices of its output: said by the bench, once and before any is opened, as
/// nothing in this crate says it.
pub fn take_written_between(on: bool) {
    assert!(BETWEEN.set(on).is_ok(), "it is said already");
}

/// Whether a terminal opened now does.
pub(super) fn asked() -> bool {
    BETWEEN.get().is_some_and(|on| *on)
}

/// The records accepted between two slices, in every terminal.
static ACCEPTED: AtomicU64 = AtomicU64::new(0);

/// How many records the process accepted between two slices so far: a bench
/// that read none more over a time measured nothing of the trial in it.
pub fn accepted_between() -> u64 {
    ACCEPTED.load(Ordering::Relaxed)
}

/// What one output's reading has of the answers taken in the middle of it.
pub(super) struct Between {
    /// Whether an answer may still be taken: not once a turn owed steps.
    open: bool,
    /// The steps the last turn owes, for after the screen is told it was fed.
    pub(super) owed: VecDeque<Step>,
}

impl Between {
    pub(super) fn new() -> Self {
        Self {
            open: true,
            owed: VecDeque::new(),
        }
    }
}

impl Feeder {
    /// Reads `bytes` as [`VtEmulator::process`] does and tells where it
    /// stopped the same way; where asked for, in slices, a write's answer
    /// taken after each but the last, as far as it is [`looked_for`].
    ///
    /// [`VtEmulator::process`]: keepdeck_vt::VtEmulator::process
    pub(super) fn process_between(&mut self, bytes: &[u8], between: &mut Between) -> Option<usize> {
        let most = if self.between { SLICE } else { bytes.len() };
        let mut read = 0;
        loop {
            let slice = &bytes[read..bytes.len().min(read + most)];
            if let Some(stop) = self.screen.as_mut()?.process(slice) {
                return Some(read + stop);
            }
            read += slice.len();
            if read == bytes.len() {
                return None;
            }
            if looked_for(read) {
                self.take_written(between);
            }
        }
    }

    /// The write's answer waiting now, if one is, handled as when received,
    /// but for the steps its turn owes. None is taken once the app closes: the
    /// output is read to its end as ever.
    fn take_written(&mut self, between: &mut Between) {
        if !between.open || self.closing.load(Ordering::Relaxed) {
            return;
        }
        if let Some(result) = self.ahead.take_written() {
            let before = self.window_written();
            self.spill_answered(result, &mut between.owed);
            ACCEPTED.fetch_add(self.window_written() - before, Ordering::Relaxed);
            between.open = between.owed.is_empty();
        }
    }
}
