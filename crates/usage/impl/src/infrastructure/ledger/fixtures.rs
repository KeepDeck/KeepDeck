//! What the tests of the store and of its handler share: a store file that
//! holds one session, and batches for it.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use super::schema;
use super::store::Store;
use crate::domain::booking::{decide, Batch, Needs};
use crate::domain::bucket::{Bucket, Slot};
use crate::domain::catalogue::SeedHistory;
use crate::domain::ledger::{Booking, Contents, CountSum, Mark, Session, Write};
use crate::domain::model::{CallTokens, Place, Tally, UsageCall};

/// When the session was first seen, later than the store was made by any
/// clock.
pub const MADE: f64 = 4_000_000_000_000.0;
pub const AT: f64 = MADE + 600_000.0;

pub fn session() -> Session {
    Session { agent: "claude".into(), id: "s".into() }
}

pub fn call(id: &str, at: f64, output: f64) -> UsageCall {
    let tokens = CallTokens { output, ..CallTokens::default() };
    UsageCall { id: id.into(), at, provider: "anthropic".into(), model: "opus".into(), mode: None, tokens, tally: None }
}

pub fn total(at: f64, output: f64) -> UsageCall {
    UsageCall { tally: Some(Tally { began: MADE, ..Tally::default() }), ..call("total", at, output) }
}

pub fn batch(calls: Vec<UsageCall>) -> Batch {
    let place = Place {
        workspace_id: "ws".into(),
        workspace_name: "Workspace".into(),
        workspace_cwd: "/w".into(),
        pane_id: "pane-1".into(),
        pane_name: "claude".into(),
        worktree: None,
        team: None,
    };
    Batch { agent: "claude".into(), session: "s".into(), place, captured_at: AT + 1.0, calls }
}

pub fn no_prices() -> SeedHistory {
    SeedHistory { rows: Vec::new(), until: 0.0 }
}

pub fn path_in(dir: &tempfile::TempDir) -> PathBuf {
    dir.path().join("usage.sqlite")
}

pub fn open(path: &Path) -> Store {
    let (store, limited) = schema::prepare(path, &no_prices(), 1, MADE).unwrap();
    assert_eq!(limited, None);
    store
}

/// A new store with the session in it.
pub fn seen(path: &Path) -> Store {
    seen_at(path, MADE)
}

/// The same, the session first seen at `at`.
pub fn seen_at(path: &Path, at: f64) -> Store {
    let mut store = open(path);
    let (mark, _) = store.load().unwrap();
    store.write(mark, &Write::Seen(BTreeMap::from([(session(), at)])), CountSum::Set(0)).unwrap().unwrap();
    store
}

/// The batch as the machine would have it written on what the store holds.
pub fn decided(store: &Store, batch: &Batch) -> (Mark, Write, CountSum) {
    let (mark, contents) = store.load().unwrap();
    let contents = contents.checked();
    let held = contents.held(&session()).unwrap();
    let facts = store.facts(&session(), &Needs::of(batch, &held)).unwrap();
    let changes = decide(batch, &held, &facts, &contents.journal);
    let mut buckets: BTreeMap<Slot, Bucket> = BTreeMap::new();
    for entry in &changes.entries {
        let slot = Slot::of(entry);
        let bucket = Bucket::with(buckets.get(&slot).or_else(|| held.buckets.get(&slot)), entry, &batch.place);
        buckets.insert(slot, bucket);
    }
    let booked: i64 = held.buckets.values().map(|bucket| bucket.count).sum();
    let count_sum = CountSum::Set(booked + changes.entries.len() as i64);
    let booking = Booking { session: session(), place: batch.place.clone(), captured_at: batch.captured_at, changes, buckets };
    (mark, Write::Book(Box::new(booking)), count_sum)
}

pub fn book(store: &mut Store, calls: Vec<UsageCall>) {
    let (mark, write, sum) = decided(store, &batch(calls));
    store.write(mark, &write, sum).unwrap().unwrap();
}

/// Output tokens booked in all.
pub fn output(contents: &Contents) -> f64 {
    contents.sessions.values().flat_map(|spent| spent.buckets.values()).filter_map(|bucket| bucket.tokens.output).sum()
}
