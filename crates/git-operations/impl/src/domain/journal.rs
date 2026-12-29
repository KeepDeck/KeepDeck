//! Durable facts about one-use index plans. Observation after a restart
//! cannot establish who wrote an index and never starts another write.
use super::wire::GitIndexAction;
use keepdeck_fsm::{stay, to, Next};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

pub(crate) type Digest = [u8; 32];
const LIMIT: usize = 128;
// Milliseconds since the epoch, up to the last representable JS Date.
const LAST_DATE: u64 = 8_640_000_000_000_000;

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub(crate) struct Ledger(Vec<Record>);

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Record {
    pub(crate) id: String,
    pub(crate) at: u64,
    pub(crate) action: GitIndexAction,
    pub(crate) count: u32,
    pub(crate) lines: bool,
    checkout: Digest,
    context: Digest,
    original: Option<Digest>,
    phase: Phase,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
enum Phase {
    Started,
    Prepared(Digest),
    Finished(bool),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Comparison {
    Before,
    After,
    Diverged,
}

impl Record {
    pub(crate) fn outcome(&self) -> Option<bool> {
        match self.phase {
            Phase::Finished(applied) => Some(applied),
            _ => None,
        }
    }

    pub(crate) fn compare(&self, context: Digest, index: Option<Digest>) -> Comparison {
        if self.context != context {
            return Comparison::Diverged;
        }
        if self.original == index {
            return Comparison::Before;
        }
        match self.phase {
            Phase::Prepared(expected) if Some(expected) == index => Comparison::After,
            _ => Comparison::Diverged,
        }
    }
}

impl Ledger {
    pub(crate) fn valid(&self, valid_id: impl Fn(&str) -> bool) -> bool {
        let mut ids = BTreeSet::new();
        self.0.len() <= LIMIT
            && self
                .0
                .iter()
                .all(|r| valid_id(&r.id) && ids.insert(&r.id) && r.count > 0 && r.at <= LAST_DATE)
    }

    // Insertion order survives equal timestamps and wall-clock adjustments.
    pub(crate) fn latest(&self, checkout: Digest) -> Option<&Record> {
        let mut matching = self.0.iter().rev().filter(|r| r.checkout == checkout);
        // A later rejection cannot settle an earlier interrupted publication.
        matching
            .clone()
            .find(|r| r.outcome().is_none())
            .or_else(|| matching.next())
    }
}

pub(crate) enum Event<'a> {
    Begin {
        id: String,
        at: u64,
        checkout: Digest,
        action: GitIndexAction,
        count: u32,
        lines: bool,
        context: Digest,
        original: Option<Digest>,
    },
    Prepared(&'a str, Digest),
    Finished(&'a str, bool),
}

/// Only an accepted transition may be persisted. The caller must wait for
/// durable storage before allowing the corresponding operation to proceed.
pub(crate) fn update(ledger: &Ledger, event: Event<'_>) -> Next<Ledger, ()> {
    let mut next = ledger.clone();
    let records = &mut next.0;
    match event {
        Event::Begin {
            id,
            at,
            checkout,
            action,
            count,
            lines,
            context,
            original,
        } => {
            if count == 0 || at > LAST_DATE || records.iter().any(|r| r.id == id) {
                return stay();
            }
            if records.len() >= LIMIT {
                let Some(oldest) = records.iter().position(|r| r.outcome().is_some()) else {
                    return stay();
                };
                records.remove(oldest);
            }
            records.push(Record {
                id,
                at,
                checkout,
                action,
                count,
                lines,
                context,
                original,
                phase: Phase::Started,
            });
        }
        Event::Prepared(id, digest) => {
            let Some(r) = records.iter_mut().find(|r| r.id == id) else {
                return stay();
            };
            if !matches!(r.phase, Phase::Started) {
                return stay();
            }
            r.phase = Phase::Prepared(digest);
        }
        Event::Finished(id, applied) => {
            let Some(r) = records.iter_mut().find(|r| r.id == id) else {
                return stay();
            };
            if r.outcome().is_some() || (applied && !matches!(r.phase, Phase::Prepared(_))) {
                return stay();
            }
            r.phase = Phase::Finished(applied);
            if applied {
                // A later explicit publication supersedes interrupted plans
                // only in this checkout. A failed attempt supersedes none.
                let checkout = r.checkout;
                records.retain(|r| r.checkout != checkout || r.outcome().is_some());
            }
        }
    }
    to(next)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn begin(id: usize, checkout: u8) -> Event<'static> {
        Event::Begin {
            id: id.to_string(),
            at: 1,
            checkout: [checkout; 32],
            action: GitIndexAction::Stage,
            count: 1,
            lines: false,
            context: [3; 32],
            original: None,
        }
    }

    fn step(ledger: &Ledger, event: Event<'_>) -> Ledger {
        update(ledger, event).state.unwrap()
    }

    #[test]
    fn only_a_confirmed_publication_supersedes_an_interruption_in_the_same_checkout() {
        let ledger = step(&Ledger::default(), begin(1, 1));
        assert!(update(&ledger, begin(1, 2)).state.is_none());
        assert!(update(&ledger, Event::Finished("1", true)).state.is_none());
        let ledger = step(&ledger, Event::Prepared("1", [4; 32]));
        assert!(update(&ledger, Event::Prepared("1", [5; 32]))
            .state
            .is_none());
        let ledger = step(&step(&ledger, begin(2, 1)), Event::Finished("2", false));
        let unknown = ledger.latest([1; 32]).unwrap();
        assert_eq!(unknown.id, "1");
        assert_eq!(unknown.outcome(), None);
        assert_eq!(unknown.compare([3; 32], None), Comparison::Before);
        assert_eq!(unknown.compare([3; 32], Some([4; 32])), Comparison::After);
        assert_eq!(
            unknown.compare([9; 32], Some([4; 32])),
            Comparison::Diverged
        );
        assert_eq!(
            unknown.compare([3; 32], Some([5; 32])),
            Comparison::Diverged
        );

        let ledger = step(&ledger, begin(3, 2));
        let ledger = step(&step(&ledger, begin(4, 1)), Event::Prepared("4", [6; 32]));
        let ledger = step(&ledger, Event::Finished("4", true));
        assert_eq!(ledger.latest([1; 32]).unwrap().outcome(), Some(true));
        assert_eq!(ledger.latest([2; 32]).unwrap().id, "3");
        assert!(update(&ledger, Event::Finished("4", false)).state.is_none());
        assert!(!ledger.0.iter().any(|r| r.id == "1"));
    }

    #[test]
    fn at_capacity_only_completed_entries_can_be_reclaimed() {
        let mut ledger = Ledger::default();
        for n in 0..LIMIT {
            ledger = step(&ledger, begin(n, n as u8));
        }
        assert!(update(&ledger, begin(LIMIT, 0)).state.is_none());
        let ledger = step(&ledger, Event::Finished("1", false));
        let ledger = step(&ledger, begin(LIMIT, 0));
        assert_eq!(ledger.0.len(), LIMIT);
        assert_eq!(ledger.0[0].id, "0");
        assert!(ledger.latest([1; 32]).is_none());
        let mut invalid = ledger;
        invalid.0[0].at = LAST_DATE + 1;
        assert!(!invalid.valid(|_| true));
    }
}
