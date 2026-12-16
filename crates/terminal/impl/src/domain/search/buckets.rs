//! Per-bucket search counts: one u32 per 64 logical line numbers, with the
//! bucket number and count kept apart from exact hits.

use std::collections::VecDeque;

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Buckets {
    /// Bucket index of `counts[0]`.
    pub(super) base: u64,
    pub(super) counts: VecDeque<u32>,
    pub(super) total: u64,
}

impl Buckets {
    pub(super) fn new(from: u64, to: u64) -> Buckets {
        let len = to.saturating_sub(from) as usize;
        let mut counts = VecDeque::with_capacity(len);
        counts.resize(len, 0);
        Buckets {
            base: from,
            counts,
            total: 0,
        }
    }

    pub(super) fn range_end(&self) -> u64 {
        self.base.saturating_add(self.counts.len() as u64)
    }

    pub(super) fn ensure_to(&mut self, to: u64) {
        if to > self.range_end() {
            let grow = (to - self.range_end()) as usize;
            let at = self.counts.len();
            self.counts.resize(at + grow, 0);
        }
    }

    pub(super) fn index(&self, bucket: u64) -> Option<usize> {
        if bucket >= self.base && bucket < self.range_end() {
            Some((bucket - self.base) as usize)
        } else {
            None
        }
    }

    pub(super) fn add(&mut self, bucket: u64, amount: u64) {
        if amount == 0 {
            return;
        }
        self.ensure_to(bucket.saturating_add(1));
        let Some(index) = self.index(bucket) else {
            return;
        };
        let old = self.counts[index] as u64;
        let new = old.saturating_add(amount).min(u32::MAX as u64);
        self.counts[index] = new as u32;
        self.total = self.total.saturating_add(new - old);
    }

    pub(super) fn set(&mut self, bucket: u64, value: u64) -> bool {
        self.ensure_to(bucket.saturating_add(1));
        let Some(index) = self.index(bucket) else {
            return false;
        };
        let old = self.counts[index] as u64;
        let new = value.min(u32::MAX as u64);
        self.counts[index] = new as u32;
        self.total = self.total.saturating_add(new).saturating_sub(old);
        true
    }

    pub(super) fn in_range(&self, bucket: u64) -> bool {
        self.index(bucket).is_some()
    }

    pub(super) fn count(&self, bucket: u64) -> u32 {
        self.index(bucket)
            .map_or(0, |index| self.counts[index])
    }

    pub(super) fn newer_than_bucket(&self, bucket: u64) -> u64 {
        let start = if bucket < self.base {
            0
        } else if bucket >= self.range_end() {
            return 0;
        } else {
            (bucket - self.base) as usize + 1
        };
        self.counts.iter().skip(start).map(|&c| u64::from(c)).sum()
    }

    pub(super) fn newest_nonempty(&self) -> Option<u64> {
        self.counts
            .iter()
            .rposition(|&c| c > 0)
            .map(|index| self.base + index as u64)
    }

    pub(super) fn oldest_nonempty(&self) -> Option<u64> {
        self.counts
            .iter()
            .position(|&c| c > 0)
            .map(|index| self.base + index as u64)
    }

    pub(super) fn nonempty_after(&self, bucket: u64) -> Option<u64> {
        let start = if bucket < self.base {
            0
        } else if bucket >= self.range_end() {
            return None;
        } else {
            (bucket - self.base) as usize + 1
        };
        self.counts
            .iter()
            .skip(start)
            .position(|&c| c > 0)
            .map(|index| self.base + start as u64 + index as u64)
    }

    pub(super) fn nonempty_before(&self, bucket: u64) -> Option<u64> {
        if bucket <= self.base {
            return None;
        }
        let end = (bucket - self.base).min(self.counts.len() as u64) as usize;
        self.counts
            .iter()
            .take(end)
            .rposition(|&c| c > 0)
            .map(|index| self.base + index as u64)
    }

    pub(super) fn trim_before_bucket(&mut self, bucket: u64) {
        if bucket <= self.base {
            return;
        }
        let drop = (bucket - self.base).min(self.counts.len() as u64) as usize;
        for _ in 0..drop {
            if let Some(value) = self.counts.pop_front() {
                self.total = self.total.saturating_sub(u64::from(value));
            }
        }
        self.base = self.base.saturating_add(drop as u64);
        if self.counts.is_empty() && self.base < bucket {
            self.base = bucket;
        }
    }

    pub(super) fn truncate_to(&mut self, to: u64) {
        if to >= self.range_end() {
            return;
        }
        if to <= self.base {
            self.counts.clear();
            self.total = 0;
            self.base = to;
            return;
        }
        let keep = (to - self.base) as usize;
        while self.counts.len() > keep {
            if let Some(value) = self.counts.pop_back() {
                self.total = self.total.saturating_sub(u64::from(value));
            }
        }
    }

}
