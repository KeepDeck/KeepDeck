//! The restore on real files. A kill is the files as they lie after it: the
//! next start finds nothing else.

use super::super::fixtures::*;
use super::super::schema::prepare;
use super::super::store::Store;
use super::*;
use crate::domain::ledger::{Trouble, TroubleCode};
use tempfile::TempDir;

const BACKUP: &str = "usage.sqlite.v4.bak";

/// A store of 100, a backup of it, and 30 more in the store, still in its log
/// alone: as an app leaves it that was killed.
fn home() -> TempDir {
    let made = tempfile::tempdir().unwrap();
    let mut store = seen(&path_in(&made));
    book(&mut store, vec![call("a", AT, 100.0)]);
    copy(&path_in(&made), &made.path().join(BACKUP)).unwrap();
    store.conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE)").unwrap();
    book(&mut store, vec![call("b", AT + 1.0, 30.0)]);
    let dir = tempfile::tempdir().unwrap();
    for name in names(&made) {
        fs::copy(made.path().join(&name), dir.path().join(&name)).unwrap();
    }
    dir
}

/// The restore of a backup, none having been cut short before it.
fn put(dir: &TempDir, backup: &str) -> std::result::Result<Restored, NotRestored> {
    let answer = restore(dir.path(), Path::new(backup));
    assert_eq!(answer.ended, None);
    answer.outcome
}

fn names(dir: &TempDir) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir.path()).unwrap().map(|file| file.unwrap().file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    names
}

/// Output tokens in the store of that name.
fn holds(dir: &TempDir, name: &str) -> f64 {
    output(&Store::open(&dir.path().join(name), 1).unwrap().load().unwrap().1)
}

fn is_the_backup(dir: &TempDir) -> bool {
    compare(&dir.path().join(BACKUP), &path_in(dir)) == Ok(None)
}

/// A start of the app.
fn started(dir: &TempDir) -> std::result::Result<Option<PathBuf>, Trouble> {
    prepare(&path_in(dir), &no_prices(), 1, MADE).map(|(_, copy)| copy)
}

/// The copy of the backup named, as a restore that was killed leaves it, and
/// `moved` of the store's three files aside.
fn killed(dir: &TempDir, moved: usize) {
    let store = path_in(dir);
    fs::copy(dir.path().join(BACKUP), staged(&store, 1)).unwrap();
    for suffix in ["", "-wal", "-shm"].iter().take(moved) {
        let of = |path: &Path| PathBuf::from(format!("{}{suffix}", path.display()));
        fs::rename(of(&store), of(&aside(&store, 1))).unwrap();
    }
}

fn spoil(path: &Path) {
    fs::write(path, "the disk changed this copy after it was checked, and nothing of what it says now is a database any more, not even its head").unwrap();
}

/// Its last write was so many ms after the epoch.
fn date(file: &Path, ms: u64) {
    fs::File::options().write(true).open(file).unwrap().set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_millis(ms)).unwrap();
}

fn listed_at(dir: &TempDir, name: &str) -> f64 {
    backups(dir.path()).unwrap().into_iter().find(|backup| backup.name == name).expect("it is listed").at
}

#[test]
fn the_backup_takes_the_stores_place_and_the_store_is_kept_whole() {
    let dir = home();
    date(&dir.path().join(BACKUP), 1_000_000_000_123);
    let restored = put(&dir, BACKUP).unwrap();
    assert_eq!(restored, Restored { aside: Some(dir.path().join("usage.sqlite.aside.1.bak")), since: Some(1) });
    assert!(is_the_backup(&dir));
    assert_eq!((holds(&dir, "usage.sqlite"), holds(&dir, "usage.sqlite.aside.1.bak")), (100.0, 130.0), "with what was only in its log");
    // And back again, from the set aside.
    let back = put(&dir, "usage.sqlite.aside.1.bak").unwrap();
    assert_eq!((back.aside, back.since), (Some(dir.path().join("usage.sqlite.aside.2.bak")), None), "it holds less than what it went back to");
    assert_eq!(listed_at(&dir, "usage.sqlite.aside.2.bak"), 1_000_000_000_123.0, "nothing was written to it since the backup");
    assert_eq!(holds(&dir, "usage.sqlite"), 130.0);
    assert_eq!(started(&dir), Ok(None));
}

#[test]
fn a_store_that_is_open_anywhere_is_not_touched() {
    let dir = home();
    let other = Connection::open(path_in(&dir)).unwrap();
    other.query_row("SELECT COUNT(*) FROM session", [], |row| row.get::<_, i64>(0)).unwrap();
    let before = names(&dir);
    assert_eq!(put(&dir, BACKUP), Err(NotRestored::InUse));
    assert_eq!(names(&dir), before);
    drop(other);
    assert!(put(&dir, BACKUP).is_ok());
}

