//! What the machines need of the world beside their files.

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
