//! The checked migration on real files.

use super::super::fixtures::*;
use super::*;
use crate::domain::booking::Kept;
use crate::domain::ledger::{Contents, Session};
use crate::domain::model::TokenCounts;
use keepdeck_sqlite::{compare, Difference};
use std::cell::Cell;

/// A store as release 0.38.9 leaves it, with one session.
fn older(path: &Path) -> Connection {
    drop(keepdeck_usage_0_38_9::UsageStore::open(path, MADE).unwrap());
    let conn = Connection::open(path).unwrap();
    add(&conn, "a");
    conn
}

fn schema_of(conn: &Connection) -> i64 {
    conn.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap()
}

fn add(conn: &Connection, session: &str) {
    conn.execute("INSERT INTO session (agent, session_id, first_seen) VALUES ('claude', ?1, 1)", [session]).unwrap();
}

fn copies(dir: &tempfile::TempDir) -> Vec<String> {
    kept_beside(&path_in(dir)).unwrap()
}

fn sessions(path: &Path) -> i64 {
    Connection::open(path).unwrap().query_row("SELECT COUNT(*) FROM session", [], |r| r.get(0)).unwrap()
}

#[test]
fn a_new_store_is_made_whole_and_needs_no_copy() {
    let dir = tempfile::tempdir().unwrap();
    let (store, copy) = prepare(&path_in(&dir), &no_prices(), 1, MADE).unwrap();
    let mode: String = store.conn.query_row("PRAGMA journal_mode", [], |r| r.get(0)).unwrap();
    assert_eq!((schema_of(&store.conn), copy, mode.as_str(), copies(&dir)), (SCHEMA_VERSION, None, "wal", vec![]));
}

#[test]
fn an_older_builds_store_is_copied_whole_before_it_is_changed_and_only_once() {
    let dir = tempfile::tempdir().unwrap();
    let path = path_in(&dir);
    // Still open, as it is while that build runs: part of it is in its log.
    let _older = older(&path);
    let as_it_was = dir.path().join("as-it-was");
    keepdeck_sqlite::copy(&path, &as_it_was).unwrap();
    let copy = dir.path().join("usage.sqlite.v4.bak");
    let (store, made) = prepare(&path, &no_prices(), 1, MADE).unwrap();
    assert_eq!((schema_of(&store.conn), made.as_ref()), (SCHEMA_VERSION, Some(&copy)));
    assert_eq!((copies(&dir), compare(&as_it_was, &copy)), (vec!["usage.sqlite.v4.bak".into()], Ok(None)));
    drop(store);
    assert_eq!(prepare(&path, &no_prices(), 1, MADE).unwrap().1, None);
    assert_eq!(copies(&dir), ["usage.sqlite.v4.bak"]);
}

/// Then it is the store that the copy was made of.
#[test]
fn a_copy_put_back_is_the_copy_of_the_next_change() {
    let dir = tempfile::tempdir().unwrap();
    let path = path_in(&dir);
    drop(older(&path));
    drop(open(&path));
    let copy = dir.path().join("usage.sqlite.v4.bak");
    keepdeck_sqlite::copy(&copy, &dir.path().join("back")).unwrap();
    fs::rename(dir.path().join("back"), &path).unwrap();
    assert_eq!(prepare(&path, &no_prices(), 1, MADE).unwrap().1, Some(copy));
    assert_eq!(copies(&dir), ["usage.sqlite.v4.bak"]);
}

/// A store with rows enough to fill pages, and how many it has.
fn filled(path: &Path) -> i64 {
    let conn = older(path);
    conn.execute_batch(
        "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 5000)
         INSERT INTO call (key, session, at, tokens, model)
             SELECT randomblob(16), 1, i, '{\"input\":1,\"output\":2,\"cacheRead\":3,\"total\":6}', 'anthropic/opus' FROM n;",
    )
    .unwrap();
    conn.query_row("PRAGMA page_count", [], |r| r.get(0)).unwrap()
}

#[test]
fn the_room_a_change_freed_goes_back_to_the_disk() {
    let dir = tempfile::tempdir().unwrap();
    let path = path_in(&dir);
    let before = filled(&path);
    let store = open(&path);
    let pragma = |name: &str| store.conn.query_row(&format!("PRAGMA {name}"), [], |r| r.get::<_, i64>(0)).unwrap();
    assert!(pragma("freelist_count") == 0 && pragma("page_count") * 2 < before, "{} of {before} pages", pragma("page_count"));
    let size = |name: &str| fs::metadata(dir.path().join(name)).unwrap().len() as i64;
    assert_eq!((size("usage.sqlite"), size("usage.sqlite-wal")), (pragma("page_count") * pragma("page_size"), 0), "on the disk too");
}

