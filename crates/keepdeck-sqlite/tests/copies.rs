//! Copies of real databases in temporary folders: taken in use, checked,
//! compared, named.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use keepdeck_sqlite::{check, compare, copy, free_space, place_copy, verdict, Depth, Difference, Error, Step};
use rusqlite::Connection;
use tempfile::TempDir;

/// A database in use, its writes still only in the write-ahead log.
fn in_use(dir: &Path) -> (Connection, PathBuf) {
    let path = dir.join("ledger.db");
    let conn = Connection::open(&path).unwrap();
    conn.execute_batch(
        "PRAGMA journal_mode = WAL;
         PRAGMA wal_autocheckpoint = 0;
         PRAGMA user_version = 4;
         CREATE TABLE call (id TEXT PRIMARY KEY, tokens REAL, note BLOB) WITHOUT ROWID;
         CREATE TABLE event (name TEXT COLLATE NOCASE, tokens);
         CREATE INDEX event_name ON event (name);
         INSERT INTO call VALUES ('a', 1.5, x'00ff'), ('b', NULL, NULL);
         INSERT INTO event VALUES ('turn', 1), ('turn', 1), ('stop', 2);",
    )
    .unwrap();
    (conn, path)
}

/// The database, and a copy of it `change` was made to.
fn copied(change: &str) -> (TempDir, PathBuf, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let (_conn, path) = in_use(dir.path());
    let to = dir.path().join("copy.db");
    copy(&path, &to).unwrap();
    Connection::open(&to).unwrap().execute_batch(change).unwrap();
    (dir, path, to)
}

#[test]
fn what_is_only_in_the_log_is_in_the_copy_and_the_database_stays_in_use() {
    let dir = tempfile::tempdir().unwrap();
    let (conn, path) = in_use(dir.path());
    // The main file alone holds none of it.
    let bare = dir.path().join("bare.db");
    std::fs::copy(&path, &bare).unwrap();
    assert!(Connection::open(&bare).unwrap().prepare("SELECT * FROM call").is_err());
    let to = dir.path().join("copy.db");
    // A half-made one an earlier attempt left is written over.
    std::fs::write(&to, b"half a copy").unwrap();
    copy(&path, &to).unwrap();
    check(&to, Depth::Quick).unwrap();
    check(&to, Depth::Full).unwrap();
    assert_eq!(compare(&path, &to).unwrap(), None);
    conn.execute("INSERT INTO call VALUES ('c', 2, NULL)", []).unwrap();
    assert_eq!(compare(&path, &to).unwrap(), Some(Difference::Rows { table: "call".into(), left: 3, right: 2 }));
}

#[test]
fn a_copy_that_differs_in_anything_is_told_from_the_database() {
    let content = |table: &str| Some(Difference::Content { table: table.into() });
    let rows = |table: &str, left, right| Some(Difference::Rows { table: table.into(), left, right });
    let cases = [
        ("a value", "UPDATE call SET tokens = 1.6 WHERE id = 'a'", content("call")),
        ("a value gone", "UPDATE call SET note = NULL WHERE id = 'a'", content("call")),
        ("a table emptied", "DELETE FROM event", rows("event", 3, 0)),
        ("a row missing", "DELETE FROM call WHERE id = 'b'", rows("call", 2, 1)),
        ("a row repeated", "INSERT INTO event VALUES ('stop', 2)", rows("event", 3, 4)),
        // As many rows, and the same ones: only how often each is there.
        ("another row repeated", "DELETE FROM event WHERE rowid = 1; INSERT INTO event VALUES ('stop', 2)", content("event")),
        // Equal to SQLite, and not the same.
        ("a letter's case", "UPDATE event SET name = 'STOP' WHERE name = 'stop'", content("event")),
        ("a number's type", "UPDATE event SET tokens = 2.0 WHERE name = 'stop'", content("event")),
        ("the schema's number", "PRAGMA user_version = 5", Some(Difference::SchemaNumber { left: 4, right: 5 })),
        ("a table more", "CREATE TABLE account (id)", Some(Difference::Schema { name: "account".into() })),
        ("an index less", "DROP INDEX event_name", Some(Difference::Schema { name: "event_name".into() })),
        ("nothing", "", None),
    ];
    for (what, change, expected) in cases {
        let (_dir, path, to) = copied(change);
        assert_eq!(compare(&path, &to).unwrap(), expected, "{what}");
        assert_eq!(compare(&to, &path).unwrap().is_some(), expected.is_some(), "{what}, the other way round");
    }
}

#[test]
fn what_a_virtual_table_holds_is_compared_too() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("board.db");
    let conn = Connection::open(&path).unwrap();
    conn.execute_batch("CREATE VIRTUAL TABLE words USING fts5(body); INSERT INTO words VALUES ('one two');").unwrap();
    let to = dir.path().join("copy.db");
    copy(&path, &to).unwrap();
    assert_eq!(compare(&path, &to).unwrap(), None);
    conn.execute("UPDATE words SET body = 'one six'", []).unwrap();
    assert!(matches!(compare(&path, &to).unwrap(), Some(Difference::Content { .. } | Difference::Rows { .. })));
}

