//! Which counts belong to a session, and which of its accounts a batch asks about.

use rpds::{RedBlackTreeMapSync, RedBlackTreeSetSync};

use super::{may_count_from_zero, Account, Held, Key};

/// Exact time in numeric order. Both zeros name the same time. A NaN cannot
/// qualify as a start or match any count.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(super) struct Time {
    pub(super) bits: u64,
}

impl Time {
    pub(super) fn of(value: f64) -> Self {
        let bits = if value == 0.0 { 0 } else { value.to_bits() };
        let sign = 1 << 63;
        Self {
            bits: if bits & sign == 0 { bits ^ sign } else { !bits },
        }
    }
}

/// Number of accounts eligible to count from zero, across all agents or
/// within one session. Several models can report the same count.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Starts {
    counts: RedBlackTreeMapSync<Time, usize>,
}

impl Starts {
    fn count(&self, at: Time) -> usize {
        self.counts.get(&at).copied().unwrap_or_default()
    }

    fn replace(&mut self, old: Option<Time>, new: Option<Time>) {
        if let Some(at) = old {
            let left = self.count(at) - 1;
            if left == 0 {
                self.counts.remove_mut(&at);
            } else {
                self.counts.insert_mut(at, left);
            }
        }
        if let Some(at) = new {
            self.counts.insert_mut(at, self.count(at) + 1);
        }
    }
}

type Groups<T> = RedBlackTreeMapSync<T, RedBlackTreeSetSync<Key>>;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct AccountIndex {
    starts: Starts,
    models: Groups<String>,
    /// A total can show a loss for other models of this count, but only
    /// accounts with amounts can have anything to subtract.
    ready: Groups<Time>,
}

impl AccountIndex {
    /// Apply the same replacement to both indexes as to the session's accounts.
    pub fn update(
        &mut self,
        starts: &mut Starts,
        first_seen: f64,
        key: Key,
        old: Option<&Account>,
        new: Option<&Account>,
    ) {
        let eligible = |account: &Account| {
            may_count_from_zero(account.began, first_seen).then(|| Time::of(account.began))
        };
        let (was, now) = (old.and_then(eligible), new.and_then(eligible));
        if was != now {
            starts.replace(was, now);
            self.starts.replace(was, now);
        }
        let ready = |account: &Account| {
            (account.amounts.is_some() && !account.began.is_nan()).then(|| Time::of(account.began))
        };
        regroup(
            &mut self.ready,
            key,
            old.and_then(ready).as_ref(),
            new.and_then(ready).as_ref(),
        );
        regroup(
            &mut self.models,
            key,
            old.and_then(|a| a.model.as_ref()),
            new.and_then(|a| a.model.as_ref()),
        );
    }

    pub(crate) fn of_model(&self, model: &str) -> impl Iterator<Item = &Key> {
        self.models
            .get(model)
            .into_iter()
            .flat_map(|keys| keys.iter())
    }

    pub(super) fn of_count(&self, at: Time) -> impl Iterator<Item = &Key> {
        self.ready.get(&at).into_iter().flat_map(|keys| keys.iter())
    }
}

fn regroup<T: Ord + Clone>(groups: &mut Groups<T>, key: Key, old: Option<&T>, new: Option<&T>) {
    if old == new {
        return;
    }
    if let Some(group) = old {
        if let Some(keys) = groups.get_mut(group) {
            keys.remove_mut(&key);
            if keys.is_empty() {
                groups.remove_mut(group);
            }
        }
    }
    if let Some(group) = new {
        if let Some(keys) = groups.get_mut(group) {
            keys.insert_mut(key);
        } else {
            groups.insert_mut(group.clone(), [key].into_iter().collect());
        }
    }
}

impl Held<'_> {
    /// A fork inherits its source's count even when the fork is young.
    pub(super) fn elsewhere(&self, began: f64) -> bool {
        let at = Time::of(began);
        self.starts.count(at) > self.index.starts.count(at)
    }
}
