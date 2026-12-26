//! The emulator's invariants, which the fuzzing checks after every step.

use super::VtEmulator;
use crate::lines::LineStore;

impl VtEmulator {
    /// The main buffer's history as it is kept, for a test to look into.
    pub(crate) fn store(&self) -> &LineStore {
        let main = self.state.buffers.main();
        main.store().expect("the main buffer keeps a history")
    }

    /// The first invariant the emulator's buffers break (`Buffers::check`,
    /// `first` the main buffer's first line number at the last check with
    /// no lines set aside), or `Ok` with that number now.
    pub(crate) fn check(&self, first: u64) -> Result<u64, String> {
        self.state.buffers.check(first)
    }
}
