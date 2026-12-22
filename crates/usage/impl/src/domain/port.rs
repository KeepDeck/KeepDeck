//! What the ledger needs of the app around it.

use super::bucket::Slot;
use super::ledger::Session;
use super::prices::Answer;

/// The way to whoever shows the figures.
pub trait Announce: Send + Sync + 'static {
    /// These buckets of `session` hold something new.
    fn booked(&self, session: Session, slots: Vec<Slot>);
}

/// The makers' prices, where they are published.
pub trait PriceList: Send + Sync + 'static {
    /// The list, unless it is still the one of `etag`.
    fn look(&self, etag: Option<&str>) -> Result<Answer, String>;
}
