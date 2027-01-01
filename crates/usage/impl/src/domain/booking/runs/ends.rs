//! The ends of one count in date order. The end of a process and the start
//! of its successor bound a stretch of lost calls. Those stretches can overlap.
//!
//! A compressed binary trie splits at the first differing bit of (ended,
//! running). At most 128 branches lie on a path, even for ordered inserts.
//! Each branch keeps the furthest start so that a lookup can skip a whole
//! subtree of stretches that cannot contain the call.

use std::sync::Arc;

use super::{Process, Time};

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(super) struct End {
    pub ended: Time,
    pub running: Time,
}

impl End {
    pub fn of(process: &Process) -> Self {
        Self {
            ended: Time::of(process.ended),
            running: Time::of(process.running),
        }
    }

    fn common(self, other: Self) -> u32 {
        if self.ended == other.ended {
            64 + (self.running.bits ^ other.running.bits).leading_zeros()
        } else {
            (self.ended.bits ^ other.ended.bits).leading_zeros()
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Ends {
    root: Option<Arc<Node>>,
}

impl Ends {
    pub fn keep(&mut self, end: End, begun: Option<f64>) {
        let up_to = begun
            .filter(|at| !at.is_nan())
            .map(Time::of)
            .filter(|at| *at > end.ended);
        let leaf = Arc::new(Node {
            first: end,
            last: end,
            up_to,
            children: None,
        });
        self.root = Some(match self.root.take() {
            None => leaf,
            Some(root) => root.insert(leaf),
        });
    }

    pub fn remove(&mut self, end: End) {
        self.root = self.root.as_ref().and_then(|root| root.remove(end));
    }

    pub fn from(&self, at: Time) -> Option<End> {
        let mut node = self.root.as_ref()?;
        if node.last.ended < at {
            return None;
        }
        while let Some((left, right)) = &node.children {
            node = if left.last.ended >= at { left } else { right };
        }
        Some(node.first)
    }

    pub fn lost_after(&self, at: Time) -> Option<Time> {
        self.root.as_ref()?.lost_after(at)
    }
}

#[derive(Debug, PartialEq)]
struct Node {
    first: End,
    last: End,
    up_to: Option<Time>,
    children: Option<(Arc<Node>, Arc<Node>)>,
}

impl Node {
    fn join(left: Arc<Self>, right: Arc<Self>) -> Arc<Self> {
        Arc::new(Self {
            first: left.first,
            last: right.last,
            up_to: left.up_to.max(right.up_to),
            children: Some((left, right)),
        })
    }

    fn insert(self: &Arc<Self>, leaf: Arc<Self>) -> Arc<Self> {
        let split = self.first.common(self.last);
        let shared = self.first.common(leaf.first);
        if shared < split {
            // The new end diverges before this branch.
            return if leaf.first < self.first {
                Self::join(leaf, self.clone())
            } else {
                Self::join(self.clone(), leaf)
            };
        }
        let Some((left, right)) = &self.children else {
            return leaf;
        };
        if shared > split {
            Self::join(left.insert(leaf), right.clone())
        } else {
            Self::join(left.clone(), right.insert(leaf))
        }
    }

    /// The end being moved is always present. Drop its now unary branch too.
    fn remove(&self, end: End) -> Option<Arc<Self>> {
        let (left, right) = self.children.as_ref()?;
        Some(if end <= left.last {
            match left.remove(end) {
                Some(child) => Self::join(child, right.clone()),
                None => right.clone(),
            }
        } else {
            match right.remove(end) {
                Some(child) => Self::join(left.clone(), child),
                None => left.clone(),
            }
        })
    }

    /// Among all covering stretches, the first by running time wins.
    fn lost_after(&self, at: Time) -> Option<Time> {
        if self.first.ended >= at || self.up_to? < at {
            return None;
        }
        let Some((left, right)) = &self.children else {
            return Some(self.first.running);
        };
        match (left.lost_after(at), right.lost_after(at)) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }
}