/// Killed behind the change, the next start finds the room not given back.
#[test]
fn the_room_is_given_back_by_the_next_start_where_the_first_could_not() {
    let dir = tempfile::tempdir().unwrap();
    let path = path_in(&dir);
    filled(&path);
    let conn = connect(&path, false).unwrap();
    migrated(&conn, &path, MADE, keep_copy).unwrap();
    let free = |conn: &Connection| conn.query_row("PRAGMA freelist_count", [], |r| r.get::<_, i64>(0)).unwrap();
    assert!(free(&conn) > 0);
    drop(conn);
    assert_eq!(free(&open(&path).conn), 0);
}

#[test]
fn a_store_that_has_its_shape_is_not_rewritten_for_a_few_free_pages() {
    let dir = tempfile::tempdir().unwrap();
    let path = path_in(&dir);
    filled(&path);
    let store = open(&path);
    store.conn.execute("DELETE FROM call WHERE at < 500", []).unwrap();
    let free = |store: &Store| store.conn.query_row("PRAGMA freelist_count", [], |r| r.get::<_, i64>(0)).unwrap();
    let left = free(&store);
    assert!(left > 0);
    drop(store);
    assert_eq!(free(&open(&path)), left);
}

#[test]
fn a_store_that_could_not_be_rewritten_holds_all_it_held() {
    let dir = tempfile::tempdir().unwrap();
    let path = path_in(&dir);
    filled(&path);
    let conn = connect(&path, false).unwrap();
    migrated(&conn, &path, MADE, keep_copy).unwrap();
    let writer = Connection::open(&path).unwrap();
    writer.execute_batch("BEGIN IMMEDIATE").unwrap();
    conn.busy_timeout(std::time::Duration::ZERO).unwrap();
    assert!(give_back_room(&conn, &path).is_err());
    assert_eq!(conn.query_row("SELECT COUNT(*) FROM call", [], |r| r.get::<_, i64>(0)), Ok(5_000));
}

#[test]
fn one_copy_is_left_and_nothing_that_is_not_ours_is_touched() {
    let dir = tempfile::tempdir().unwrap();
    let path = path_in(&dir);
    let others = ["usage-history.jsonl.imported", "usage.sqlite.1.bak", "usage.sqlite.before-repair.bak", "usage.sqlite.damaged.1.bak", "usage.sqlite.v3.old.bak", "usage.sqlite.v3.bak.zip", "usage.sqlite.v3.mine", "usage.sqlite.v3.1.bak", "usage.sqlite.v03.bak"];
    for name in others.iter().chain(&["usage.sqlite.v2.bak", "usage.sqlite.v3.bak", "usage.sqlite.v3.2.bak"]) {
        fs::write(dir.path().join(name), "of before").unwrap();
    }
    drop(older(&path));
    let (store, made) = prepare(&path, &no_prices(), 1, MADE).unwrap();
    leave_one_copy(&path, made.as_deref()).unwrap();
    let beside: std::collections::BTreeSet<String> = fs::read_dir(dir.path()).unwrap().map(|file| file.unwrap().file_name().into_string().unwrap()).collect();
    let mut stay: Vec<_> = others.iter().chain(&["usage.sqlite", "usage.sqlite-shm", "usage.sqlite-wal", "usage.sqlite.v4.bak"]).map(|name| name.to_string()).collect();
    stay.sort();
    assert_eq!(beside.into_iter().collect::<Vec<_>>(), stay);
    drop(store);
}

#[test]
fn a_copy_newer_than_the_backup_that_was_put_back_stays_beside_it() {
    let dir = tempfile::tempdir().unwrap();
    let path = path_in(&dir);
    drop(older(&path));
    let put_back = keep_copy(&path, "v4").unwrap();
    let (now, day) = (std::time::SystemTime::now(), std::time::Duration::from_secs(86_400));
    for (name, at) in [("usage.sqlite.v2.bak", now - day), ("usage.sqlite.v4.2.bak", now + day)] {
        fs::write(dir.path().join(name), "of another day").unwrap();
        fs::File::options().write(true).open(dir.path().join(name)).unwrap().set_modified(at).unwrap();
    }
    let (_store, made) = prepare(&path, &no_prices(), 1, MADE).unwrap();
    assert_eq!(made, Some(put_back), "it is the backup that was put back");
    leave_one_copy(&path, made.as_deref()).unwrap();
    assert_eq!(copies(&dir), ["usage.sqlite.v4.2.bak", "usage.sqlite.v4.bak"]);
}

