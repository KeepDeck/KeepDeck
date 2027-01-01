//! Reuse the part of the climb that no changed row can have affected.

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use keepdeck_calendar::Zone;

use super::{Ladder, Measured, Row, SoFar, Tier, Tokens, LADDERS};
use crate::domain::bucket::{Bucket, Slot};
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
        let mut history = History::default();
        let measured = Arc::new(history.rebuild(contents, zone));
        Self {
            contents: contents.clone(),
            zone: zone.clone(),
            history,
            measured,
        }
    }

    pub fn update(&mut self, contents: &Contents, zone: &Zone) {
        let same_prices_and_zone =
            Arc::ptr_eq(&self.contents.journal, &contents.journal) && *zone == self.zone;
        match contents.changes_since(&self.contents) {
            Some(changes) if same_prices_and_zone => {
                if !changes.is_empty() {
                    self.measured =
                        Arc::new(self.history.update(&self.contents, contents, zone, changes));
                }
            }
            _ => {
                self.measured = Arc::new(self.history.rebuild(contents, zone));
                self.zone = zone.clone();
            }
        }
        self.contents = contents.clone();
    }
}

/// The old stable sort took rows in (session, slot) order. Preserve even
/// sub-millisecond differences in their times.
struct Position<S, K> {
    at: f64,
    session: S,
    slot: K,
}

impl<S: Ord, K: Ord> Ord for Position<S, K> {
    fn cmp(&self, other: &Self) -> Ordering {
        self.at
            .total_cmp(&other.at)
            .then_with(|| self.session.cmp(&other.session))
            .then_with(|| self.slot.cmp(&other.slot))
    }
}

impl<S: Ord, K: Ord> PartialOrd for Position<S, K> {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl<S: Ord, K: Ord> PartialEq for Position<S, K> {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other).is_eq()
    }
}

impl<S: Ord, K: Ord> Eq for Position<S, K> {}

type HeldPosition = Position<Arc<Session>, Slot>;
type BorrowedPosition<'a> = Position<&'a Arc<Session>, &'a Slot>;

impl HeldPosition {
    fn borrowed(&self) -> BorrowedPosition<'_> {
        Position {
            at: self.at,
            session: &self.session,
            slot: &self.slot,
        }
    }

    fn bucket<'a>(&self, contents: &'a Contents) -> &'a Bucket {
        let spent = contents
            .sessions
            .get(self.session.as_ref())
            .expect("indexed session");
        spent.buckets.get(&self.slot).expect("indexed bucket")
    }
}

impl BorrowedPosition<'_> {
    fn owned(&self) -> HeldPosition {
        Position {
            at: self.at,
            session: self.session.clone(),
            slot: self.slot.clone(),
        }
    }
}

struct Checkpoint {
    through: HeldPosition,
    so_far: SoFar,
}

#[derive(Default)]
struct History {
    /// Only the positions after the checkpoint, or all of them before there
    /// are enough rows to make one.
    tail: BTreeSet<HeldPosition>,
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
    fn rebuild(&mut self, contents: &Contents, zone: &Zone) -> Measured {
        *self = Self::default();
        let sessions: Vec<_> = contents
            .sessions
            .iter()
            .map(|(session, spent)| (Arc::new(session.clone()), &spent.buckets))
            .collect();
        let mut rows = Vec::with_capacity(sessions.iter().map(|(_, buckets)| buckets.size()).sum());
        for (session, buckets) in &sessions {
            for (slot, bucket) in *buckets {
                let position = Position {
                    at: bucket.last_at,
                    session,
                    slot,
                };
                if !self.models.contains_key(&slot.model) {
                    self.identify_one(&position, &contents.journal);
                }
                rows.push((position, bucket));
            }
        }
        // Each (session, slot) identifies one row, including at a tied instant.
        rows.sort_unstable_by(|(left, _), (right, _)| left.cmp(right));

        let tiers = LADDERS.each_ref().map(Ladder::tiers);
        let mut so_far = SoFar::default();
        let prefix = if rows.len() > 2 * TAIL {
            rows.len() - TAIL
        } else {
            0
        };
        let (prefix, tail) = rows.split_at(prefix);
        for (position, bucket) in prefix {
            self.add(
                &mut so_far,
                position,
                bucket,
                &contents.journal,
                zone,
                &tiers,
            );
        }
        if let Some((through, _)) = prefix.last() {
            self.checkpoint = Some(Checkpoint {
                through: through.owned(),
                so_far: so_far.clone(),
            });
        }
        for (position, bucket) in tail {
            self.add(
                &mut so_far,
                position,
                bucket,
                &contents.journal,
                zone,
                &tiers,
            );
            self.tail.insert(position.owned());
        }
        so_far.measured()
    }

    /// Whether a different first slot changed a name's identity.
    fn identify_one(&mut self, row: &BorrowedPosition<'_>, journal: &Journal) -> bool {
        let first = self.models.get(&row.slot.model);
        if first.is_some_and(|first| (&first.session, &first.slot) <= (row.session, row.slot)) {
            return false;
        }
        let key = models::key(&row.slot.model, row.slot.start(), journal).map(Arc::new);
        let changed = first.is_some_and(|first| first.key != key);
        let model = Model {
            session: row.session.clone(),
            slot: row.slot.clone(),
            key,
        };
        self.models.insert(row.slot.model.clone(), model);
        changed
    }

