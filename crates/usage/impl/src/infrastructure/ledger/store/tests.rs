//! The store on real files.

use super::super::fixtures::*;
use super::super::schema;
use super::*;
use crate::domain::ledger::{Trouble, TroubleCode};
use crate::domain::model::UsageCall;
use rusqlite::hooks::Wal;
use std::cell::RefCell;
use std::ffi::c_int;
use std::path::PathBuf;

fn count(conn: &Connection, table: &str) -> i64 {
    conn.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0)).unwrap()
}

#[test]
fn a_booking_is_loaded_again_as_it_was_written() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = seen(&path_in(&dir));
    let calls = vec![call("a", AT, 100.0), call("b", AT + 1.0, 10.0), total(AT, 130.0)];
    let (mark, write, sum) = decided(&store, &batch(calls));
    let landed = store.write(mark, &write, Some(sum)).unwrap().unwrap();
    let Write::Book(booking) = &write else { unreachable!() };
    let (loaded, contents) = store.load().unwrap();
    assert_eq!(loaded, landed, "the mark it landed with is the store's");
    let spent = &contents.sessions[&session()];
    assert_eq!((&spent.buckets, spent.newest_call, contents.count_sum), (&booking.buckets, Some(AT + 1.0), Some(3)));
    assert_eq!(output(&contents), 130.0);
    let facts = store.facts(&session(), &Needs::of(&batch(vec![call("a", AT, 100.0), total(AT, 130.0)]))).unwrap();
    assert!(matches!(facts.calls.values().next(), Some(Kept::Whole(KnownCall { ours: true, at: AT, .. }))));
    let Some(Kept::Whole(last)) = &facts.totals.values().next().unwrap().last else { panic!("{facts:?}") };
    assert_eq!((last.at, last.own_at, last.base_at), (AT + 1.0, AT, Some(MADE)), "its own date beside the later call's");
}

#[test]
fn a_write_sent_twice_lands_once() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = seen(&path_in(&dir));
    let (mark, write, sum) = decided(&store, &batch(vec![call("a", AT, 100.0)]));
    assert!(store.write(mark, &write, Some(sum)).unwrap().is_some());
    assert_eq!(store.write(mark, &write, Some(sum)), Ok(None));
    assert_eq!(output(&store.load().unwrap().1), 100.0);
}

#[test]
fn a_write_decided_before_another_connection_wrote_is_refused_whole() {
    let dir = tempfile::tempdir().unwrap();
    let path = path_in(&dir);
    let mut store = seen(&path);
    let (mark, write, sum) = decided(&store, &batch(vec![call("a", AT, 100.0)]));
    let other = Connection::open(&path).unwrap();
    other.execute("INSERT INTO session (agent, session_id, first_seen) VALUES ('codex', 'x', 1)", []).unwrap();
    assert_eq!(store.write(mark, &write, Some(sum)), Ok(None));
    let (after, contents) = store.load().unwrap();
    assert_eq!((output(&contents), count(&other, "call"), contents.sessions.len()), (0.0, 0, 2));
    assert!(store.write(after, &write, Some(sum)).unwrap().is_some());
}

thread_local! {
    /// The store another build books into as soon as our commit is done.
    static BOOKED_AT_COMMIT: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
}

/// The commit is done, and our call has not returned: `mark` is only told
/// after this.
fn another_build_books(_: &Wal, _: c_int) -> rusqlite::Result<()> {
    if let Some(path) = BOOKED_AT_COMMIT.take() {
        Connection::open(path)?.execute("INSERT INTO session (agent, session_id, first_seen) VALUES ('codex', 'x', 1)", [])?;
    }
    Ok(())
}

#[test]
fn what_another_build_books_right_behind_our_commit_is_noticed() {
    let dir = tempfile::tempdir().unwrap();
    let path = path_in(&dir);
    let mut store = seen(&path);
    let (mark, write, sum) = decided(&store, &batch(vec![call("a", AT, 100.0)]));
    BOOKED_AT_COMMIT.set(Some(path));
    store.conn.wal_hook(Some(another_build_books));
    let landed = store.write(mark, &write, Some(sum)).unwrap().unwrap();
    store.conn.wal_hook(None);
    assert_eq!(BOOKED_AT_COMMIT.take(), None, "it did book");
    assert_eq!(store.write(landed, &Write::Recount, None), Ok(None));
    let (after, contents) = store.load().unwrap();
    assert_eq!((output(&contents), contents.sessions.len()), (100.0, 2));
    assert!(store.write(after, &Write::Recount, None).unwrap().is_some());
}

