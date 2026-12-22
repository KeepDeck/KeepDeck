//! The store on real files.

mod accounts;
mod repairs;

use super::super::fixtures::*;
use super::super::schema;
use super::*;
use crate::domain::ledger::{Trouble, TroubleCode};
use crate::domain::model::{InferredBy, Tally, UsageCall};
use crate::domain::places::teams::Filling;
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
    let calls = vec![call("a", AT, 100.0), call("b", AT + 1.0, 10.0), until(total(AT, 130.0), AT + 1_000.0)];
    let (mark, write, sum) = decided(&store, &batch(calls));
    let landed = store.write(mark, &write, sum).unwrap().unwrap();
    let Write::Book(booking) = &write else { unreachable!() };
    let (loaded, contents) = store.load().unwrap();
    assert_eq!(loaded, landed, "the mark it landed with is the store's");
    let spent = &contents.sessions[&session()];
    assert_eq!((&spent.buckets, spent.newest_call, contents.count_sum), (&booking.buckets, Some(AT + 1.0), Some(3)));
    assert_eq!(output(&contents), 130.0, "the total holds the call dated after it");
    let written: BTreeMap<_, _> = booking.changes.accounts.iter().map(|change| (change.key, change.account.clone())).collect();
    assert_eq!((spent.accounts.len(), &spent.accounts), (1, &written));
    let account = spent.accounts.values().next().unwrap();
    let last = account.last.as_ref().unwrap();
    assert_eq!((last.at, account.own_at, account.until, account.base_at), (AT + 1.0, AT + 1.0, Some(AT + 1_000.0), Some(MADE)));
    let again = batch(vec![call("a", AT, 100.0), total(AT, 130.0)]);
    let facts = store.facts(&session(), &Needs::of(&again, &contents.held(&session()).unwrap())).unwrap();
    assert!(matches!(facts.calls.values().next(), Some(Kept::Whole(KnownCall { ours: true, at: AT, .. }))));
}

/// "newer" dates the total as it is remembered, "b" the total itself.
#[test]
fn a_call_the_total_holds_is_booked_once_also_after_a_restart() {
    let total = || until(total(AT, 130.0), AT + 1_000.0);
    let (a, b, newer) = (call("a", AT, 100.0), call("b", AT + 1.0, 10.0), call("newer", AT + 2_000.0, 5.0));
    for batches in [[vec![a.clone(), newer.clone(), total()], vec![b.clone()]], [vec![a, b], vec![newer, total()]]] {
        let dir = tempfile::tempdir().unwrap();
        drop(seen(&path_in(&dir)));
        for calls in batches {
            book(&mut Store::open(&path_in(&dir), 2).unwrap(), calls);
        }
        let contents = Store::open(&path_in(&dir), 3).unwrap().load().unwrap().1;
        let account = contents.sessions[&session()].accounts.values().next().unwrap();
        let dates = (account.last.as_ref().unwrap().at, account.own_at, account.until);
        assert_eq!((output(&contents), dates), (135.0, (AT + 2_000.0, AT + 1.0, Some(AT + 1_000.0))));
    }
}

/// The total is known, and what it tells of its process is not: the log of an
/// older store fills that way. The second one was killed, and all that is
/// booked for the third is in no call.
#[test]
fn what_totals_tell_of_their_processes_outlives_a_restart() {
    let told = |at: f64, output: f64, running: f64, started: f64| {
        let total = until(total(at, output), at + 1_000.0);
        UsageCall { tally: total.tally.map(|tally| Tally { running: Some(running), started: Some(started), ..tally }), ..total }
    };
    let first = told(AT, 130.0, AT - MADE, MADE + 2_000.0);
    let third = told(AT + 300_000.0, 150.0, AT - MADE + 100_000.0, AT + 200_000.0);
    let dir = tempfile::tempdir().unwrap();
    drop(seen(&path_in(&dir)));
    let batches = [vec![call("a", AT, 100.0), total(AT, 130.0)], vec![first], vec![call("lost", AT + 60_000.0, 30.0)], vec![third]];
    let mut logged = Vec::new();
    for calls in batches {
        book(&mut Store::open(&path_in(&dir), 2).unwrap(), calls);
        logged.push(count(&Connection::open(path_in(&dir)).unwrap(), "run"));
    }
    assert_eq!(logged, [0, 1, 1, 2]);
    let contents = Store::open(&path_in(&dir), 3).unwrap().load().unwrap().1;
    let runs = &contents.sessions[&session()].runs;
    assert_eq!((output(&contents), runs.is_lost(MADE, AT + 60_000.0)), (180.0, true));
    let first = Process { count: MADE, running: AT - MADE, ended: AT, until: Some(AT + 1_000.0), begun: Some(MADE + 2_000.0) };
    assert_eq!(runs.lost_after(MADE, AT + 60_000.0), Some(first));
}