#[test]
fn what_is_no_sound_history_is_refused_and_nothing_is_touched() {
    let dir = home();
    let written = |name: &str, sql: &str| Connection::open(dir.path().join(name)).unwrap().execute_batch(sql).unwrap();
    written("other.bak", "CREATE TABLE meta (key TEXT); PRAGMA user_version = 4;");
    let tables = "CREATE TABLE meta (key TEXT); CREATE TABLE session (id); CREATE TABLE bucket (count);";
    written("newer.bak", &format!("{tables} PRAGMA user_version = {};", SCHEMA_VERSION + 1));
    fs::write(dir.path().join("empty.bak"), "").unwrap();
    spoil(&dir.path().join("spoilt.bak"));
    let before = names(&dir);
    for name in ["other.bak", "newer.bak", "empty.bak", "spoilt.bak"] {
        assert_eq!(put(&dir, name), Err(NotRestored::NotSound), "{name}");
    }
    assert!(matches!(put(&dir, "none.bak"), Err(NotRestored::Backup(Error::Refused { .. }))));
    assert_eq!((names(&dir), holds(&dir, "usage.sqlite")), (before, 130.0));
}

#[test]
fn a_store_damaged_at_its_head_or_gone_is_what_a_restore_is_for() {
    let dir = home();
    spoil(&path_in(&dir));
    // Its log could stand in for the head.
    fs::remove_file(dir.path().join("usage.sqlite-wal")).unwrap();
    let restored = put(&dir, BACKUP).unwrap();
    assert_eq!((restored.aside.is_some(), restored.since, is_the_backup(&dir)), (true, None, true), "how much is lost cannot be told");

    let dir = home();
    for name in ["usage.sqlite", "usage.sqlite-wal", "usage.sqlite-shm"] {
        fs::remove_file(dir.path().join(name)).unwrap();
    }
    assert_eq!(started(&dir).unwrap_err().code, TroubleCode::Gone);
    assert_eq!(put(&dir, BACKUP), Ok(Restored { aside: None, since: None }));
    assert_eq!((started(&dir), holds(&dir, "usage.sqlite")), (Ok(None), 100.0));
}

#[test]
fn killed_in_the_middle_of_the_copy_the_store_is_the_old_one() {
    // SQLite's own files of the copy are left with it, or alone where the
    // start that removes them was killed as well.
    for left in [&["", "-journal"][..], &["", "-wal", "-shm"], &["-journal"]] {
        let dir = home();
        let store = fs::read(path_in(&dir)).unwrap();
        for suffix in left {
            fs::write(format!("{}{suffix}", beside(&path_in(&dir), HALF).display()), "half a copy").unwrap();
        }
        assert_eq!(finish(&path_in(&dir)), Ok(None));
        assert!(!names(&dir).iter().any(|name| name.contains("restoring")), "{left:?}: {:?}", names(&dir));
        assert_eq!(fs::read(path_in(&dir)).unwrap(), store, "not a byte of the store is changed");
        assert_eq!((started(&dir), holds(&dir, "usage.sqlite")), (Ok(None), 130.0));
    }
}

#[test]
fn killed_after_any_step_behind_the_check_the_next_start_ends_the_restore() {
    for moved in 0..=3 {
        let dir = home();
        killed(&dir, moved);
        assert_eq!(finish(&path_in(&dir)), Ok(Some(Ended { aside: Some(aside(&path_in(&dir), 1)) })), "{moved} files were aside");
        assert!(is_the_backup(&dir));
        assert_eq!(holds(&dir, "usage.sqlite.aside.1.bak"), 130.0, "{moved} files were aside, and all are under one number");
        assert_eq!((finish(&path_in(&dir)), started(&dir)), (Ok(None), Ok(None)), "once");
        // Or the command, given again.
        let dir = home();
        killed(&dir, moved);
        let restored = put(&dir, BACKUP).unwrap();
        assert_eq!(restored, Restored { aside: Some(aside(&path_in(&dir), 1)), since: Some(1) }, "{moved} files were aside");
        assert!(!aside(&path_in(&dir), 2).exists(), "it is not done a second time");
    }
}