#[test]
fn a_mark_holds_on_its_own_connection_only() {
    let dir = tempfile::tempdir().unwrap();
    let path = path_in(&dir);
    let (mark, write, sum) = decided(&seen(&path), &batch(vec![call("a", AT, 100.0)]));
    let mut next = Store::open(&path, 2).unwrap();
    assert_eq!(next.write(mark, &write, Some(sum)), Ok(None));
}

#[test]
fn a_commit_that_is_refused_leaves_nothing_behind() {
    let dir = tempfile::tempdir().unwrap();
    let path = path_in(&dir);
    let mut store = seen(&path);
    // Without a log beside it, a reader holds up the commit and nothing before it.
    store.conn.pragma_update(None, "journal_mode", "DELETE").unwrap();
    store.conn.busy_timeout(Duration::ZERO).unwrap();
    let (mark, write, sum) = decided(&store, &batch(vec![call("a", AT, 100.0)]));
    let reader = Connection::open(&path).unwrap();
    reader.execute_batch("BEGIN; SELECT * FROM meta;").unwrap();
    let held = store.write(mark, &write, Some(sum)).unwrap_err();
    assert!(matches!(super::super::trouble(held), Trouble { code: TroubleCode::Busy, .. }));
    let (after, contents) = store.load().unwrap();
    assert_eq!((after, output(&contents)), (mark, 0.0));
    reader.execute_batch("COMMIT").unwrap();
    assert!(store.write(mark, &write, Some(sum)).unwrap().is_some());
}

#[test]
fn a_full_disk_is_told_as_one_and_nothing_is_written() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = seen(&path_in(&dir));
    let pages: i64 = store.conn.query_row("PRAGMA page_count", [], |r| r.get(0)).unwrap();
    store.conn.pragma_update(None, "max_page_count", pages).unwrap();
    let calls = (0..2_000).map(|n| call(&format!("call-{n}"), AT, 1.0)).collect();
    let (mark, write, sum) = decided(&store, &batch(calls));
    let full = store.write(mark, &write, Some(sum)).unwrap_err();
    assert!(matches!(super::super::trouble(full), Trouble { code: TroubleCode::Full, .. }));
    assert_eq!(store.takes_writes(), Ok(()), "a small write still has room");
    assert_eq!((store.load().unwrap().0, output(&store.load().unwrap().1)), (mark, 0.0));
}

#[test]
fn a_sum_that_is_not_told_stays_as_it_is() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = seen(&path_in(&dir));
    let (mark, write, _) = decided(&store, &batch(vec![call("a", AT, 100.0)]));
    store.write(mark, &write, None).unwrap().unwrap();
    assert_eq!(store.load().unwrap().1.count_sum, Some(0));
}

#[test]
fn what_cannot_be_read_hides_nothing_else_and_is_set_aside_as_it_stands() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = seen(&path_in(&dir));
    book(&mut store, vec![call("a", AT, 100.0), UsageCall { model: "haiku".into(), ..call("b", AT, 7.0) }]);
    store.conn.execute("UPDATE bucket SET tokens = '{torn' WHERE model = 'anthropic/opus'", []).unwrap();
    store.conn.execute("UPDATE call SET tokens = 'x' WHERE model = 'anthropic/opus'", []).unwrap();
    let (mark, contents) = store.load().unwrap();
    assert_eq!((output(&contents), contents.count_sum), (7.0, Some(2)));
    let slots: Vec<_> = contents.unreadable.iter().map(|((session, slot), count)| (session.id.as_str(), slot.model.as_str(), *count)).collect();
    assert_eq!(slots, [("s", "anthropic/opus", 1)]);
    let facts = store.facts(&session(), &Needs::of(&batch(vec![call("a", AT, 100.0)]))).unwrap();
    assert_eq!(facts.calls.values().collect::<Vec<_>>(), [&Kept::Unreadable]);

    let slots = contents.unreadable.into_keys().collect();
    store.write(mark, &Write::SetBucketsAside(slots), Some(1)).unwrap().unwrap();
    let (_, contents) = store.load().unwrap();
    assert_eq!((contents.unreadable.len(), contents.held_back, output(&contents)), (0, 1, 7.0));
    let raw: String = store.conn.query_row("SELECT raw FROM set_aside WHERE reason = 'bucket'", [], |r| r.get(0)).unwrap();
    let raw: serde_json::Value = serde_json::from_str(&raw).unwrap();
    assert_eq!((raw["tokens"].as_str(), raw["session"].as_str(), raw["count"].as_str()), (Some("{torn"), Some("s"), Some("1")));
}