fn until(total: UsageCall, at: f64) -> UsageCall {
    let tally = total.tally.map(|tally| Tally { until: Some(at), ..tally });
    UsageCall { tally, ..total }
}

#[test]
fn a_write_sent_twice_lands_once() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = seen(&path_in(&dir));
    let (mark, write, sum) = decided(&store, &batch(vec![call("a", AT, 100.0)]));
    assert!(store.write(mark, &write, sum).unwrap().is_some());
    assert_eq!(store.write(mark, &write, sum), Ok(None));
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
    assert_eq!(store.write(mark, &write, sum), Ok(None));
    let (after, contents) = store.load().unwrap();
    assert_eq!((output(&contents), count(&other, "call"), contents.sessions.len()), (0.0, 0, 2));
    assert!(store.write(after, &write, sum).unwrap().is_some());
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
    let landed = store.write(mark, &write, sum).unwrap().unwrap();
    store.conn.wal_hook(None);
    assert_eq!(BOOKED_AT_COMMIT.take(), None, "it did book");
    assert_eq!(store.write(landed, &Write::Recount, CountSum::Leave), Ok(None));
    let (after, contents) = store.load().unwrap();
    assert_eq!((output(&contents), contents.sessions.len()), (100.0, 2));
    assert!(store.write(after, &Write::Recount, CountSum::Leave).unwrap().is_some());
}

#[test]
fn a_mark_holds_on_its_own_connection_only() {
    let dir = tempfile::tempdir().unwrap();
    let path = path_in(&dir);
    let (mark, write, sum) = decided(&seen(&path), &batch(vec![call("a", AT, 100.0)]));
    let mut next = Store::open(&path, 2).unwrap();
    assert_eq!(next.write(mark, &write, sum), Ok(None));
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
    let held = store.write(mark, &write, sum).unwrap_err();
    assert!(matches!(super::super::trouble(held), Trouble { code: TroubleCode::Busy, .. }));
    let (after, contents) = store.load().unwrap();
    assert_eq!((after, output(&contents)), (mark, 0.0));
    reader.execute_batch("COMMIT").unwrap();
    assert!(store.write(mark, &write, sum).unwrap().is_some());
}

#[test]
fn a_full_disk_is_told_as_one_and_nothing_is_written() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = seen(&path_in(&dir));
    let pages: i64 = store.conn.query_row("PRAGMA page_count", [], |r| r.get(0)).unwrap();
    store.conn.pragma_update(None, "max_page_count", pages).unwrap();
    let calls = (0..2_000).map(|n| call(&format!("call-{n}"), AT, 1.0)).collect();
    let (mark, write, sum) = decided(&store, &batch(calls));
    let full = store.write(mark, &write, sum).unwrap_err();
    assert!(matches!(super::super::trouble(full), Trouble { code: TroubleCode::Full, .. }));
    assert_eq!(store.takes_writes(), Ok(()), "a small write still has room");
    assert_eq!((store.load().unwrap().0, output(&store.load().unwrap().1)), (mark, 0.0));
}

#[test]
fn a_sum_that_is_not_told_stays_as_it_is() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = seen(&path_in(&dir));
    let (mark, write, _) = decided(&store, &batch(vec![call("a", AT, 100.0)]));
    store.write(mark, &write, CountSum::Leave).unwrap().unwrap();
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
    let needs = Needs::of(&batch(vec![call("a", AT, 100.0)]), &contents.held(&session()).unwrap());
    let facts = store.facts(&session(), &needs).unwrap();
    assert_eq!(facts.calls.values().collect::<Vec<_>>(), [&Kept::Unreadable]);

    let slots = contents.unreadable.into_keys().collect();
    store.write(mark, &Write::SetBucketsAside(slots), CountSum::Set(1)).unwrap().unwrap();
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
    store.write(mark, &Write::SetBatchAside(Arc::new(batch(vec![call("a", AT, 100.0), total(AT, 130.0)]))), CountSum::Set(0)).unwrap().unwrap();
    let raw: String = store.conn.query_row("SELECT raw FROM set_aside WHERE reason = 'batch'", [], |r| r.get(0)).unwrap();
    let raw: serde_json::Value = serde_json::from_str(&raw).unwrap();
    assert_eq!((raw["session"].as_str(), raw["calls"][1]["tally"]["began"].as_f64()), (Some("s"), Some(MADE)));
    assert_eq!(store.load().unwrap().1.held_back, 1);
}

