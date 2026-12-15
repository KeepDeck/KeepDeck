//! What the machine needs of the disk its shapes are kept on: a port. The
//! machine decides when to read, to move a file aside and to write, and with
//! what; the port's implementation does the IO and says what it found.

use std::collections::BTreeMap;

use keepdeck_lifecycle_api::{PaneId, TeamId};

use crate::domain::shape::Shape;

/// What is kept on disk: each team's shape that is not the even grid —
/// `Custom`, or `Unreadable`, kept as it was — and the fork arrivals not yet
/// stood, by team: newcomer → its source.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Doc {
    pub teams: BTreeMap<TeamId, Shape>,
    pub arrivals: BTreeMap<TeamId, BTreeMap<PaneId, PaneId>>,
}

/// What a read of the store found: what it keeps (`Stored`); nothing kept
/// yet (`Missing`); a file this build cannot read at all (`Unreadable`);
/// one a newer build wrote (`Newer`); or no answer from the disk
/// (`Failed`).
#[derive(Clone, Debug, PartialEq)]
pub enum Read {
    Stored(Doc),
    Missing,
    Unreadable,
    Newer,
    Failed,
}

/// A save that kept nothing: the disk did not take the write.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NotWritten;

/// The store of the teams' shapes.
pub trait ShapeStore: Send + Sync + 'static {
    /// What the store keeps.
    fn load(&self) -> Read;
    /// Move the kept file aside, as evidence: true once it is aside, or
    /// when there is none.
    fn quarantine(&self) -> bool;
    /// Keep `doc` as revision `rev`, one write at a time: a revision no
    /// newer than the one written is taken as written.
    fn save(&self, rev: u64, doc: &Doc) -> Result<(), NotWritten>;
}
