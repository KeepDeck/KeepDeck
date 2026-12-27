//! Counts per 64 logical lines. A snapshot shares a sparse tree with the
//! next chunk. Updates copy the path to one group, including its subtotals.
//! Empty ranges and gaps in line numbers have no storage.

use std::ops::Range;
use std::sync::Arc;

const GROUP: usize = 64;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Buckets {
    base: u64,
    end: u64,
    root: Option<Arc<Node>>,
    pub(super) total: u64,
}

/// A power-of-two range aligned on its length. Both halves of a branch
/// contain hits, though its children may cover less than the whole half.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Node {
    start: u64,
    len: u64,
    sum: u64,
    data: Data,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Data {
    Leaf(Box<[u32; GROUP]>),
    Branch(Arc<Node>, Arc<Node>),
}

impl Node {
    fn leaf(bucket: u64, value: u32) -> Arc<Self> {
        let start = bucket & !(GROUP as u64 - 1);
        let mut counts = Box::new([0; GROUP]);
        counts[(bucket - start) as usize] = value;
        Arc::new(Self {
            start,
            len: GROUP as u64,
            sum: u64::from(value),
            data: Data::Leaf(counts),
        })
    }

    fn end(&self) -> u64 {
        self.start + self.len
    }

    fn contains(&self, bucket: u64) -> bool {
        (self.start..self.end()).contains(&bucket)
    }

    fn count(&self, bucket: u64) -> u32 {
        if !self.contains(bucket) {
            return 0;
        }
        match &self.data {
            Data::Leaf(counts) => counts[(bucket - self.start) as usize],
            Data::Branch(left, right) => {
                if bucket < right.start { left } else { right }.count(bucket)
            }
        }
    }

    /// The caller sets only a changed count. A missing child has zero hits.
    fn set(root: &mut Arc<Self>, bucket: u64, value: u32) {
        if !root.contains(bucket) {
            // The highest differing bit separates the two children. Bucket
            // numbers use at most 58 bits (one bucket per 64 line numbers).
            let len = 1u64 << (u64::BITS - (root.start ^ bucket).leading_zeros());
            let start = bucket & !(len - 1);
            let leaf = Self::leaf(bucket, value);
            let old = Arc::clone(root);
            let data = if bucket < root.start {
                Data::Branch(leaf, old)
            } else {
                Data::Branch(old, leaf)
            };
            *root = Arc::new(Self {
                start,
                len,
                sum: root.sum + u64::from(value),
                data,
            });
            return;
        }
        let node = Arc::make_mut(root);
        match &mut node.data {
            Data::Leaf(counts) => {
                let slot = &mut counts[(bucket - node.start) as usize];
                node.sum = node.sum - u64::from(*slot) + u64::from(value);
                *slot = value;
            }
            Data::Branch(left, right) => {
                let child = if bucket < node.start + node.len / 2 {
                    left
                } else {
                    right
                };
                Self::set(child, bucket, value);
                Self::refresh(root);
            }
        }
    }

    /// Trim only the two boundary paths. Interior subtrees stay shared.
    fn retain(root: &mut Arc<Self>, range: &Range<u64>) {
        if range.start <= root.start && root.end() <= range.end {
            return;
        }
        let node = Arc::make_mut(root);
        if node.start >= range.end || node.start + node.len <= range.start {
            node.sum = 0;
            return;
        }
        match &mut node.data {
            Data::Leaf(counts) => {
                let from = range.start.saturating_sub(node.start) as usize;
                let to = (range.end - node.start).min(node.len) as usize;
                counts[..from].fill(0);
                counts[to..].fill(0);
                node.sum = counts.iter().map(|&n| u64::from(n)).sum();
            }
            Data::Branch(left, right) => {
                Self::retain(left, range);
                Self::retain(right, range);
                Self::refresh(root);
            }
        }
    }

    fn refresh(root: &mut Arc<Self>) {
        let Data::Branch(left, right) = &root.data else {
            return;
        };
        if left.sum == 0 {
            *root = Arc::clone(right);
        } else if right.sum == 0 {
            *root = Arc::clone(left);
        } else {
            let sum = left.sum + right.sum;
            Arc::make_mut(root).sum = sum;
        }
    }

