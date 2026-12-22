//! What a batch reads for the accounts of its running totals.

use super::*;
use crate::domain::ledger::Write;

const SECOND: f64 = 1_000.0;

/// How many of the session's calls are read to decide the batch.
fn read_for(store: &Store, calls: Vec<UsageCall>) -> usize {
    let contents = store.load().unwrap().1.checked();
    let held = contents.held(&session()).unwrap();
    store.facts(&session(), &Needs::of(&batch(calls), &held)).unwrap().session_calls.len()
}

fn empty_amounts(store: &mut Store) {
    let (mark, contents) = store.load().unwrap();
    let booked = contents.sessions.values().flat_map(|spent| spent.buckets.values()).map(|bucket| bucket.count).sum();
    store.write(mark, &Write::Recount, CountSum::Set(booked)).unwrap().unwrap();
}

/// A session can hold tens of thousands of calls, and a batch comes every
/// few seconds. Also an account that waits is asked at every one of them.
#[test]
fn amounts_are_read_whole_only_when_needed() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = seen(&path_in(&dir));
    let calls = (1..=20).map(|n| call(&format!("call {n}"), MADE + f64::from(n) * SECOND, 5.0));
    book(&mut store, calls.collect());
    book(&mut store, vec![total(MADE + 30.0 * SECOND, 130.0)]);
    let next = |n: f64| vec![call(&format!("next {n}"), MADE + n * SECOND, 5.0)];
    book(&mut store, next(40.0));
    assert_eq!(read_for(&store, next(41.0)), 0, "a call needs none");
    assert_eq!(read_for(&store, vec![total(MADE + 50.0 * SECOND, 140.0)]), 1, "a total those behind the last one");
    empty_amounts(&mut store);
    assert_eq!(read_for(&store, next(41.0)), 21, "and amounts worked out anew all of them");

    // Its date is a call's from now on.
    let behind = vec![call("mover", MADE + 60.0 * SECOND, 5.0), total(MADE + 50.0 * SECOND, 140.0)];
    book(&mut store, behind);
    empty_amounts(&mut store);
    for n in 0..20 {
        let n = 70.0 + f64::from(n);
        assert_eq!(read_for(&store, next(n)), 0, "it waits");
        assert_eq!(read_for(&store, vec![total(MADE + 30.0 * SECOND, 130.0)]), 0, "an old total ends no waiting");
        book(&mut store, next(n));
    }
    assert_eq!(read_for(&store, vec![total(MADE + 100.0 * SECOND, 300.0)]), 42, "what ends the waiting needs all");
}
