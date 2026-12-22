//! What the ledger needs of the app around it.

use super::bucket::Slot;
use super::ledger::Session;

/// The way to whoever shows the figures.
pub trait Announce: Send + Sync + 'static {
    /// These buckets of `session` hold something new.
    fn booked(&self, session: Session, slots: Vec<Slot>);
}