#[test]
fn a_file_that_is_not_there_is_never_opened_to_read_and_never_made() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tasks-1.db");
    let to = dir.path().join("copy.db");
    let (_conn, there) = in_use(dir.path());
    for outcome in [check(&path, Depth::Quick), copy(&path, &to), compare(&path, &there).map(|_| ()), compare(&there, &path).map(|_| ())] {
        match outcome {
            Err(Error::Refused { step, path: named, detail }) => {
                assert_eq!((step, named), (Step::OpenToRead, path.clone()));
                assert!(!detail.is_empty(), "in the system's own words");
            }
            other => panic!("expected the disk's refusal, got {other:?}"),
        }
    }
    assert!(!path.exists());
    assert!(!to.exists());
}

#[test]
fn no_database_a_damaged_one_a_held_one_and_one_not_to_be_read_are_told_apart() {
    let dir = tempfile::tempdir().unwrap();
    let garbage = dir.path().join("garbage.db");
    std::fs::write(&garbage, b"garbage that is not sqlite at all, for sure").unwrap();
    assert!(matches!(check(&garbage, Depth::Quick), Err(Error::NotADatabase { .. })));
    assert!(matches!(copy(&garbage, &dir.path().join("copy.db")), Err(Error::NotADatabase { .. })));

    // A database whose second page is overwritten.
    let damaged = dir.path().join("damaged.db");
    Connection::open(&damaged).unwrap().execute_batch("CREATE TABLE a (b); INSERT INTO a VALUES (1);").unwrap();
    let mut bytes = std::fs::read(&damaged).unwrap();
    bytes[4096..4196].fill(0xff);
    std::fs::write(&damaged, bytes).unwrap();
    assert!(matches!(check(&damaged, Depth::Quick), Err(Error::Damaged { .. })));

    let held = dir.path().join("held.db");
    let holder = Connection::open(&held).unwrap();
    holder.execute_batch("CREATE TABLE a (b); BEGIN EXCLUSIVE;").unwrap();
    assert_eq!(check(&held, Depth::Quick), Err(Error::Busy));
    holder.execute_batch("ROLLBACK").unwrap();
    check(&held, Depth::Quick).unwrap();

    drop(holder);
    std::fs::set_permissions(&held, std::fs::Permissions::from_mode(0o000)).unwrap();
    assert!(matches!(check(&held, Depth::Quick), Err(Error::Io { .. })));
}

#[test]
fn only_a_full_check_finds_an_index_that_does_not_say_what_its_table_says() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ledger.db");
    let conn = Connection::open(&path).unwrap();
    conn.execute_batch("CREATE TABLE a (b, c); CREATE INDEX a_b ON a (b); INSERT INTO a VALUES (1, 8), (2, 9);").unwrap();
    // The index filled from one column, and declared over the other.
    conn.execute_batch(
        "PRAGMA writable_schema = ON;
         UPDATE sqlite_schema SET sql = 'CREATE INDEX a_b ON a (c)' WHERE name = 'a_b';
         PRAGMA writable_schema = RESET;",
    )
    .unwrap();
    drop(conn);
    check(&path, Depth::Quick).unwrap();
    assert!(matches!(check(&path, Depth::Full), Err(Error::Damaged { .. })));
}

#[test]
fn a_check_s_first_line_is_sound_only_when_it_says_so() {
    assert_eq!(verdict(Some("ok")), Ok(()));
    assert_eq!(verdict(Some("page 3")), Err(Error::Damaged { detail: "page 3".into() }));
    assert!(matches!(verdict(None), Err(Error::Damaged { .. })));
}

#[test]
fn a_copy_takes_its_name_only_where_nothing_stands() {
    let dir = tempfile::tempdir().unwrap();
    let (built, name) = (dir.path().join("built.tmp"), dir.path().join("ledger.db.v4.bak"));
    std::fs::write(&built, b"the first").unwrap();
    place_copy(&built, &name).unwrap();
    assert!(!built.exists());
    std::fs::write(&built, b"the second").unwrap();
    assert!(matches!(place_copy(&built, &name), Err(Error::Refused { step: Step::PlaceCopy, path, .. }) if path == name));
    assert_eq!(std::fs::read(&name).unwrap(), b"the first", "never written over");
    assert!(!built.exists(), "one refused is not left lying about");
}

#[test]
fn a_disk_says_how_much_room_it_has_and_a_place_that_is_not_there_does_not() {
    let dir = tempfile::tempdir().unwrap();
    assert!(free_space(dir.path()).unwrap() > 0);
    let gone = dir.path().join("gone");
    assert!(matches!(free_space(&gone), Err(Error::Refused { step: Step::FreeSpace, path, .. }) if path == gone));
}