    fn update(
        &mut self,
        before: &Contents,
        contents: &Contents,
        zone: &Zone,
        changes: Vec<(Session, Slot)>,
    ) -> Measured {
        if self.revise(before, contents, changes) {
            self.measure_tail(contents, zone)
        } else {
            self.rebuild(contents, zone)
        }
    }

    /// Whether the changed rows can be accounted for from the checkpoint.
    fn revise(
        &mut self,
        before: &Contents,
        contents: &Contents,
        changes: Vec<(Session, Slot)>,
    ) -> bool {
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
                    session: &session,
                    slot: &slot,
                })
            };
            let old = position(before);
            let new = position(contents);
            // Either end of a move can invalidate the saved prefix. A
            // replacement at the very same time can change its totals too.
            if let Some(saved) = &self.checkpoint {
                let through = saved.through.borrowed();
                if old.iter().chain(&new).any(|p| p <= &through) {
                    return false;
                }
            }
            if old == new {
                continue;
            }
            if let Some(old) = old {
                self.tail.remove(&old.owned());
            }
            if let Some(new) = new {
                if self.identify_one(&new, &contents.journal) && self.checkpoint.is_some() {
                    return false;
                }
                self.tail.insert(new.owned());
            } else {
                // A removal can make another slot the first for this name.
                return false;
            }
        }
        true
    }

    fn measure_tail(&mut self, contents: &Contents, zone: &Zone) -> Measured {
        let tiers = LADDERS.each_ref().map(Ladder::tiers);
        let mut so_far = if self.tail.len() > 2 * TAIL {
            let mut prefix = self
                .checkpoint
                .take()
                .map_or_else(SoFar::default, |saved| saved.so_far);
            let mut through;
            loop {
                through = self.tail.pop_first().expect("tail to advance");
                self.add(
                    &mut prefix,
                    &through.borrowed(),
                    through.bucket(contents),
                    &contents.journal,
                    zone,
                    &tiers,
                );
                if self.tail.len() == TAIL {
                    break;
                }
            }
            self.checkpoint = Some(Checkpoint {
                through,
                so_far: prefix.clone(),
            });
            prefix
        } else {
            self.checkpoint
                .as_ref()
                .map_or_else(SoFar::default, |saved| saved.so_far.clone())
        };
        for position in &self.tail {
            self.add(
                &mut so_far,
                &position.borrowed(),
                position.bucket(contents),
                &contents.journal,
                zone,
                &tiers,
            );
        }
        so_far.measured()
    }

    fn add(
        &self,
        so_far: &mut SoFar,
        position: &BorrowedPosition<'_>,
        bucket: &Bucket,
        journal: &Journal,
        zone: &Zone,
        tiers: &[Vec<Tier>; LADDERS.len()],
    ) {
        let Position { session, slot, at } = position;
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
            cost: journal.price(usage).cost_usd,
        };
        so_far.add(&row, zone, tiers);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::awards::catalogue::Metric;
    use crate::domain::bucket::BUCKET_MS;
    use crate::domain::ledger::disk::{call, Disk, MADE, MINUTE};

    #[test]
    fn a_tied_record_advancing_the_tail_and_a_correction_match_a_fresh_climb() {
        let zone = Zone::named("UTC").unwrap();
        let mut disk = Disk::default();
        let at = |i| MADE + MINUTE + f64::from(i) * BUCKET_MS;
        let last = 2 * TAIL as i32;
        let calls = (0..=last)
            .map(|i| call(&format!("row{i}"), at(i), 100_000.0))
            .collect();
        disk.book("s", at(last), calls);
        let before = disk.contents();
        let mut history = History::default();
        history.rebuild(&before, &zone);
        assert_eq!(history.tail.len(), TAIL);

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
        let measured = history.update(&before, &after, &zone, vec![first(&disk, "a")]);
        assert_eq!(measured, *Measurement::new(&after, &zone).measured);
        let record = measured
            .standings
            .iter()
            .find(|s| s.metric == Metric::SessionTokens)
            .unwrap();
        assert_eq!(record.cache_reads, Some(100_000.0));

        let new_last = last + TAIL as i32;
        let calls = (last + 1..=new_last)
            .map(|i| call(&format!("row{i}"), at(i), 100_000.0))
            .collect();
        disk.book("s", at(new_last), calls);
        let extended = disk.contents();
        let added = disk
            .buckets
            .keys()
            .filter(|(session, slot)| {
                !after
                    .sessions
                    .get(session)
                    .unwrap()
                    .buckets
                    .contains_key(slot)
            })
            .cloned()
            .collect();
        assert_eq!(
            history.update(&after, &extended, &zone, added),
            *Measurement::new(&extended, &zone).measured
        );
        assert_eq!(history.checkpoint.as_ref().unwrap().through.at, at(last));
        assert_eq!(history.tail.len(), TAIL);

        // The time of the first row stays put, but a threshold now falls earlier.
        disk.book("s", at(new_last), vec![call("early", at(0), 1_000_000.0)]);
        let corrected = disk.contents();
        assert_eq!(
            history.update(&extended, &corrected, &zone, vec![first(&disk, "s")]),
            *Measurement::new(&corrected, &zone).measured
        );
    }
}
