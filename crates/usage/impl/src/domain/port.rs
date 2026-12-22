//! What the machines need of the world beside their files.

use super::digest::Digest;
use super::ledger::Session;
use super::prices::Answer;

/// The makers' prices, where they are published.
pub trait PriceList: Send + Sync + 'static {
    /// The list, unless it is still the one of `etag`.
    fn look(&self, etag: Option<&str>) -> Result<Answer, String>;
}

/// Whoever tells the user that they won something.
pub trait AwardNotices: Send + Sync + 'static {
    /// Tell of each of these. What was shown comes back later, under the same
    /// attempt. False where nobody is there to do it.
    fn won(&self, attempt: u64, ids: &[String]) -> bool;
}

/// Whoever tells the user how the last week went.
pub trait DigestNotices: Send + Sync + 'static {
    /// Tell of it. Whether it was shown comes back later, under the same
    /// attempt. False where nobody is there to do it.
    fn week_over(&self, attempt: u64, digest: &Digest) -> bool;
}

/// Whoever can read the files of a session, which are its agent's.
pub trait SessionFiles: Send + Sync + 'static {
    /// Read them. What they say comes back later, under the same attempt.
    fn read(&self, attempt: u64, session: &Session);
    /// Read what is in `file` since then, or in the session's own where none
    /// is named. It comes back in the same way.
    fn read_end(&self, attempt: u64, session: &Session, file: Option<&str>, from: f64);
}
