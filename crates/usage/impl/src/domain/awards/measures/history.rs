//! Reuse the part of the climb that no changed row can have affected.

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Bound::{Excluded, Unbounded};
use std::sync::Arc;

use keepdeck_calendar::Zone;

use super::{Ladder, Measured, Row, SoFar, Tokens, LADDERS};
use crate::domain::bucket::Slot;
use crate::domain::ledger::{Contents, Session};
use crate::domain::models;
use crate::domain::pricing::{Journal, Usage};

/// Leave room for replacements among the last few quarter hours. Advance
/// the checkpoint when more than twice this many rows follow it.
const TAIL: usize = 32;

/// Owned by one reader. Only the last contents are needed, even if it missed
/// several publications. In particular this keeps no reports alive.
pub struct Measurement {
    contents: Contents,
    zone: Zone,
    history: History,
    pub measured: Arc<Measured>,
}

impl Measurement {
    pub fn new(contents: &Contents, zone: &Zone) -> Self {
        let mut history = History::of(contents);
        let measured = Arc::new(history.measure(contents, zone));
        Self {
            contents: contents.clone(),
            zone: zone.clone(),
            history,
            measured,
        }
    }

    pub fn update(&mut self, contents: &Contents, zone: &Zone) {
        let Some(changes) = contents.changes_since(&self.contents) else {
            *self = Self::new(contents, zone);
            return;
        };
        let reprice = !Arc::ptr_eq(&self.contents.journal, &contents.journal);
        if !changes.is_empty() || reprice || *zone != self.zone {
            self.history.revise(&self.contents, contents, changes);
            if reprice {
                for model in self.history.models.values_mut() {
                    model.key =
                        models::key(&model.slot.model, model.slot.start(), &contents.journal)
                            .map(Arc::new);
                }
            }
            if reprice || *zone != self.zone {
                self.history.checkpoint = None;
            }
            self.measured = Arc::new(self.history.measure(contents, zone));
            self.zone = zone.clone();
        }
        self.contents = contents.clone();
    }
}

/// The old stable sort took rows in (session, slot) order. Preserve even
/// sub-millisecond differences in their times.
#[derive(Clone)]
struct Position {
    at: f64,
    session: Arc<Session>,
    slot: Slot,
}

impl Ord for Position {
    fn cmp(&self, other: &Self) -> Ordering {
        self.at
            .total_cmp(&other.at)
            .then_with(|| self.session.cmp(&other.session))
            .then_with(|| self.slot.cmp(&other.slot))
    }
}

impl PartialOrd for Position {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl PartialEq for Position {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other).is_eq()
    }
}

impl Eq for Position {}

struct Checkpoint {
    through: Position,
    count: usize,
    so_far: SoFar,
}

#[derive(Default)]
struct History {
    order: BTreeSet<Position>,
    models: BTreeMap<String, Model>,
    checkpoint: Option<Checkpoint>,
}

/// Resolve each booked name once, at its first (session, slot) just as
/// when walking the ledger before sorting by time.
struct Model {
    session: Arc<Session>,
    slot: Slot,
    key: Option<Arc<models::Key>>,
}

impl History {
    fn of(contents: &Contents) -> Self {
        let mut history = Self::default();
        for (session, spent) in &contents.sessions {
            let session = Arc::new(session.clone());
            for (slot, bucket) in &spent.buckets {
                let position = Position {
                    at: bucket.last_at,
                    session: session.clone(),
                    slot: slot.clone(),
                };
                history.identify_one(&position, &contents.journal);
                history.order.insert(position);
            }
        }
        history
    }

    fn identify_one(&mut self, row: &Position, journal: &Journal) {
        let first = self.models.get(&row.slot.model);
        if first.is_some_and(|first| (&first.session, &first.slot) <= (&row.session, &row.slot)) {
            return;
        }
        let key = models::key(&row.slot.model, row.slot.start(), journal).map(Arc::new);
        if first.is_some_and(|first| first.key != key) {
            self.checkpoint = None;
        }
        let model = Model {
            session: row.session.clone(),
            slot: row.slot.clone(),
            key,
        };
        self.models.insert(row.slot.model.clone(), model);
    }