#[test]
fn a_recount_empties_the_amounts_and_keeps_the_dates() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = seen(&path_in(&dir));
    book(&mut store, vec![until(total(AT, 130.0), AT + 1_000.0)]);
    let kept = "SELECT COUNT(*) FROM account WHERE level IS NOT NULL AND unexplained IS NOT NULL AND before_base IS NOT NULL";
    assert_eq!(store.conn.query_row(kept, [], |r| r.get::<_, i64>(0)).unwrap(), 1);
    let (mark, _) = store.load().unwrap();
    store.write(mark, &Write::Recount, CountSum::Set(5)).unwrap().unwrap();
    let account = "SELECT level IS NULL AND unexplained IS NULL AND before_base IS NULL, base_at, own_at, until, model FROM account";
    let account: (bool, f64, f64, f64, String) =
        store.conn.query_row(account, [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))).unwrap();
    assert_eq!(account, (true, MADE, AT, AT + 1_000.0, "anthropic/opus".into()));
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
    let mark = store.write(mark, &Write::Recount, CountSum::Set(2)).unwrap().unwrap();
    let mark = store.write(mark, &Write::Prune { before: AT + 1.0 }, CountSum::Set(2)).unwrap().unwrap();
    assert_eq!(count(&store.conn, "event"), 0);
    let looked = Looked { etag: Some("e".into()), at: Some(AT) };
    store.write(mark, &Write::Prices { rows: Vec::new(), looked: looked.clone() }, CountSum::Set(2)).unwrap().unwrap();
    assert_eq!(store.load().unwrap().1.catalogue, looked);
    let contents = store.load().unwrap().1;
    let account = contents.sessions[&session()].accounts.values().next().unwrap();
    assert_eq!((account.own_at, account.base_at, account.until, account.amounts), (AT, None, None, None), "known by one date, its base's not known");
}

/// What the store holds once these batches were booked, one after another.
fn booked_in_turn(mut store: Store, batches: Vec<Vec<UsageCall>>) -> f64 {
    for calls in batches {
        book(&mut store, calls);
    }
    output(&store.load().unwrap().1)
}

/// The count's total, of a count that began before the ledger kept totals,
/// which it does since `MADE`.
fn old_total(at: f64, output: f64) -> UsageCall {
    UsageCall { tally: Some(Tally { began: MADE - 1_000.0, ..Tally::default() }), ..total(at, output) }
}

/// Batches of a session that holds 400 as its base, dated before the ledger
/// kept totals.
fn behind_an_old_base(batches: Vec<Vec<UsageCall>>) -> f64 {
    let dir = tempfile::tempdir().unwrap();
    let mut store = seen_at(&path_in(&dir), MADE - 86_400_000.0);
    book(&mut store, vec![old_total(MADE - 500.0, 400.0)]);
    booked_in_turn(store, batches)
}

#[test]
fn a_total_repeated_behind_a_newer_call_does_not_book_that_call_again() {
    let dir = tempfile::tempdir().unwrap();
    let store = seen_at(&path_in(&dir), MADE + 1_000.0);
    let at = |offset: f64| MADE + 1_000.0 + offset;
    let total = |at: f64, output: f64| UsageCall { tally: Some(Tally { began: MADE + 500.0, ..Tally::default() }), ..total(at, output) };
    // The old total is read again beside a call it does not hold.
    let again = vec![call("a", at(300.0), 900.0), total(at(100.0), 100.0)];
    let batches = vec![vec![total(at(100.0), 100.0)], again, vec![total(at(400.0), 1_000.0)]];
    assert_eq!(booked_in_turn(store, batches), 1_000.0, "the total that holds the call is set against it");
}

/// The same figure again says nothing of the calls since, so only a higher
/// one is a base the ledger can reckon from.
#[test]
fn an_old_base_said_again_is_none_until_a_total_rises() {
    let again = vec![old_total(MADE + 200.0, 400.0)];
    let batches = vec![again, vec![old_total(MADE + 400.0, 450.0)], vec![old_total(MADE + 600.0, 460.0)]];
    assert_eq!(behind_an_old_base(batches), 10.0);
}

#[test]
fn an_old_base_confirmed_or_read_again_is_not_taken_to_hold_the_calls_before_it() {
    let confirmed = vec![call("a", MADE + 100.0, 300.0), old_total(MADE + 200.0, 400.0)];
    let batches = vec![confirmed, vec![old_total(MADE - 500.0, 400.0)], vec![old_total(MADE + 400.0, 750.0)]];
    assert_eq!(behind_an_old_base(batches), 300.0, "the call's");
}

#[test]
fn an_old_total_read_again_does_not_confirm_its_base() {
    let batches = vec![vec![old_total(MADE - 300.0, 400.0)], vec![old_total(MADE + 200.0, 450.0)]];
    assert_eq!(behind_an_old_base(batches), 0.0, "the 50 may have been spent before the ledger kept totals");
}

