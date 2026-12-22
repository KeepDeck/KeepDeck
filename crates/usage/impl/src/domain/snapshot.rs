//! One state of the ledger as its readers have it: what is booked, the
//! prices it is told in, and whose each workspace is. They belong together
//! and are swapped together, so no figure is worked out from two of them.

use super::bucket::{Bucket, Slot};
use super::ledger::{Contents, Session};
use super::places::Workspaces;

#[derive(Clone, Debug)]
pub struct Snapshot {
    pub contents: Contents,
    pub workspaces: Workspaces,
}

impl Snapshot {
    /// `contents` as they are at `now`, unix ms.
    pub fn of(contents: Contents, now: f64) -> Snapshot {
        let rows = buckets(&contents).map(|(_, _, bucket)| (&bucket.place, bucket.last_at));
        let workspaces = Workspaces::of(rows, contents.totals_since, now);
        Snapshot { contents, workspaces }
    }

    /// Whether a reader of this one has nothing to learn from `contents`,
    /// told without reading them: a false may be wrong, as after a load.
    pub fn tells(&self, contents: &Contents) -> bool {
        let beside = |of: &Contents| (of.held_back, of.complete, of.per_model_since, of.totals_since);
        self.contents.same_rows(contents) && beside(&self.contents) == beside(contents)
    }

    pub fn buckets(&self) -> impl Iterator<Item = (&Session, &Slot, &Bucket)> + Clone {
        buckets(&self.contents)
    }
}

fn buckets(contents: &Contents) -> impl Iterator<Item = (&Session, &Slot, &Bucket)> + Clone {
    contents.sessions.iter().flat_map(|(session, spent)| spent.buckets.iter().map(move |(slot, bucket)| (session, slot, bucket)))
}