#[test]
fn a_copy_the_disk_changed_never_takes_the_stores_place() {
    for moved in 0..=3 {
        let dir = home();
        killed(&dir, moved);
        spoil(&staged(&path_in(&dir), 1));
        for start in 1..=2 {
            assert_eq!(started(&dir), Ok(None), "{moved} files were aside, start {start}");
            assert_eq!(holds(&dir, "usage.sqlite"), 130.0, "{moved} files were aside, start {start}: the old store whole");
        }
        assert!(names(&dir).contains(&"usage.sqlite.damaged.1.bak".to_owned()));
        assert!(backups(dir.path()).unwrap().iter().all(|backup| !backup.name.contains("damaged")), "it is not offered");
    }
}

#[test]
fn a_backup_is_as_old_as_its_file() {
    let dir = home();
    let file = dir.path().join(BACKUP);
    date(&file, 4_000_000_000_123);
    let bytes = fs::metadata(&file).unwrap().len();
    assert_eq!(backups(dir.path()).unwrap(), [Backup { name: BACKUP.into(), bytes, at: 4_000_000_000_123.0, kind: Some(BackupKind::BeforeUpdate) }]);
}

/// One put there by hand, or by a build from before these names, is offered
/// and not guessed at.
#[test]
fn a_backup_says_how_it_came_to_be() {
    let dir = home();
    put(&dir, BACKUP).unwrap();
    for name in ["usage.sqlite.v3.2.bak", "usage.sqlite.before-repair.2.bak", "usage.sqlite.1.bak", "usage.sqlite.version-of-mine.bak"] {
        fs::write(dir.path().join(name), "a store").unwrap();
    }
    let kinds: Vec<_> = backups(dir.path()).unwrap().into_iter().map(|backup| (backup.name, backup.kind)).collect();
    let told = [
        ("usage.sqlite.1.bak", None),
        ("usage.sqlite.aside.1.bak", Some(BackupKind::ReplacedByRestore)),
        ("usage.sqlite.before-repair.2.bak", Some(BackupKind::BeforeRepair)),
        ("usage.sqlite.v3.2.bak", Some(BackupKind::BeforeUpdate)),
        (BACKUP, Some(BackupKind::BeforeUpdate)),
        ("usage.sqlite.version-of-mine.bak", None),
    ];
    assert_eq!(kinds, told.map(|(name, kind)| (name.to_owned(), kind)));
}

/// Whoever only holds a store leaves an empty log, of now.
#[test]
fn a_store_set_aside_is_as_old_as_its_log_if_that_holds_anything() {
    let dir = home();
    let aside = aside(&path_in(&dir), 1);
    let its_log = dir.path().join("usage.sqlite.aside.1.bak-wal");
    fs::write(&aside, "a store").unwrap();
    // The last: what the log said is in the store already.
    for (log, store_at, at) in [("", 1_000, 1_000.0), ("its last entries", 1_000, 2_000.0), ("its last entries", 3_000, 3_000.0)] {
        fs::write(&its_log, log).unwrap();
        date(&aside, store_at);
        date(&its_log, 2_000);
        assert_eq!(listed_at(&dir, "usage.sqlite.aside.1.bak"), at, "{log:?}, the store of {store_at}");
    }
}

#[test]
fn a_copy_of_no_use_brings_no_earlier_restores_store_back_and_makes_no_empty_one() {
    let dir = home();
    let store = path_in(&dir);
    set_aside_rest(&store, &aside(&store, 1)).unwrap();
    fs::remove_file(dir.path().join(BACKUP)).unwrap();
    spoil(&staged(&store, 2));
    for _ in 0..2 {
        let trouble = started(&dir).unwrap_err();
        assert_eq!((trouble.code, trouble.why.as_str()), (TroubleCode::Gone, "usage.sqlite.aside.1.bak, usage.sqlite.damaged.2.bak"));
        assert!(!store.exists());
    }
    // Without the earlier one, what is left of the copy is reason enough.
    for name in names(&dir).iter().filter(|name| name.contains("aside")) {
        fs::remove_file(dir.path().join(name)).unwrap();
    }
    assert_eq!((started(&dir).unwrap_err().code, store.exists()), (TroubleCode::Gone, false));
}

#[test]
fn a_store_an_older_build_made_in_between_is_kept_by_itself() {
    let dir = home();
    let store = path_in(&dir);
    killed(&dir, 3);
    // An older build knows nothing of the copy, and makes a store.
    let mut made = seen(&dir.path().join("made.sqlite"));
    book(&mut made, vec![call("c", AT, 7.0)]);
    drop(made);
    fs::rename(dir.path().join("made.sqlite"), &store).unwrap();
    assert_eq!(finish(&store), Ok(Some(Ended { aside: Some(aside(&store, 2)) })));
    assert!(is_the_backup(&dir));
    assert_eq!((holds(&dir, "usage.sqlite.aside.1.bak"), holds(&dir, "usage.sqlite.aside.2.bak")), (130.0, 7.0));
}