#[test]
fn while_the_copy_that_stays_is_not_seen_to_be_sound_none_goes() {
    let dir = tempfile::tempdir().unwrap();
    let path = path_in(&dir);
    drop(older(&path));
    fs::write(dir.path().join("usage.sqlite.v3.bak"), "of before").unwrap();
    let (_store, made) = prepare(&path, &no_prices(), 1, MADE).unwrap();
    let made = made.unwrap();
    let file = fs::File::options().write(true).open(&made).unwrap();
    // It opens, and a part of it is not there.
    file.set_len(file.metadata().unwrap().len() - 4_096).unwrap();
    assert!(leave_one_copy(&path, Some(&made)).is_err());
    assert_eq!(copies(&dir), ["usage.sqlite.v3.bak", "usage.sqlite.v4.bak"]);
}

/// The store of the last build of schema 4, with these changes to it.
fn of_schema_4(path: &Path, changes: &str) -> Connection {
    let conn = Connection::open(path).unwrap();
    conn.execute_batch(include_str!("../../../../tests/stores/schema-4.sql")).unwrap();
    conn.execute_batch(changes).unwrap();
    conn
}

/// Every call of a store of schema 4: its key, session, date, model and
/// tokens, none where they cannot be read.
type Remembered = (Vec<u8>, i64, f64, Option<String>, Option<TokenCounts>);

fn calls_of_schema_4(conn: &Connection) -> Vec<Remembered> {
    let mut calls = conn.prepare("SELECT key, session, at, model, tokens FROM call ORDER BY key").unwrap();
    let calls = calls.query_map([], |r| {
        let tokens = r.get::<_, String>(4).ok().and_then(|tokens| serde_json::from_str(&tokens).ok());
        Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, tokens))
    });
    calls.unwrap().map(rusqlite::Result::unwrap).collect()
}

/// The same of a store of today, as a repair reads them.
fn calls_of(store: &Store, contents: &Contents) -> Vec<Remembered> {
    let from_the_first = contents.sessions.keys().map(|session| (session.clone(), f64::NEG_INFINITY)).collect();
    let id = |session: &Session| store.conn.query_row("SELECT id FROM session WHERE session_id = ?1", [&session.id], |r| r.get(0)).unwrap();
    let mut calls: Vec<Remembered> = Vec::new();
    for (session, of_it) in store.calls(&from_the_first).unwrap() {
        calls.extend(of_it.into_iter().map(|call| {
            let tokens = match call.tokens {
                Kept::Whole(tokens) => Some(tokens),
                Kept::Unreadable => None,
            };
            (call.key.bytes().to_vec(), id(&session), call.at, call.model, tokens)
        }));
    }
    calls.sort_by(|a, b| a.0.cmp(&b.0));
    calls
}

const OF_NO_MODEL: &str = "UPDATE call SET model = NULL WHERE at = 4000001860000;";
const TORN: &str = "UPDATE call SET tokens = '{torn' WHERE at = 4000001980000; UPDATE bucket SET tokens = '{torn' WHERE session = 2 AND start = 4000000500000;";

/// The places of an old store as today's code reads them.
const RENAMED: &str = r#"UPDATE bucket SET place = replace(replace(replace(place,
    '"workspaceId":', '"projectId":'), '"workspaceName":', '"projectName":'), '"workspaceCwd":', '"projectCwd":');
UPDATE unread_end SET place = replace(replace(replace(place,
    '"workspaceId":', '"projectId":'), '"workspaceName":', '"projectName":'), '"workspaceCwd":', '"projectCwd":');"#;

