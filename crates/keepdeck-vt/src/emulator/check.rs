//! The emulator's invariants, which the fuzzing checks after every step.

use super::VtEmulator;

impl VtEmulator {
    /// The first invariant the emulator's buffers break (`Buffers::check`,
    /// `evicted` the main buffer's first line number before the step), or
    /// `Ok` with that number now.
    pub(crate) fn check(&self, evicted: u64) -> Result<u64, String> {
        self.state.buffers.check(evicted)
    }
}
