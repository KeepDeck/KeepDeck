//! Kept copies of real databases, in temporary folders.

use std::fs::{self, File};
use std::path::{Path, PathBuf};

use keepdeck_sqlite::{compare, keep_copy, Error, NotKept};
use rusqlite::Connection;

fn database(dir: &Path) -> (Connection, PathBuf) {
    let path = dir.join("usage.sqlite");
    let conn = Connection::open(&path).unwrap();
    conn.execute_batch("PRAGMA journal_mode = WAL; PRAGMA wal_autocheckpoint = 0; CREATE TABLE t (n); INSERT INTO t VALUES (1);").unwrap();
    (conn, path)
}

fn kept_in(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir).unwrap().map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned()).collect();
    names.retain(|name| name.contains(".v4."));
    names.sort();
    names
}

#[test]
fn a_kept_copy_is_the_database_and_is_made_once() {
    let dir = tempfile::tempdir().unwrap();
    let (conn, path) = database(dir.path());
    let first = keep_copy(&path, "v4").unwrap();
    assert_eq!(first, dir.path().join("usage.sqlite.v4.bak"));
    assert_eq!(compare(&path, &first), Ok(None), "with what is only in the log");
    assert_eq!(keep_copy(&path, "v4").unwrap(), first, "an attempt cut short after it goes on with it");
    conn.execute("INSERT INTO t VALUES (2)", []).unwrap();
    assert_eq!(keep_copy(&path, "v4").unwrap(), dir.path().join("usage.sqlite.v4.2.bak"));
    assert_eq!(Connection::open(&first).unwrap().query_row("SELECT count(*) FROM t", [], |row| row.get(0)), Ok(1), "never written over");
}

#[test]
fn a_copy_named_by_an_attempt_that_was_killed_right_after_stands_there_once() {
    let dir = tempfile::tempdir().unwrap();
    let (_conn, path) = database(dir.path());
    let kept = keep_copy(&path, "v4").unwrap();
    fs::hard_link(&kept, dir.path().join("usage.sqlite.v4.bak.tmp")).unwrap();
    assert_eq!(keep_copy(&path, "v4").unwrap(), kept);
    assert_eq!(kept_in(dir.path()), ["usage.sqlite.v4.bak"]);
    assert_eq!(compare(&path, &kept), Ok(None));
}

#[test]
fn what_is_no_sound_copy_keeps_its_name_and_is_not_relied_on() {
    let dir = tempfile::tempdir().unwrap();
    let (_conn, path) = database(dir.path());
    fs::write(dir.path().join("usage.sqlite.v4.bak"), "torn").unwrap();
    // A half-made one of an attempt that was killed.
    fs::write(dir.path().join("usage.sqlite.v4.2.bak.tmp"), "half").unwrap();
    assert_eq!(keep_copy(&path, "v4").unwrap(), dir.path().join("usage.sqlite.v4.2.bak"));
    assert_eq!(kept_in(dir.path()), ["usage.sqlite.v4.2.bak", "usage.sqlite.v4.bak"]);
    assert_eq!(fs::read(dir.path().join("usage.sqlite.v4.bak")).unwrap(), b"torn");
}

#[test]
fn without_room_for_it_twice_nothing_is_begun() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("usage.sqlite");
    fs::write(&path, "").unwrap();
    // A log that says it is large and takes no room.
    let log = keepdeck_sqlite::free_space(dir.path()).unwrap() / 2 + (1 << 34);
    File::create(dir.path().join("usage.sqlite-wal")).unwrap().set_len(log).unwrap();
    let Err(NotKept::NoRoom { needed, free }) = keep_copy(&path, "v4") else { panic!("there is no room") };
    assert_eq!(needed, 2 * log);
    assert!(free < needed);
    assert_eq!(kept_in(dir.path()), [""; 0]);
}

#[test]
fn a_database_that_cannot_be_copied_leaves_nothing_behind() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("usage.sqlite");
    fs::write(&path, "no database, and long enough to be told from an empty one".repeat(20)).unwrap();
    assert!(matches!(keep_copy(&path, "v4"), Err(NotKept::Failed(Error::NotADatabase { .. }))));
    assert_eq!(kept_in(dir.path()), [""; 0]);
}

/// Killed while it is written: SQLite's own files of it are left with it.
#[test]
fn a_half_made_copy_is_made_anew_and_nothing_of_it_stays() {
    let dir = tempfile::tempdir().unwrap();
    let (_conn, path) = database(dir.path());
    for suffix in ["", "-wal", "-shm", "-journal"] {
        fs::write(dir.path().join(format!("usage.sqlite.v4.bak.tmp{suffix}")), "half").unwrap();
    }
    let kept = keep_copy(&path, "v4").unwrap();
    let left = fs::read_dir(dir.path()).unwrap().map(|file| file.unwrap().file_name().into_string().unwrap()).filter(|name| name.contains(".tmp"));
    assert_eq!(left.collect::<Vec<_>>(), Vec::<String>::new());
    assert_eq!(compare(&path, &kept), Ok(None));
}