    /// Number of hits strictly before a bucket.
    fn rank(&self, end: u64) -> u64 {
        if end <= self.start {
            return 0;
        }
        if end >= self.end() {
            return self.sum;
        }
        match &self.data {
            Data::Leaf(counts) => counts[..(end - self.start) as usize]
                .iter()
                .map(|&n| u64::from(n))
                .sum(),
            Data::Branch(left, right) => left.rank(end) + right.rank(end),
        }
    }

    /// Bucket containing the zero-based hit in chronological order.
    fn select(&self, mut index: u64) -> Option<u64> {
        if index >= self.sum {
            return None;
        }
        match &self.data {
            Data::Branch(left, right) if index >= left.sum => right.select(index - left.sum),
            Data::Branch(left, _) => left.select(index),
            Data::Leaf(counts) => {
                for (i, &count) in counts.iter().enumerate() {
                    let count = u64::from(count);
                    if index < count {
                        return Some(self.start + i as u64);
                    }
                    index -= count;
                }
                None
            }
        }
    }
}

impl Buckets {
    pub(super) fn new(from: u64, to: u64) -> Self {
        Self {
            base: from,
            end: to.max(from),
            ..Self::default()
        }
    }

    pub(super) fn range_end(&self) -> u64 {
        self.end
    }

    pub(super) fn ensure_to(&mut self, to: u64) {
        self.end = self.end.max(to);
    }

    pub(super) fn in_range(&self, bucket: u64) -> bool {
        (self.base..self.end).contains(&bucket)
    }

    pub(super) fn count(&self, bucket: u64) -> u32 {
        self.root.as_ref().map_or(0, |root| root.count(bucket))
    }

    pub(super) fn add(&mut self, bucket: u64, amount: u64) {
        if amount > 0 {
            let old = self.count(bucket);
            self.update(bucket, old, u64::from(old).saturating_add(amount));
        }
    }

    pub(super) fn set(&mut self, bucket: u64, value: u64) {
        self.update(bucket, self.count(bucket), value);
    }

    fn update(&mut self, bucket: u64, old: u32, value: u64) {
        self.ensure_to(bucket.saturating_add(1));
        let new = u32::try_from(value).unwrap_or(u32::MAX);
        if !self.in_range(bucket) || new == old {
            return;
        }
        if let Some(root) = &mut self.root {
            Node::set(root, bucket, new);
        } else {
            self.root = Some(Node::leaf(bucket, new));
        }
        self.refresh();
    }

    fn refresh(&mut self) {
        self.total = self.root.as_ref().map_or(0, |node| node.sum);
        if self.total == 0 {
            self.root = None;
        }
    }

    pub(super) fn newer_than_bucket(&self, bucket: u64) -> u64 {
        self.total
            - self
                .root
                .as_ref()
                .map_or(0, |r| r.rank(bucket.saturating_add(1)))
    }

    pub(super) fn newest_nonempty(&self) -> Option<u64> {
        self.root.as_ref()?.select(self.total.checked_sub(1)?)
    }

    pub(super) fn oldest_nonempty(&self) -> Option<u64> {
        self.root.as_ref()?.select(0)
    }

    pub(super) fn nonempty_after(&self, bucket: u64) -> Option<u64> {
        let root = self.root.as_ref()?;
        root.select(root.rank(bucket.saturating_add(1)))
    }

    pub(super) fn nonempty_before(&self, bucket: u64) -> Option<u64> {
        let root = self.root.as_ref()?;
        root.select(root.rank(bucket).checked_sub(1)?)
    }

    pub(super) fn trim_before_bucket(&mut self, bucket: u64) {
        if bucket > self.base {
            self.retain(bucket..self.end.max(bucket));
        }
    }

    pub(super) fn truncate_to(&mut self, to: u64) {
        if to < self.end {
            self.retain(self.base.min(to)..to);
        }
    }

    fn retain(&mut self, range: Range<u64>) {
        self.base = range.start;
        self.end = range.end;
        if let Some(root) = &mut self.root {
            Node::retain(root, &range);
            self.refresh();
        }
    }
}
