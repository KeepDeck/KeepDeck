//! A trial of a record written accepted in the middle of the output being
//! read, in a bench build and only where the bench asks for it: the output is
//! read in slices, and between two of them the write's answer waiting ahead of
//! the inbox is taken, so the next write goes out before the rest is read.
//!
//! Only that answer is: every other reply keeps its place. Nothing is shown in
//! the middle of the output: the steps the window's turn owes wait until the
//! screen is told it was fed.

use std::collections::VecDeque;
use std::sync::atomic::Ordering;
use std::sync::OnceLock;

use super::{Feeder, Step};

/// The most bytes read before the answer is looked for again.
pub(super) const SLICE: usize = 16 * 1024;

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
    /// taken after each but the last.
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
            self.take_written(between);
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
            self.spill_answered(result, &mut between.owed);
            between.open = between.owed.is_empty();
        }
    }
}
