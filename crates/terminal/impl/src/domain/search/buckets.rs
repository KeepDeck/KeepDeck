//! Per-bucket search counts: one u32 per 64 logical line numbers, with the
//! bucket number and count kept apart from exact hits.
//!
//! The counts are kept in groups, which copies of the table share: a change
//! copies the groups it is in, never the others, however long the history is.

use std::collections::VecDeque;
use std::sync::Arc;

/// The buckets of one group.
const GROUP: usize = 256;

/// The counts of the buckets from a multiple of [`GROUP`] on: none for those
/// the table does not reach.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Group {
    sum: u64,
    counts: [u32; GROUP],
}

impl Group {
    /// Sets the counts at `slots` to none.
    fn clear(self: &mut Arc<Group>, slots: std::ops::Range<usize>) {
        if self.counts[slots.clone()].iter().all(|&count| count == 0) {
            return;
        }
        let group = Arc::make_mut(self);
        for count in &mut group.counts[slots] {
            group.sum -= u64::from(std::mem::take(count));
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Buckets {
    /// The first bucket it reaches.
    base: u64,
    /// The one past the last.
    end: u64,
    /// The groups from the one of `base` to that of the last bucket.
    groups: VecDeque<Arc<Group>>,
    pub(super) total: u64,
}

/// The group a bucket is in, and its place there.
fn place(bucket: u64) -> (u64, usize) {
    let group = GROUP as u64;
    (bucket / group, (bucket % group) as usize)
}

impl Buckets {
    pub(super) fn new(from: u64, to: u64) -> Buckets {
        let mut buckets = Buckets {
            base: from,
            end: from,
            groups: VecDeque::new(),
            total: 0,
        };
        buckets.ensure_to(to);
        buckets
    }

    pub(super) fn range_end(&self) -> u64 {
        self.end
    }

    pub(super) fn ensure_to(&mut self, to: u64) {
        if to <= self.end {
            return;
        }
        let groups = place(to - 1).0 - place(self.base).0 + 1;
        if groups as usize > self.groups.len() {
            let empty = Arc::new(Group {
                sum: 0,
                counts: [0; GROUP],
            });
            self.groups.resize(groups as usize, empty);
        }
        self.end = to;
    }

    /// Where `bucket`'s count is, if the table reaches it.
    fn index(&self, bucket: u64) -> Option<(usize, usize)> {
        let (group, slot) = place(bucket);
        self.in_range(bucket)
            .then(|| ((group - place(self.base).0) as usize, slot))
    }

    pub(super) fn add(&mut self, bucket: u64, amount: u64) {
        if amount > 0 {
            self.set(bucket, u64::from(self.count(bucket)).saturating_add(amount));
        }
    }

    pub(super) fn set(&mut self, bucket: u64, value: u64) {
        self.ensure_to(bucket.saturating_add(1));
        let new = u32::try_from(value).unwrap_or(u32::MAX);
        let old = self.count(bucket);
        let Some((group, slot)) = self.index(bucket).filter(|_| new != old) else {
            return;
        };
        let group = Arc::make_mut(&mut self.groups[group]);
        group.counts[slot] = new;
        group.sum = group.sum + u64::from(new) - u64::from(old);
        self.total = self.total + u64::from(new) - u64::from(old);
    }

    pub(super) fn in_range(&self, bucket: u64) -> bool {
        (self.base..self.end).contains(&bucket)
    }

    pub(super) fn count(&self, bucket: u64) -> u32 {
        self.index(bucket)
            .map_or(0, |(group, slot)| self.groups[group].counts[slot])
    }

    pub(super) fn newer_than_bucket(&self, bucket: u64) -> u64 {
        if bucket < self.base {
            return self.total;
        }
        let Some((group, slot)) = self.index(bucket) else {
            return 0;
        };
        let own = &self.groups[group].counts[slot + 1..];
        let own: u64 = own.iter().map(|&count| u64::from(count)).sum();
        let newer = self.groups.iter().skip(group + 1);
        own + newer.map(|group| group.sum).sum::<u64>()
    }

    pub(super) fn newest_nonempty(&self) -> Option<u64> {
        self.nonempty_before(self.end)
    }

    pub(super) fn oldest_nonempty(&self) -> Option<u64> {
        self.nonempty_from(self.base)
    }

    pub(super) fn nonempty_after(&self, bucket: u64) -> Option<u64> {
        self.nonempty_from(bucket.saturating_add(1))
    }

    /// The oldest bucket with hits from `bucket` on.
    fn nonempty_from(&self, bucket: u64) -> Option<u64> {
        let (first, mut slot) = place(bucket.max(self.base));
        let base = place(self.base).0;
        let groups = self.groups.iter().enumerate();
        for (at, group) in groups.skip((first - base) as usize) {
            let from = std::mem::take(&mut slot);
            if group.sum == 0 {
                continue;
            }
            if let Some(found) = group.counts[from..].iter().position(|&count| count > 0) {
                return Some((base + at as u64) * GROUP as u64 + (from + found) as u64);
            }
        }
        None
    }

    /// The newest bucket with hits before `bucket`.
    pub(super) fn nonempty_before(&self, bucket: u64) -> Option<u64> {
        let last = bucket.min(self.end).checked_sub(1)?;
        let (last, slot) = self.index(last)?;
        let base = place(self.base).0;
        let mut to = slot + 1;
        for (at, group) in self.groups.iter().enumerate().take(last + 1).rev() {
            let to = std::mem::replace(&mut to, GROUP);
            if group.sum == 0 {
                continue;
            }
            if let Some(found) = group.counts[..to].iter().rposition(|&count| count > 0) {
                return Some((base + at as u64) * GROUP as u64 + found as u64);
            }
        }
        None
    }

    pub(super) fn trim_before_bucket(&mut self, bucket: u64) {
        if bucket <= self.base {
            return;
        }
        if bucket >= self.end {
            *self = Buckets::new(bucket, bucket);
            return;
        }
        let (group, slot) = place(bucket);
        self.groups.drain(..(group - place(self.base).0) as usize);
        self.groups[0].clear(0..slot);
        self.base = bucket;
        self.sum_up();
    }

    pub(super) fn truncate_to(&mut self, to: u64) {
        if to >= self.end {
            return;
        }
        if to <= self.base {
            *self = Buckets::new(to, to);
            return;
        }
        let (group, slot) = place(to - 1);
        let last = (group - place(self.base).0) as usize;
        self.groups.truncate(last + 1);
        self.groups[last].clear(slot + 1..GROUP);
        self.end = to;
        self.sum_up();
    }

    fn sum_up(&mut self) {
        self.total = self.groups.iter().map(|group| group.sum).sum();
    }
}
