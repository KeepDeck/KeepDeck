//! A bounded tail of bucket changes. Each position has its own identity,
//! including position zero after a load. An entry remembers its predecessor's
//! identity alone, so even a reader far behind pins no intermediate snapshots.

use super::{Arc, BTreeSet, Map, Session, Slot};

const LIMIT: u64 = 256;

#[derive(Clone, Debug, Default)]
pub(crate) struct Recent {
    position: u64,
    identity: Arc<()>,
    slots: Map<u64, Change>,
}

#[derive(Clone, Debug)]
struct Change {
    before: Arc<()>,
    key: (Session, Slot),
}

impl Recent {
    pub(super) fn record(&mut self, session: &Session, slot: &Slot) {
        let before = std::mem::take(&mut self.identity);
        self.slots.insert_mut(
            self.position,
            Change {
                before,
                key: (session.clone(), slot.clone()),
            },
        );
        if self.position >= LIMIT {
            self.slots.remove_mut(&(self.position - LIMIT));
        }
        self.position += 1;
    }

    pub(super) fn since(&self, before: &Self) -> Option<Vec<(Session, Slot)>> {
        if Arc::ptr_eq(&self.identity, &before.identity) {
            return Some(Vec::new());
        }
        let first = self.slots.get(&before.position)?;
        if !Arc::ptr_eq(&first.before, &before.identity) {
            return None;
        }
        let keys: BTreeSet<_> = self
            .slots
            .range(before.position..)
            .map(|(_, change)| &change.key)
            .collect();
        Some(keys.into_iter().cloned().collect())
    }
}

#[test]
fn a_reader_can_skip_replacements_only_from_its_own_position() {
    use super::disk::session;

    let key = (
        session("s"),
        Slot {
            quarter: 0,
            model: "model".into(),
            mode: String::new(),
            tier: 0,
        },
    );
    let start = Recent::default();
    let mut branch = start.clone();
    branch.record(&key.0, &key.1);
    let mut current = start.clone();
    for _ in 0..LIMIT {
        current.record(&key.0, &key.1);
    }
    assert_eq!(current.since(&start), Some(vec![key.clone()]));
    assert_eq!(
        current.since(&branch),
        None,
        "a different write at the same position"
    );
    assert_eq!(current.since(&Recent::default()), None, "a new load");
    current.record(&key.0, &key.1);
    assert_eq!(
        current.since(&start),
        None,
        "the reader missed the first change"
    );
}
