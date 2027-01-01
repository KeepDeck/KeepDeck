//! One state of the ledger as its readers have it. The time to interpret
//! old workspace numbers is fixed when told, even if nobody asks until later.

use super::bucket::{Bucket, Slot};
use super::ledger::{Contents, Session};

#[derive(Clone, Debug)]
pub struct Snapshot {
    pub contents: Contents,
    pub now: f64,
}

impl Snapshot {
    /// `contents` as they are at `now`, unix ms.
    pub fn of(contents: Contents, now: f64) -> Snapshot {
        Snapshot { contents, now }
    }

    /// Whether a reader of this one has nothing to learn from `contents`,
    /// told without reading them: a false may be wrong, as after a load.
    pub fn tells(&self, contents: &Contents) -> bool {
        let beside = |of: &Contents| (of.held_back, of.totals_since);
        self.contents.same_rows(contents) && beside(&self.contents) == beside(contents)
    }

    pub fn buckets(&self) -> impl Iterator<Item = (&Session, &Slot, &Bucket)> {
        self.contents.sessions.iter().flat_map(|(session, spent)| spent.buckets.iter().map(move |(slot, bucket)| (session, slot, bucket)))
    }
}
