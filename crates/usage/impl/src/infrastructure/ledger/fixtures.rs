//! What the tests of the store and of its handler share: a store file that
//! holds one session, and batches for it.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::schema;
use super::store::Store;
use crate::domain::booking::{decide, Batch, Needs, Since};
use crate::domain::bucket::{Bucket, Slot};
use crate::domain::catalogue::SeedHistory;
use crate::domain::ledger::{Booking, Contents, Mark, Session, Write};
use crate::domain::model::{CallTokens, Place, Tally, UsageCall};

/// When the store was made and the session first seen.
pub const MADE: f64 = 1_800_000_000_000.0;
pub const AT: f64 = MADE + 600_000.0;

pub fn session() -> Session {
    Session { agent: "claude".into(), id: "s".into() }
}

pub fn call(id: &str, at: f64, output: f64) -> UsageCall {
    let tokens = CallTokens { output, ..CallTokens::default() };
    UsageCall { id: id.into(), at, provider: "anthropic".into(), model: "opus".into(), mode: None, tokens, tally: None }
}

pub fn total(at: f64, output: f64) -> UsageCall {
    UsageCall { tally: Some(Tally { began: MADE }), ..call("total", at, output) }
}

pub fn batch(calls: Vec<UsageCall>) -> Arc<Batch> {
    let place = Place {
        workspace_id: "ws".into(),
        workspace_name: "Workspace".into(),
        workspace_cwd: "/w".into(),
        pane_id: "pane-1".into(),
        pane_name: "claude".into(),
        worktree: None,
        team: None,
    };
    Arc::new(Batch { agent: "claude".into(), session: "s".into(), place, captured_at: AT + 1.0, calls })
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
    let mut store = open(path);
    let (mark, _) = store.load().unwrap();
    store.write(mark, &Write::Seen(BTreeMap::from([(session(), MADE)])), Some(0)).unwrap().unwrap();
    store
}

/// The batch as the machine would have it written on what the store holds.
pub fn decided(store: &Store, batch: &Batch) -> (Mark, Write, i64) {
    let (mark, contents) = store.load().unwrap();
    let facts = store.facts(&session(), &Needs::of(batch)).unwrap();
    let spent = &contents.sessions[&session()];
    let since = Since { first_seen: spent.first_seen, totals: contents.totals_since };
    let changes = decide(batch, since, &facts, &contents.journal);
    let mut buckets: BTreeMap<Slot, Bucket> = BTreeMap::new();
    for entry in &changes.entries {
        let slot = Slot::of(entry);
        let bucket = Bucket::with(buckets.get(&slot).or_else(|| spent.buckets.get(&slot)), entry, &batch.place);
        buckets.insert(slot, bucket);
    }
    let booked: i64 = spent.buckets.values().map(|bucket| bucket.count).sum();
    let count_sum = booked + changes.entries.len() as i64;
    let booking = Booking { session: session(), place: batch.place.clone(), captured_at: batch.captured_at, changes, buckets };
    (mark, Write::Book(Box::new(booking)), count_sum)
}

pub fn book(store: &mut Store, calls: Vec<UsageCall>) {
    let (mark, write, sum) = decided(store, &batch(calls));
    store.write(mark, &write, Some(sum)).unwrap().unwrap();
}

/// Output tokens booked in all.
pub fn output(contents: &Contents) -> f64 {
    contents.sessions.values().flat_map(|spent| spent.buckets.values()).filter_map(|bucket| bucket.tokens.output).sum()
}
