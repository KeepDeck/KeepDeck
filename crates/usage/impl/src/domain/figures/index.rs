//! Dense runs of sorted report data. The tree only indexes the last key of
//! each run. A reader can walk slices and a writer copies at most one run
//! and the tree paths to it. Removing the last item removes the run too.

use std::collections::BTreeMap;

use rpds::RedBlackTreeMapSync as Map;

const RUN: usize = 64;

#[derive(Clone, Debug)]
pub(crate) struct Blocks<K: Ord, V> {
    runs: Map<K, Vec<(K, V)>>,
    size: usize,
}

impl<K: Ord, V> Default for Blocks<K, V> {
    fn default() -> Self {
        Self {
            runs: Map::default(),
            size: 0,
        }
    }
}

impl<K: Ord + Clone, V: Clone + PartialEq> PartialEq for Blocks<K, V> {
    fn eq(&self, other: &Self) -> bool {
        self.size == other.size
            && self
                .runs
                .values()
                .flatten()
                .eq(other.runs.values().flatten())
    }
}

impl<K: Ord + Clone, V: Clone> Blocks<K, V> {
    /// Keys must be unique and in increasing order.
    pub(crate) fn sorted(items: Vec<(K, V)>) -> Self {
        if items.capacity() <= 2 * RUN && items.len() <= RUN {
            let mut blocks = Self {
                runs: Map::default(),
                size: items.len(),
            };
            blocks.put(items);
            blocks
        } else {
            Self::sorted_iter(items.into_iter())
        }
    }

    /// Keys must be unique and in increasing order.
    pub(super) fn sorted_iter(mut items: impl ExactSizeIterator<Item = (K, V)>) -> Self {
        let mut blocks = Self {
            runs: Map::default(),
            size: items.len(),
        };
        while items.len() != 0 {
            blocks.put(items.by_ref().take(RUN).collect());
        }
        blocks
    }

    fn put(&mut self, run: Vec<(K, V)>) {
        if let Some((high, _)) = run.last() {
            self.runs.insert_mut(high.clone(), run);
        }
    }

    pub(crate) fn size(&self) -> usize {
        self.size
    }

    pub(crate) fn first(&self) -> Option<&(K, V)> {
        self.runs.first()?.1.first()
    }

    pub(crate) fn last(&self) -> Option<&(K, V)> {
        self.runs.last()?.1.last()
    }

    pub(super) fn iter(&self) -> impl Iterator<Item = &(K, V)> {
        self.runs.values().flatten()
    }

    #[cfg(test)]
    pub(super) fn values(&self) -> impl Iterator<Item = &V> {
        self.iter().map(|(_, value)| value)
    }

    pub(super) fn since(&self, key: K) -> impl Iterator<Item = &(K, V)> {
        let mut from = Some(key.clone());
        self.runs.range(key..).flat_map(move |(_, run)| {
            let start = from
                .take()
                .map_or(0, |key| run.partition_point(|(k, _)| k < &key));
            &run[start..]
        })
    }

    pub(super) fn get(&self, key: &K) -> Option<&V> {
        let (_, run) = self.runs.range(key.clone()..).next()?;
        let i = run.binary_search_by(|(k, _)| k.cmp(key)).ok()?;
        Some(&run[i].1)
    }

    /// The last run also accepts appends. Leave space for growth before
    /// splitting so repeated changes near a boundary don't split every time.
    pub(super) fn set(&mut self, key: K, value: Option<V>) {
        let found = self
            .runs
            .range(key.clone()..)
            .next()
            .or_else(|| self.runs.last());
        let mut run = match found {
            Some((high, items)) => {
                let (high, items) = (high.clone(), items.clone());
                self.runs.remove_mut(&high);
                items
            }
            None => Vec::new(),
        };
        match (run.binary_search_by(|(k, _)| k.cmp(&key)), value) {
            (Ok(i), Some(value)) => run[i].1 = value,
            (Ok(i), None) => {
                run.remove(i);
                self.size -= 1;
            }
            (Err(i), Some(value)) => {
                run.insert(i, (key, value));
                self.size += 1;
            }
            (Err(_), None) => {}
        }
        if run.len() > 2 * RUN {
            self.put(run.split_off(RUN));
        }
        self.put(run);
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Change {
    Add,
    Remove,
}

/// Equal candidates can come from several buckets. Replacing one must
/// leave the others in place.
pub(crate) type Candidates<K, V> = Map<K, Blocks<V, usize>>;

pub(crate) fn candidates<K: Ord + Clone, V: Ord + Clone>(
    items: impl Iterator<Item = (K, V)>,
) -> Candidates<K, V> {
    candidates_by(items, |key| key)
}

pub(crate) fn candidates_by<K: Ord, G: Ord + Clone, V: Ord + Clone>(
    items: impl Iterator<Item = (K, V)>,
    mut group_key: impl FnMut(K) -> G,
) -> Candidates<G, V> {
    let mut groups = BTreeMap::<K, Vec<(V, usize)>>::new();
    for (group, value) in items {
        groups.entry(group).or_default().push((value, 1));
    }
    groups
        .into_iter()
        .map(|(key, mut values)| {
            values.sort_unstable_by(|a, b| a.0.cmp(&b.0));
            values.dedup_by(|next, kept| {
                if next.0 != kept.0 {
                    return false;
                }
                kept.1 += next.1;
                true
            });
            (group_key(key), Blocks::sorted(values))
        })
        .collect()
}

impl Change {
    pub(crate) fn apply<K: Ord + Clone, V: Ord + Clone>(
        self,
        groups: &mut Candidates<K, V>,
        key: K,
        value: V,
    ) {
        let Some(values) = groups.get_mut(&key) else {
            assert!(matches!(self, Self::Add), "group of a booked row");
            groups.insert_mut(key, Blocks::sorted(vec![(value, 1)]));
            return;
        };
        let count = values.get(&value).copied();
        let count = match self {
            Self::Add => count.unwrap_or(0) + 1,
            Self::Remove => count.expect("candidate of a booked row") - 1,
        };
        values.set(value, (count > 0).then_some(count));
        if values.size() == 0 {
            groups.remove_mut(&key);
        }
    }
}