#[test]
fn a_start_waits_with_the_restore_while_an_older_build_has_the_store_open() {
    let dir = home();
    killed(&dir, 0);
    let older = Connection::open(path_in(&dir)).unwrap();
    older.query_row("SELECT COUNT(*) FROM session", [], |row| row.get::<_, i64>(0)).unwrap();
    assert_eq!(started(&dir).unwrap_err().code, TroubleCode::Busy);
    assert!(staged(&path_in(&dir), 1).exists() && !aside(&path_in(&dir), 1).exists());
    drop(older);
    assert_eq!(started(&dir), Ok(None));
    assert_eq!(holds(&dir, "usage.sqlite"), 100.0);
}

#[test]
fn a_restore_that_cannot_make_its_copy_leaves_everything_as_it_was() {
    use std::os::unix::fs::PermissionsExt;
    let dir = home();
    let before = names(&dir);
    let writable = |mode: u32| fs::set_permissions(dir.path(), fs::Permissions::from_mode(mode)).unwrap();
    writable(0o555);
    let outcome = put(&dir, BACKUP);
    writable(0o755);
    assert!(matches!(outcome, Err(NotRestored::Disk(_))), "{outcome:?}");
    assert_eq!((names(&dir), holds(&dir, "usage.sqlite")), (before, 130.0));
}

/// SQLite plays a journal it finds beside a database into it, and its own
/// check calls the result sound.
#[test]
fn a_change_cut_short_in_the_store_that_was_is_not_played_into_the_one_put_back() {
    let dir = tempfile::tempdir().unwrap();
    let store = path_in(&dir);
    let conn = Connection::open(&store).unwrap();
    // More than SQLite keeps in memory: the change reaches the file, and
    // what was there before it the journal, ahead of the commit.
    conn.execute_batch(
        "PRAGMA journal_mode = DELETE; PRAGMA cache_size = 5;
         CREATE TABLE meta (key TEXT); CREATE TABLE session (id); CREATE TABLE bucket (count, filler);
         PRAGMA user_version = 4;
         WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 2000)
         INSERT INTO bucket SELECT 1, hex(randomblob(100)) FROM n;",
    )
    .unwrap();
    copy(&store, &dir.path().join(BACKUP)).unwrap();
    conn.execute_batch("BEGIN; UPDATE bucket SET count = 2, filler = hex(randomblob(100));").unwrap();
    let journal = PathBuf::from(format!("{}-journal", store.display()));
    let left = fs::read(&journal).unwrap();
    assert!(left.len() > 4096, "it holds nothing");
    drop(conn);
    // Killed there, and the store lost since.
    fs::write(&journal, &left).unwrap();
    fs::remove_file(&store).unwrap();
    put(&dir, BACKUP).unwrap();
    assert!(!journal.exists());
    assert!(is_the_backup(&dir));
    assert_eq!(fs::read(dir.path().join("usage.sqlite.aside.1.bak-journal")).unwrap(), left);
}

#[test]
fn a_restore_ended_ahead_of_another_is_told_whatever_comes_of_that_one() {
    let ended = |dir: &TempDir| Some(Ended { aside: Some(aside(&path_in(dir), 1)) });
    let dir = home();
    killed(&dir, 1);
    let answer = restore(dir.path(), Path::new("misspelt.bak"));
    assert!(matches!(answer.outcome, Err(NotRestored::Backup(_))));
    assert_eq!((answer.ended, is_the_backup(&dir)), (ended(&dir), true));

    let dir = home();
    copy(&path_in(&dir), &dir.path().join("other.bak")).unwrap();
    killed(&dir, 1);
    let answer = restore(dir.path(), Path::new("other.bak"));
    assert_eq!(answer.ended, ended(&dir), "the store there was is in the first");
    assert_eq!(answer.outcome.unwrap().aside, Some(aside(&path_in(&dir), 2)));
    assert_eq!((holds(&dir, "usage.sqlite"), holds(&dir, "usage.sqlite.aside.1.bak")), (130.0, 130.0));
}

#[test]
fn the_store_is_no_backup_of_itself() {
    let dir = home();
    let whole = dir.path().join("usage.sqlite");
    for name in ["usage.sqlite", "./usage.sqlite", whole.to_str().unwrap()] {
        assert_eq!(put(&dir, name), Err(NotRestored::TheStore), "{name}");
    }
}
