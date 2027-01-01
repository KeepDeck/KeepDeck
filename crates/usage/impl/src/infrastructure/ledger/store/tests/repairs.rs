//! Decisions on double counts, and the calls they go by, in a real file.

use super::*;
use crate::domain::model::TokenCounts;

fn output_of(output: f64) -> TokenCounts {
    TokenCounts { output: Some(output), ..TokenCounts::default() }
}

/// A store of 130 in one bucket, and 30 of them decided on.
fn a_decision(dir: &tempfile::TempDir, decision: Decision, leaves: f64) -> (Store, Correcting) {
    let mut store = seen(&path_in(dir));
    book(&mut store, vec![call("a", AT, 100.0), total(AT, 130.0)]);
    let contents = store.load().unwrap().1;
    let slot = contents.sessions[&session()].buckets.keys().next().unwrap().clone();
    let line = Line { model: slot.model.clone(), quarter: slot.quarter, tokens: output_of(30.0), run: Run { first_at: AT, last_at: AT + 1.0, calls: 2 } };
    let correcting = Correcting {
        corrections: BTreeMap::from([(7, Correction { session: session(), line, decision })]),
        anew: [(session(), slot.model.clone())].into(),
        buckets: BTreeMap::from([((session(), slot), output_of(leaves))]),
    };
    (store, correcting)
}

fn write(store: &mut Store, write: Write) -> Result<Option<Mark>> {
    let mark = store.load().unwrap().0;
    store.write(mark, &write)
}

#[test]
fn a_decision_is_written_with_the_bucket_it_changes_and_loaded_again() {
    let dir = tempfile::tempdir().unwrap();
    let (mut store, correcting) = a_decision(&dir, Decision::Applied, 100.0);
    let before = store.load().unwrap().1.sessions[&session()].clone();
    assert!(write(&mut store, Write::Correct(Arc::new(correcting.clone()))).unwrap().is_some());
    let after = store.load().unwrap().1;
    assert!(after.corrections.iter().eq(correcting.corrections.iter()));
    assert_eq!(output(&after), 100.0);
    let spent = &after.sessions[&session()];
    let but_for_its_tokens = |spent: &Spent| {
        let bucket = spent.buckets.values().next().unwrap().clone();
        Bucket { tokens: TokenCounts::default(), ..bucket }
    };
    assert_eq!(but_for_its_tokens(spent), but_for_its_tokens(&before));
    let account = before.accounts.values().next().unwrap().clone();
    assert!(account.amounts.is_some());
    assert_eq!(spent.accounts.values().collect::<Vec<_>>(), [&Account { amounts: None, ..account }], "to be worked out anew; its total stays");

    let mut undone = correcting;
    undone.corrections.values_mut().for_each(|correction| correction.decision = Decision::Undone);
    undone.buckets.values_mut().for_each(|tokens| *tokens = output_of(130.0));
    write(&mut store, Write::Correct(Arc::new(undone.clone()))).unwrap();
    let after = store.load().unwrap().1;
    assert!(after.corrections.iter().eq(undone.corrections.iter()), "in the place of the one before");
    assert_eq!(output(&after), 130.0);
}

#[test]
fn a_decision_whose_bucket_is_gone_is_not_written_at_all() {
    let dir = tempfile::tempdir().unwrap();
    let (mut store, correcting) = a_decision(&dir, Decision::Applied, 100.0);
    store.conn.execute("DELETE FROM bucket", []).unwrap();
    assert!(write(&mut store, Write::Correct(Arc::new(correcting))).is_err());
    let after = store.load().unwrap().1;
    assert!(after.corrections.is_empty());
    assert!(after.sessions[&session()].accounts.values().all(|account| account.amounts.is_some()));
}

#[test]
fn a_decision_that_cannot_be_read_decides_nothing() {
    let damages = [
        "tokens = 'none'",
        "decision = 'of a later build'",
        "decision = x'00'",
        "start = 'none'",
        "model = x'00'",
        "first_at = 'none'",
        "last_at = 'none'",
        "calls = 'none'",
        "calls = -1",
        "session = 99",
    ];
    for damage in damages {
        let dir = tempfile::tempdir().unwrap();
        let (mut store, correcting) = a_decision(&dir, Decision::Kept, 130.0);
        write(&mut store, Write::Correct(Arc::new(correcting))).unwrap();
        let decisions = |store: &Store| {
            let contents = store.load().unwrap().1;
            (contents.corrections.size(), contents.unread_decision)
        };
        assert_eq!(decisions(&store), (1, 0));
        store.conn.execute_batch(&format!("PRAGMA foreign_keys = OFF; UPDATE correction SET {damage}")).unwrap();
        assert_eq!(decisions(&store), (0, 7), "{damage}: its number is not given to another");
    }
}

#[test]
fn calls_are_read_from_after_an_instant_and_the_old_ones_can_be_forgotten() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = seen(&path_in(&dir));
    book(&mut store, vec![call("a", AT, 1.0), total(AT, 1.0)]);
    book(&mut store, vec![call("b", AT + 1.0, 2.0)]);
    let read = |store: &Store, after: f64| {
        let calls = store.calls(&BTreeMap::from([(session(), after)])).unwrap().remove(&session()).unwrap();
        let mut calls: Vec<_> = calls.into_iter().map(|call| (call.at, call.model, call.tokens)).collect();
        calls.sort_by(|a, b| a.0.total_cmp(&b.0));
        calls
    };
    let of = |at: f64, output: f64| (at, Some("anthropic/opus".to_string()), Kept::Whole(call("any", at, output).tokens.counts()));
    assert_eq!(read(&store, f64::NEG_INFINITY), [of(AT, 1.0), of(AT + 1.0, 2.0)]);
    assert_eq!(read(&store, AT), [of(AT + 1.0, 2.0)]);
    write(&mut store, Write::Forget { before: AT + 1.0 }).unwrap();
    assert_eq!(read(&store, f64::NEG_INFINITY), [of(AT + 1.0, 2.0)]);
    let after = store.load().unwrap().1;
    let account = after.sessions[&session()].accounts.values().next().unwrap();
    assert_eq!((count(&store.conn, "tally"), &account.last, output(&after)), (0, &None, 3.0), "what was spent stays");
}
