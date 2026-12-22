//! What the limits need from the world, in their own words.

use super::reading::{Day, LimitWindow, Peak};
use super::readings::kept::{self, Journal};
use super::readings::last::Accounts;

/// One line of the peaks' file.
#[derive(Clone, Debug, PartialEq)]
pub enum Line {
    /// The window's readings are known from this instant on.
    Covered { window: LimitWindow, since: i64 },
    /// The window's highest reading of a day, as far as it was known when
    /// the line was written: a later line may raise it.
    Highest {
        window: LimitWindow,
        day: Day,
        peak: Peak,
    },
    /// The limit filed under `from` was filed under `to` from this instant
    /// on. Only the readings show it, and they do not last.
    Moved { from: LimitWindow, to: LimitWindow, at: i64 },
}

/// What the peaks' file holds.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Contents {
    pub lines: Vec<Line>,
    /// The lines this build cannot read, as they stand: they go back into
    /// the file whenever it is written anew.
    pub foreign: Vec<String>,
}

/// Where the peaks outlive the process and the readings they were taken
/// from. Every call blocks until it has answered.
pub trait PeakStore: Send + Sync + 'static {
    /// A file that is not there holds nothing; one that is there and cannot
    /// be read is an error, never taken for an empty one.
    fn load(&self) -> Result<Contents, StoreError>;
    /// Add the lines at the end.
    fn append(&self, lines: &[Line]) -> Result<(), StoreError>;
    /// Put the contents in place of all the file holds, whole or not at all.
    fn rewrite(&self, contents: &Contents) -> Result<(), StoreError>;
}

/// The readings' journal. Every call blocks until it has answered.
pub trait JournalStore: Send + Sync + 'static {
    /// One that is not there holds nothing; one that is there and cannot be
    /// read is an error, never taken for an empty one.
    fn load(&self) -> Result<Journal, StoreError>;
    /// Add the lines at the end.
    fn append(&self, lines: &[kept::Line]) -> Result<(), StoreError>;
    /// Put the lines in place of all it holds, whole or not at all.
    fn rewrite(&self, lines: &[kept::Line]) -> Result<(), StoreError>;
    /// See that a checked copy of it is kept as it was before it was ever
    /// written anew: the one there is, or one made now.
    fn keep_copy(&self) -> Result<(), StoreError>;
}

/// The accounts as they stood last. Every call blocks until it has answered.
pub trait LastStore: Send + Sync + 'static {
    /// A file that is not there, or holds nothing that reads, holds none:
    /// it only spares the bar an empty start. One that cannot be read is an
    /// error.
    fn load(&self) -> Result<Accounts, StoreError>;
    fn save(&self, accounts: &Accounts) -> Result<(), StoreError>;
}

/// Why the store did not do as asked. The world's words for it are data, for
/// the log: nothing decides by them.
#[derive(Clone, Debug, PartialEq)]
pub struct StoreError {
    pub why: String,
}

/// The reader's calendar.
pub trait Calendar: Send + Sync + 'static {
    /// The day `at` falls on; none for an instant no calendar has.
    fn day_of(&self, at: i64) -> Option<Day>;
}