    fn revise(&mut self, before: &Contents, contents: &Contents, changes: Vec<(Session, Slot)>) {
        for (session, slot) in changes {
            let session = Arc::new(session);
            let position = |ledger: &Contents| {
                let at = ledger
                    .sessions
                    .get(session.as_ref())?
                    .buckets
                    .get(&slot)?
                    .last_at;
                Some(Position {
                    at,
                    session: session.clone(),
                    slot: slot.clone(),
                })
            };
            let old = position(before);
            let new = position(contents);
            // Either end of a move can invalidate the saved prefix. A
            // replacement at the very same time can change its totals too.
            if let Some(saved) = &self.checkpoint {
                if old.iter().chain(&new).any(|p| p <= &saved.through) {
                    self.checkpoint = None;
                }
            }
            if old == new {
                continue;
            }
            if let Some(old) = old {
                self.order.remove(&old);
            }
            if let Some(new) = new {
                self.identify_one(&new, &contents.journal);
                self.order.insert(new);
            } else {
                // A removal can make another slot the first for this name.
                *self = Self::of(contents);
                return;
            }
        }
    }

    fn measure(&mut self, contents: &Contents, zone: &Zone) -> Measured {
        let tiers = LADDERS.each_ref().map(Ladder::tiers);
        let saved = self.checkpoint.as_ref();
        let count = saved.map_or(0, |s| s.count);
        let mut so_far = saved.map_or_else(SoFar::default, |s| s.so_far.clone());
        let start = saved.map_or(Unbounded, |s| Excluded(&s.through));
        let advance = self.order.len() - count > 2 * TAIL;
        for (index, position) in self.order.range((start, Unbounded)).enumerate() {
            let Position { session, slot, at } = position;
            let spent = contents
                .sessions
                .get(session.as_ref())
                .expect("indexed session");
            let bucket = spent.buckets.get(slot).expect("indexed bucket");
            let usage = Usage {
                model: &slot.model,
                mode: &slot.mode,
                tier: slot.tier,
                at: slot.start(),
                tokens: &bucket.tokens,
            };
            let row = Row {
                first_at: bucket.first_at,
                at: *at,
                session,
                model: self.models[&slot.model].key.as_ref(),
                workspace: &bucket.place.workspace_id,
                tokens: Tokens::of(&bucket.tokens),
                output: bucket.tokens.output.unwrap_or(0.0),
                calls: bucket.calls,
                cost: contents.journal.price(usage).cost_usd,
            };
            so_far.add(&row, zone, &tiers);
            let consumed = count + index + 1;
            if advance && self.order.len() - consumed == TAIL {
                self.checkpoint = Some(Checkpoint {
                    through: position.clone(),
                    count: consumed,
                    so_far: so_far.clone(),
                });
            }
        }
        so_far.measured()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::awards::catalogue::Metric;
    use crate::domain::bucket::BUCKET_MS;
    use crate::domain::ledger::disk::{call, Disk, MADE, MINUTE};

    #[test]
    fn a_tied_record_in_the_tail_and_a_correction_before_it_match_a_fresh_climb() {
        let zone = Zone::named("UTC").unwrap();
        let mut disk = Disk::default();
        let at = |i| MADE + MINUTE + f64::from(i) * BUCKET_MS;
        let last = 2 * TAIL as i32;
        let calls = (0..=last)
            .map(|i| call(&format!("row{i}"), at(i), 100_000.0))
            .collect();
        disk.book("s", at(last), calls);
        let before = disk.contents();
        let mut history = History::of(&before);
        history.measure(&before, &zone);

        // At the same instant, "a" reaches the record before "s". Its
        // cache reads distinguish the two otherwise equal totals.
        let mut tied = call("tie", at(last), f64::from(last) * 100_000.0);
        tied.tokens.cache_read = 100_000.0;
        disk.book("a", at(last), vec![tied]);
        let after = disk.contents();
        let first = |disk: &Disk, id: &str| {
            disk.buckets
                .keys()
                .find(|(s, _)| s.id == id)
                .unwrap()
                .clone()
        };
        history.revise(&before, &after, vec![first(&disk, "a")]);
        let measured = history.measure(&after, &zone);
        assert_eq!(measured, *Measurement::new(&after, &zone).measured);
        let record = measured
            .standings
            .iter()
            .find(|s| s.metric == Metric::SessionTokens)
            .unwrap();
        assert_eq!(record.cache_reads, Some(100_000.0));

        // The time of the first row stays put, but a threshold now falls earlier.
        disk.book("s", at(last), vec![call("early", at(0), 1_000_000.0)]);
        let corrected = disk.contents();
        history.revise(&after, &corrected, vec![first(&disk, "s")]);
        assert_eq!(
            history.measure(&corrected, &zone),
            *Measurement::new(&corrected, &zone).measured
        );
    }
}
