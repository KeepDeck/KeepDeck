//! The invariants the two buffers keep together, which the fuzzing checks
//! after every step.

use super::Buffers;

impl Buffers {
    /// The first invariant the buffers break, or `Ok`: each keeps its own
    /// (`Screen::check`); both have one size; the alternate buffer holds its
    /// screen only; the main buffer's first line number is at least
    /// `evicted`, the one it had before; and the alternate screen's lines sit
    /// right after the main buffer's history. Returns the main buffer's first
    /// line number.
    pub(crate) fn check(&self, evicted: u64) -> Result<u64, String> {
        self.main
            .check()
            .map_err(|broken| format!("main: {broken}"))?;
        self.alt
            .check()
            .map_err(|broken| format!("alt: {broken}"))?;
        let (main, alt) = (&self.main, &self.alt);
        if (main.cols(), main.rows()) != (alt.cols(), alt.rows()) {
            return Err(format!(
                "main is {}×{} and alt {}×{}",
                main.cols(),
                main.rows(),
                alt.cols(),
                alt.rows()
            ));
        }
        if alt.held() != alt.rows() {
            return Err(format!(
                "alt holds {} lines for {} rows",
                alt.held(),
                alt.rows()
            ));
        }
        if main.evicted() < evicted {
            return Err(format!(
                "main's first line went back from {evicted} to {}",
                main.evicted()
            ));
        }
        let first = self.first().0;
        let expected = if self.alt_active {
            main.evicted() + main.history() as u64
        } else {
            main.evicted()
        };
        if first != expected {
            return Err(format!("the shown first line is {first}, not {expected}"));
        }
        Ok(main.evicted())
    }
}