/// Closing the store would prove nothing: that deletes the log.
#[test]
fn the_log_gives_its_room_back_after_a_large_write() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(&path_in(&dir));
    let log = || std::fs::metadata(dir.path().join("usage.sqlite-wal")).unwrap().len();
    store.conn.execute_batch("CREATE TABLE large (it BLOB); INSERT INTO large VALUES (zeroblob(20000000));").unwrap();
    assert!(log() > LOG_BYTES as u64, "{} is too small a write", log());
    store.conn.query_row("PRAGMA wal_checkpoint(PASSIVE)", [], |_| Ok(())).unwrap();
    store.conn.execute("INSERT INTO large VALUES (1)", []).unwrap();
    assert!(log() <= LOG_BYTES as u64, "{}", log());
}

/// Every bucket's place as it is written.
fn places(store: &Store) -> Vec<String> {
    let mut places = store.conn.prepare("SELECT place FROM bucket ORDER BY start").unwrap();
    let places = places.query_map([], |r| r.get(0)).unwrap();
    places.collect::<rusqlite::Result<_>>().unwrap()
}

/// A store with two buckets that name no team, and the write that gives them
/// one.
fn about_to_fill(path: &Path) -> (Store, Mark, Write) {
    let mut store = seen(path);
    book(&mut store, vec![call("a", AT, 100.0), call("b", AT + BUCKET_MS, 10.0)]);
    let (mark, contents) = store.load().unwrap();
    let team = TeamPlace::Member { id: String::new(), name: "a \"team\"".into(), role: String::new(), inferred: Some(InferredBy::Journal) };
    let teams = contents.sessions[&session()].buckets.keys().map(|slot| ((session(), slot.clone()), team.clone())).collect();
    (store, mark, Write::Teams(Arc::new(Filling { teams, done: true })))
}

#[test]
fn teams_are_added_to_the_places_and_taking_them_out_leaves_those_of_before() {
    let dir = tempfile::tempdir().unwrap();
    let (mut store, mark, write) = about_to_fill(&path_in(&dir));
    let (before, (_, held)) = (places(&store), store.load().unwrap());
    assert!(!held.teams_filled);
    let sum = held.count_sum;
    store.write(mark, &write, CountSum::Leave).unwrap().unwrap();
    let (_, contents) = store.load().unwrap();
    let Write::Teams(filling) = &write else { unreachable!() };
    let mut expected = held.sessions[&session()].buckets.clone();
    for ((_, slot), team) in &filling.teams {
        expected.get_mut(slot).unwrap().place.team = Some(team.clone());
    }
    assert_eq!((expected.len(), &contents.sessions[&session()].buckets), (2, &expected), "the teams, and nothing else");
    assert_eq!((contents.teams_filled, contents.count_sum), (true, sum));
    let taken_out = "UPDATE bucket SET place = json_remove(place, '$.team') WHERE json_extract(place, '$.team.inferred') IS NOT NULL";
    assert_eq!(store.conn.execute(taken_out, []), Ok(2));
    assert_eq!(places(&store), before);
}

#[test]
fn a_place_that_has_a_team_by_then_keeps_it() {
    let dir = tempfile::tempdir().unwrap();
    let (mut store, _, write) = about_to_fill(&path_in(&dir));
    store.conn.execute("UPDATE bucket SET place = json_set(place, '$.team', json('{\"kind\":\"none\"}')) WHERE start < ?1", [AT]).unwrap();
    let (mark, _) = store.load().unwrap();
    store.write(mark, &write, CountSum::Leave).unwrap().unwrap();
    let teams: Vec<_> = store.load().unwrap().1.sessions[&session()].buckets.values().map(|bucket| bucket.place.team.clone()).collect();
    assert!(matches!(&teams[..], [Some(TeamPlace::None), Some(TeamPlace::Member { inferred: Some(InferredBy::Journal), .. })]), "{teams:?}");
}

#[test]
fn teams_and_their_mark_are_written_together_or_not_at_all() {
    let dir = tempfile::tempdir().unwrap();
    let (mut store, mark, write) = about_to_fill(&path_in(&dir));
    let before = places(&store);
    // The second of them cannot be written; then all can, but not the mark.
    let ill = |on: &str| format!("CREATE TEMP TRIGGER ill BEFORE {on} BEGIN SELECT RAISE(ABORT, 'ill'); END");
    for on in [format!("UPDATE ON main.bucket WHEN NEW.start > {AT}"), "INSERT ON main.meta WHEN NEW.key = 'teams.filled'".to_string()] {
        store.conn.execute_batch(&ill(&on)).unwrap();
        assert!(store.write(mark, &write, CountSum::Leave).is_err());
        store.conn.execute_batch("DROP TRIGGER ill").unwrap();
        assert_eq!((places(&store), store.load().unwrap().1.teams_filled), (before.clone(), false), "{on}");
    }
}