#[test]
fn a_change_of_the_schema_changes_nothing_that_is_known() {
    for changes in ["", OF_NO_MODEL, TORN, "UPDATE call SET tokens = '{}' WHERE at = 4000001980000;", "UPDATE call SET tokens = '{\"output\":0.1}';"] {
        let dir = tempfile::tempdir().unwrap();
        let path = path_in(&dir);
        // Read from a twin: this build knows places by their new keys only.
        let twin = tempfile::tempdir().unwrap();
        let before = Store::on(of_schema_4(&path_in(&twin), &format!("{changes}{RENAMED}")), 1).load().unwrap().1;
        let calls = calls_of_schema_4(&of_schema_4(&path, changes));
        let store = open(&path);
        let after = store.load().unwrap().1;
        assert_eq!((&after, calls.len()), (&before, 7), "{changes}");
        assert_eq!(calls_of(&store, &after), calls, "{changes}");
        let held: Vec<bool> = after.sessions.values().flat_map(|spent| spent.accounts.values()).map(|account| account.amounts.is_some()).collect();
        assert_eq!(held, [false, true], "{changes}: nor are amounts worked out anew");
    }
}

/// As it was written, for whoever comes to know how to read it.
#[test]
fn what_cannot_be_read_in_a_call_stays_beside_it() {
    let dir = tempfile::tempdir().unwrap();
    let path = path_in(&dir);
    drop(of_schema_4(&path, &format!("{TORN} UPDATE call SET model = x'00' WHERE at = 4000001860000;")));
    let store = open(&path);
    let mut kept = store.conn.prepare("SELECT at, unread, model IS NULL AND total IS NULL FROM call WHERE unread IS NOT NULL ORDER BY at").unwrap();
    let kept: Vec<(f64, String, bool)> = kept.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).unwrap().map(rusqlite::Result::unwrap).collect();
    let of_an_odd_model = r#"{"input":2.0,"output":50.0,"cacheRead":6000.0,"cacheWrite":10.0,"cacheWrite1h":5.0,"reasoning":1.5,"total":6067.0}"#;
    assert_eq!(kept, [(4_000_001_860_000.0, of_an_odd_model.into(), true), (4_000_001_980_000.0, "{torn".into(), false)], "the second one's model is known");
}

/// Whether a store of schema 4 with these changes keeps its amounts.
fn keeps_amounts(changes: &str) -> bool {
    let dir = tempfile::tempdir().unwrap();
    let path = path_in(&dir);
    drop(of_schema_4(&path, changes));
    let store = open(&path);
    let left: Option<String> = store.conn.query_row("SELECT (SELECT value FROM meta WHERE key = 'ledger.count_sum')", [], |r| r.get(0)).unwrap();
    assert_eq!(left, None, "nobody asks for it any more");
    let kept = "SELECT COUNT(level), COUNT(unexplained), COUNT(before_base), COUNT(*), SUM(own_at) FROM account";
    let kept: (i64, i64, i64, i64, f64) = store.conn.query_row(kept, [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))).unwrap();
    assert_eq!((kept.3, kept.4), (2, 8_000_005_640_000.0), "the dates stay in any case");
    assert!([(0, 0, 0), (1, 1, 1)].contains(&(kept.0, kept.1, kept.2)), "{kept:?}");
    kept.0 == 1
}

#[test]
fn amounts_stay_only_where_no_build_booked_that_kept_none() {
    let sum = |value: &str| format!("UPDATE meta SET value = '{value}' WHERE key = 'ledger.count_sum';");
    assert!(keeps_amounts(""));
    assert!(keeps_amounts(TORN), "a bucket that cannot be read was counted with the others");
    assert!(keeps_amounts(&format!("DELETE FROM bucket; {}", sum("0"))));
    for doubt in [&sum("10"), &sum("12"), &sum("eleven"), "DELETE FROM meta WHERE key = 'ledger.count_sum';", "UPDATE bucket SET count = 'two' WHERE count = 2;", "DELETE FROM bucket WHERE session = 2;"] {
        assert!(!keeps_amounts(doubt), "{doubt}");
    }
}