#[test]
fn a_batch_set_aside_keeps_all_it_said() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = seen(&path_in(&dir));
    let (mark, _) = store.load().unwrap();
    store.write(mark, &Write::SetBatchAside(Arc::new(batch(vec![call("a", AT, 100.0), total(AT, 130.0)]))), Some(0)).unwrap().unwrap();
    let raw: String = store.conn.query_row("SELECT raw FROM set_aside WHERE reason = 'batch'", [], |r| r.get(0)).unwrap();
    let raw: serde_json::Value = serde_json::from_str(&raw).unwrap();
    assert_eq!((raw["session"].as_str(), raw["calls"][1]["tally"]["began"].as_f64()), (Some("s"), Some(MADE)));
    assert_eq!(store.load().unwrap().1.held_back, 1);
}

#[test]
fn a_recount_empties_the_amounts_and_keeps_the_dates() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = seen(&path_in(&dir));
    book(&mut store, vec![total(AT, 130.0)]);
    store.conn.execute("UPDATE account SET level = '{}', unexplained = '{}', before_base = '{}'", []).unwrap();
    let (mark, _) = store.load().unwrap();
    store.write(mark, &Write::Recount, Some(5)).unwrap().unwrap();
    let account = "SELECT level IS NULL AND unexplained IS NULL AND before_base IS NULL, base_at, own_at, model FROM account";
    let account: (bool, f64, f64, String) =
        store.conn.query_row(account, [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).unwrap();
    assert_eq!(account, (true, MADE, AT, "anthropic/opus".into()));
    assert_eq!(store.load().unwrap().1.count_sum, Some(5));
}

/// A store that could not be copied keeps the tables it had: no write may
/// need another.
#[test]
fn a_store_left_as_it_was_takes_every_write_but_setting_aside() {
    let dir = tempfile::tempdir().unwrap();
    let path = path_in(&dir);
    drop(seen(&path));
    Connection::open(&path).unwrap().execute_batch("DROP TABLE account; DROP TABLE set_aside;").unwrap();
    let mut store = Store::open(&path, 2).unwrap();
    assert_eq!(schema::missing(&store.conn).unwrap().len(), 2);
    book(&mut store, vec![call("a", AT, 100.0), total(AT, 130.0)]);
    let (mark, contents) = store.load().unwrap();
    assert_eq!((output(&contents), contents.held_back), (130.0, 0));
    let mark = store.write(mark, &Write::Recount, Some(2)).unwrap().unwrap();
    let mark = store.write(mark, &Write::Prune { before: AT + 1.0 }, Some(2)).unwrap().unwrap();
    assert_eq!(count(&store.conn, "event"), 0);
    let looked = Looked { etag: Some("e".into()), at: Some(AT) };
    store.write(mark, &Write::Prices { rows: Vec::new(), looked: looked.clone() }, Some(2)).unwrap().unwrap();
    assert_eq!(store.load().unwrap().1.catalogue, looked);
    let facts = store.facts(&session(), &Needs::of(&batch(vec![total(AT, 130.0)]))).unwrap();
    let Some(Kept::Whole(last)) = &facts.totals.values().next().unwrap().last else { panic!("{facts:?}") };
    assert_eq!((last.own_at, last.base_at), (AT, None), "known by one date, its base's not known");
}
