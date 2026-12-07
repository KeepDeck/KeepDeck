//! The invariants the two buffers keep together, which the fuzzing checks
//! after every step.

use super::Buffers;

impl Buffers {
    /// The first invariant the buffers break, or `Ok`: each keeps its own
    /// (`Screen::check`); both have one size; the alternate buffer holds its
    /// screen only, numbered from the line holding the main screen's first
    /// row; and, when no lines are set aside, the main buffer's first line
    /// is at least `first`, the one it had at the last such check. Returns
    /// the main buffer's first line then, `first` while lines are set aside.
    pub(crate) fn check(&self, first: u64) -> Result<u64, String> {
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
        if self.alt_active && alt.first_line() != main.screen_line() {
            return Err(format!(
                "alt starts at line {:?}, main's screen at {:?}",
                alt.first_line(),
                main.screen_line()
            ));
        }
        if main.has_pending() {
            return Ok(first);
        }
        let now = main.first_line().0;
        if now < first {
            return Err(format!("main's first line went back from {first} to {now}"));
        }
        Ok(now)
    }
}