/// As release 0.38.9 leaves it.
#[test]
fn a_store_from_before_the_accounts_gets_all_tables_and_keeps_its_figures() {
    let dir = tempfile::tempdir().unwrap();
    let path = path_in(&dir);
    let older = of_schema_4(&path, "DROP TABLE account; DROP TABLE run; DROP TABLE set_aside; DROP TABLE correction; DROP TABLE unread_end; DELETE FROM meta WHERE key = 'ledger.count_sum';");
    let calls = calls_of_schema_4(&older);
    let buckets = |conn: &Connection| -> Vec<String> {
        let mut rows = conn.prepare("SELECT session || start || model || tokens || count || calls || first_at || last_at || place FROM bucket ORDER BY 1").unwrap();
        let rows = rows.query_map([], |r| r.get(0)).unwrap().map(rusqlite::Result::unwrap).collect();
        rows
    };
    // Only the keys of each place are renamed.
    let renamed = |mut row: String| {
        for (then, now) in [("\"workspaceId\":", "\"projectId\":"), ("\"workspaceName\":", "\"projectName\":"), ("\"workspaceCwd\":", "\"projectCwd\":")] {
            row = row.replace(then, now);
        }
        row
    };
    let before: Vec<String> = buckets(&older).into_iter().map(renamed).collect();
    drop(older);
    let store = open(&path);
    let contents = store.load().unwrap().1;
    assert_eq!((buckets(&store.conn), calls_of(&store, &contents)), (before, calls));
    let accounts: Vec<_> = contents.sessions.values().flat_map(|spent| spent.accounts.values()).map(|account| (account.last.is_some(), account.amounts)).collect();
    assert_eq!((accounts, contents.held_back, contents.corrections.size()), (vec![(true, None); 2], 0, 0));
    let owed: Vec<_> = contents.ends.values().map(|end| (end.place.pane_id.as_str(), end.file.as_deref())).collect();
    assert_eq!(owed, [("pane-2", None); 2], "the end of each session with usage, in the pane it was last in");
}

/// It holds what this build changed, so it is none to go back to before an
/// update with.
#[test]
fn a_copy_from_before_a_repair_is_none_from_before_an_update() {
    let dir = tempfile::tempdir().unwrap();
    let path = path_in(&dir);
    let mut store = seen(&path);
    assert_eq!(copy_before_a_repair(&path), Ok("usage.sqlite.before-repair.bak".into()));
    assert_eq!(copy_before_a_repair(&path), Ok("usage.sqlite.before-repair.bak".into()), "it is the same still");
    book(&mut store, vec![call("a", AT, 1.0)]);
    assert_eq!(copy_before_a_repair(&path), Ok("usage.sqlite.before-repair.2.bak".into()));
    assert_eq!(see_to_a_copy(&path), Ok("usage.sqlite.v6.bak".into()));
}

/// Killed between its name and the end: the copy lies there twice.
#[test]
fn a_copy_that_is_only_looked_for_is_rid_of_its_second_name_too() {
    let dir = tempfile::tempdir().unwrap();
    let path = path_in(&dir);
    drop(seen(&path));
    let name = see_to_a_copy(&path).unwrap();
    let (copy, left) = (dir.path().join(&name), dir.path().join(format!("{name}.tmp")));
    std::fs::copy(&copy, &left).unwrap();
    assert_eq!(see_to_a_copy(&path), Ok(name.clone()));
    assert_eq!((left.exists(), copies(&dir)), (false, vec![name.clone()]));
    // One that cannot be removed does not make the copy none.
    std::fs::create_dir(&left).unwrap();
    assert_eq!(see_to_a_copy(&path), Ok(name));
}

#[test]
fn a_store_written_to_after_its_copy_is_copied_again() {
    let dir = tempfile::tempdir().unwrap();
    let path = path_in(&dir);
    let other = older(&path);
    let times = Cell::new(0);
    let conn = connect(&path, false).unwrap();
    let changed = migrated(&conn, &path, MADE, |path, label| {
        let kept = keep_copy(path, label);
        times.set(times.get() + 1);
        if times.get() == 1 {
            add(&other, "b");
        }
        kept
    });
    assert_eq!((changed, times.get()), (Ok(Some(dir.path().join("usage.sqlite.v4.2.bak"))), 2));
    assert_eq!(copies(&dir), ["usage.sqlite.v4.2.bak", "usage.sqlite.v4.bak"]);
    assert_eq!(sessions(&dir.path().join("usage.sqlite.v4.2.bak")), 2, "the copy it was changed on holds all of it");
}

#[test]
fn a_store_that_is_never_left_alone_stays_as_it_is() {
    let dir = tempfile::tempdir().unwrap();
    let path = path_in(&dir);
    let other = older(&path);
    let times = Cell::new(0);
    let conn = connect(&path, false).unwrap();
    let changed = migrated(&conn, &path, MADE, |path, label| {
        let kept = keep_copy(path, label);
        times.set(times.get() + 1);
        add(&other, &format!("later-{}", times.get()));
        kept
    });
    assert_eq!(changed.unwrap_err().code, TroubleCode::Refused);
    assert_eq!((times.get(), schema_of(&conn)), (TRIES, 4));
}

