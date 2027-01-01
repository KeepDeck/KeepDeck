//! Candidate values for a group's first or last use. Equal candidates can
//! come from several buckets. Replacing one must leave the others in place.

use rpds::RedBlackTreeMapSync as Map;

#[derive(Clone, Copy)]
pub(crate) enum Change {
    Add,
    Remove,
}

pub(crate) type Candidates<K, V> = Map<K, Map<V, usize>>;

impl Change {
    pub(crate) fn apply<K: Ord + Clone, V: Ord + Clone>(
        self,
        groups: &mut Candidates<K, V>,
        key: K,
        value: V,
    ) {
        match self {
            Self::Add => {
                let Some(values) = groups.get_mut(&key) else {
                    groups.insert_mut(key, Map::default().insert(value, 1));
                    return;
                };
                if let Some(count) = values.get_mut(&value) {
                    *count += 1;
                } else {
                    values.insert_mut(value, 1);
                }
            }
            Self::Remove => {
                let values = groups.get_mut(&key).expect("group of a booked row");
                let count = values.get_mut(&value).expect("candidate of a booked row");
                *count -= 1;
                if *count == 0 {
                    values.remove_mut(&value);
                    if values.is_empty() {
                        groups.remove_mut(&key);
                    }
                }
            }
        }
    }
}
