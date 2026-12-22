//! The checked migration on real files.

use super::super::fixtures::*;
use super::*;
use keepdeck_sqlite::{compare, Difference};
use std::cell::Cell;
use std::path::PathBuf;

/// A store as an older build leaves it, with one session.
fn older(path: &Path) -> Connection {
    let mut conn = Connection::open(path).unwrap();
    conn.pragma_update(None, "journal_mode", "WAL").unwrap();
    let tx = conn.transaction().unwrap();
    migrations::to_current(&tx, 0, MADE).unwrap();
    tx.commit().unwrap();
    add(&conn, "a");
    conn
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
    let store = open(&path_in(&dir));
    assert_eq!(missing(&store.conn), Ok(Vec::new()));
    let mode: String = store.conn.query_row("PRAGMA journal_mode", [], |r| r.get(0)).unwrap();
    assert_eq!((mode.as_str(), copies(&dir)), ("wal", vec![]));
}

#[test]
fn an_older_builds_store_is_copied_whole_before_it_is_changed_and_only_once() {
    let dir = tempfile::tempdir().unwrap();
    let path = path_in(&dir);
    // Still open, as it is while that build runs: part of it is in its log.
    let _older = older(&path);
    let as_it_was = dir.path().join("as-it-was");
    keepdeck_sqlite::copy(&path, &as_it_was).unwrap();
    let store = open(&path);
    assert_eq!(missing(&store.conn), Ok(Vec::new()));
    assert_eq!(copies(&dir), ["usage.sqlite.v4.bak"]);
    assert_eq!(compare(&as_it_was, &dir.path().join("usage.sqlite.v4.bak")), Ok(None));
    let version: i64 = store.conn.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
    assert_eq!(version, 4, "older builds go on opening it");
    drop(store);
    drop(open(&path));
    assert_eq!(copies(&dir), ["usage.sqlite.v4.bak"]);
}

/// Each table is looked for by itself, so a later build adds its own to a
/// store this one brought up.
#[test]
fn a_table_that_is_missing_is_added_and_the_others_keep_what_they_hold() {
    let dir = tempfile::tempdir().unwrap();
    let path = path_in(&dir);
    let mut store = seen(&path);
    book(&mut store, vec![total(AT, 130.0)]);
    store.conn.execute_batch("DROP TABLE set_aside; DROP TABLE correction;").unwrap();
    let before = store.load().unwrap().1;
    assert!(before.sessions[&session()].accounts.values().all(|account| account.amounts.is_some()));
    drop(store);
    let store = open(&path);
    assert_eq!((missing(&store.conn), copies(&dir)), (Ok(Vec::new()), vec!["usage.sqlite.v4.bak".into()]));
    let now = store.load().unwrap().1;
    assert_eq!((&now.sessions[&session()].accounts, output(&now)), (&before.sessions[&session()].accounts, 130.0));
}

/// It holds what this build changed, so it is none to go back to an older
/// build with.
#[test]
fn a_copy_from_before_a_repair_is_none_from_before_an_update() {
    let dir = tempfile::tempdir().unwrap();
    let path = path_in(&dir);
    let mut store = seen(&path);
    assert_eq!(copy_before_a_repair(&path), Ok("usage.sqlite.before-repair.bak".into()));
    assert_eq!(copy_before_a_repair(&path), Ok("usage.sqlite.before-repair.bak".into()), "it is the same still");
    book(&mut store, vec![call("a", AT, 1.0)]);
    assert_eq!(copy_before_a_repair(&path), Ok("usage.sqlite.before-repair.2.bak".into()));
    assert_eq!(see_to_a_copy(&path), Ok("usage.sqlite.v4.bak".into()));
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
    let mut conn = connect(&path, false).unwrap();
    let limited = migrated(&mut conn, &path, MADE, |path, label| {
        let kept = keep_copy(path, label);
        times.set(times.get() + 1);
        if times.get() == 1 {
            add(&other, "b");
        }
        kept
    });
    assert_eq!((limited, times.get()), (Ok(None), 2));
    assert_eq!(copies(&dir), ["usage.sqlite.v4.2.bak", "usage.sqlite.v4.bak"]);
    assert_eq!(sessions(&dir.path().join("usage.sqlite.v4.2.bak")), 2, "the copy it was changed on holds all of it");
}

#[test]
fn a_store_that_is_never_left_alone_stays_as_it_is() {
    let dir = tempfile::tempdir().unwrap();
    let path = path_in(&dir);
    let other = older(&path);
    let times = Cell::new(0);
    let mut conn = connect(&path, false).unwrap();
    let limited = migrated(&mut conn, &path, MADE, |path, label| {
        let kept = keep_copy(path, label);
        times.set(times.get() + 1);
        add(&other, &format!("later-{}", times.get()));
        kept
    });
    assert!(matches!(limited, Ok(Some(NoBackup::Refused { .. }))), "{limited:?}");
    assert_eq!((times.get(), missing(&conn).unwrap().len()), (TRIES, TABLES.len()));
}

#[test]
fn without_a_good_copy_nothing_is_changed_and_it_is_said_why() {
    let no_room = NotKept::NoRoom { needed: 20, free: 10 };
    let differs = NotKept::Differs(Difference::Rows { table: "call".into(), left: 2, right: 1 });
    for (why, told) in [(no_room, NoBackup::Space { needed: 20, free: 10 }), (differs, NoBackup::Unsound)] {
        let dir = tempfile::tempdir().unwrap();
        let path = path_in(&dir);
        drop(older(&path));
        let mut conn = connect(&path, false).unwrap();
        assert_eq!(migrated(&mut conn, &path, MADE, |_, _| Err(why.clone())), Ok(Some(told)));
        assert_eq!(missing(&conn).unwrap().len(), TABLES.len());
        // The next start tries again.
        assert_eq!(migrated(&mut conn, &path, MADE, |_, _| Ok(PathBuf::new())), Ok(None));
    }
}

/// It has no place for a booking: with nothing changed, the batches wait.
#[test]
fn a_store_of_an_older_schema_waits_for_its_copy() {
    let dir = tempfile::tempdir().unwrap();
    let path = path_in(&dir);
    drop(older(&path));
    let mut conn = connect(&path, false).unwrap();
    conn.pragma_update(None, "user_version", 3).unwrap();
    let waits = migrated(&mut conn, &path, MADE, |_, label| {
        assert_eq!(label, "v3");
        Err(NotKept::NoRoom { needed: 20, free: 10 })
    });
    assert_eq!(waits.unwrap_err().code, TroubleCode::Full);
    assert_eq!(missing(&conn).unwrap().len(), TABLES.len());
}

#[test]
fn a_newer_builds_store_is_not_touched() {
    let dir = tempfile::tempdir().unwrap();
    let path = path_in(&dir);
    older(&path).pragma_update(None, "user_version", 5).unwrap();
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
    assert_eq!(see_to_a_copy(&path), Ok("usage.sqlite.v4.bak".into()));
    let copy = dir.path().join("usage.sqlite.v4.bak");
    assert_eq!((copies(&dir), compare(&path, &copy)), (vec!["usage.sqlite.1.bak".into(), "usage.sqlite.v4.bak".into()], Ok(None)));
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