/// It has no place for a booking: with nothing changed, the batches wait.
#[test]
fn without_a_good_copy_nothing_is_changed_and_it_is_said_why() {
    let no_room = NotKept::NoRoom { needed: 20, free: 10 };
    let differs = NotKept::Differs(Difference::Rows { table: "call".into(), left: 2, right: 1 });
    for (schema, why, told) in [(4, no_room.clone(), TroubleCode::Full), (4, differs, TroubleCode::Refused), (3, no_room, TroubleCode::Full)] {
        let dir = tempfile::tempdir().unwrap();
        let path = path_in(&dir);
        older(&path).pragma_update(None, "user_version", schema).unwrap();
        let before = fs::read(&path).unwrap();
        let conn = connect(&path, false).unwrap();
        let waits = migrated(&conn, &path, MADE, |_, label| {
            assert_eq!(label, format!("v{schema}"));
            Err(why.clone())
        });
        assert_eq!(waits.unwrap_err().code, told);
        assert_eq!((schema_of(&conn), fs::read(&path).unwrap() == before), (schema, true));
    }
}

#[test]
fn a_newer_builds_store_is_not_touched() {
    let dir = tempfile::tempdir().unwrap();
    let path = path_in(&dir);
    older(&path).pragma_update(None, "user_version", SCHEMA_VERSION + 1).unwrap();
    let Err(trouble) = prepare(&path, &no_prices(), 1, MADE) else { panic!("it was opened") };
    assert_eq!((trouble.code, copies(&dir)), (TroubleCode::Newer, vec![]));
}

#[test]
fn the_log_of_before_the_store_does_not_stand_in_its_way() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("usage-history.2.jsonl.bak"), "{}").unwrap();
    assert!(prepare(&path_in(&dir), &no_prices(), 1, MADE).is_ok());
}

#[test]
fn a_copy_is_made_only_where_there_is_none_of_ours() {
    let dir = tempfile::tempdir().unwrap();
    let path = path_in(&dir);
    drop(seen(&path));
    // What a restore put aside is none.
    fs::write(dir.path().join("usage.sqlite.1.bak"), "put aside").unwrap();
    assert_eq!(see_to_a_copy(&path), Ok("usage.sqlite.v6.bak".into()));
    let copy = dir.path().join("usage.sqlite.v6.bak");
    assert_eq!((copies(&dir), compare(&path, &copy)), (vec!["usage.sqlite.1.bak".into(), "usage.sqlite.v6.bak".into()], Ok(None)));
    // Any age will do, of an older schema too.
    fs::rename(&copy, dir.path().join("usage.sqlite.v3.bak")).unwrap();
    book(&mut open(&path), vec![call("a", AT, 1.0)]);
    assert_eq!(see_to_a_copy(&path), Ok("usage.sqlite.v3.bak".into()));
    assert_eq!(copies(&dir), ["usage.sqlite.1.bak", "usage.sqlite.v3.bak"]);
}

#[test]
fn a_copy_that_cannot_be_made_says_why() {
    let dir = tempfile::tempdir().unwrap();
    assert!(matches!(see_to_a_copy(&path_in(&dir)), Err(NoBackup::Refused { .. })), "there is no store");
}

/// The repair may never be asked for again, and the copy is as large as the
/// store.
#[test]
fn a_copy_before_a_repair_that_was_killed_half_made_goes_with_the_next_start() {
    let dir = tempfile::tempdir().unwrap();
    let path = path_in(&dir);
    drop(seen(&path));
    for kept in [None, Some("usage.sqlite.before-repair.bak")] {
        let next = match kept {
            None => "usage.sqlite.before-repair.bak.tmp",
            Some(name) => {
                assert_eq!(copy_before_a_repair(&path), Ok(name.into()));
                // Killed between its name and the end, and once more later.
                std::fs::write(dir.path().join(format!("{name}.tmp")), "its second name").unwrap();
                "usage.sqlite.before-repair.2.bak.tmp"
            }
        };
        for suffix in ["", "-journal"] {
            std::fs::write(dir.path().join(format!("{next}{suffix}")), "half").unwrap();
        }
        drop(open(&path));
        assert_eq!(sessions(&path), 1);
        let left = std::fs::read_dir(dir.path()).unwrap().map(|file| file.unwrap().file_name().into_string().unwrap());
        assert_eq!(left.filter(|name| name.contains(".tmp")).collect::<Vec<_>>(), Vec::<String>::new());
        assert_eq!(copies(&dir), Vec::from_iter(kept));
    }
}
