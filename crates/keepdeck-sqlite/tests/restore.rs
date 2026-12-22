//! The moves of a restore, on real files: what is in the way at each step
//! leaves everything where it was.

use std::path::{Path, PathBuf};

use keepdeck_sqlite::{copy_durably, hold, place_restored, put_back, set_aside, set_aside_rest, stage, Depth, Error, Step};
use rusqlite::Connection;

fn beside(path: &Path, suffix: &str) -> PathBuf {
    PathBuf::from(format!("{}{suffix}", path.display()))
}

/// What a database's files are called behind its name.
const FILES: [&str; 4] = ["", "-wal", "-shm", "-journal"];

/// A database's files at `path`, each saying whose it is.
fn files_at(path: &Path, whose: &str) {
    for suffix in FILES {
        std::fs::write(beside(path, suffix), format!("{whose}{suffix}")).unwrap();
    }
}

fn holds(path: &Path, whose: &str) -> bool {
    FILES.iter().all(|suffix| std::fs::read_to_string(beside(path, suffix)).is_ok_and(|text| text == format!("{whose}{suffix}")))
}

fn step_of(outcome: Result<(), Error>) -> (Step, PathBuf) {
    match outcome {
        Err(Error::Refused { step, path, .. }) => (step, path),
        other => panic!("expected the disk's refusal, got {other:?}"),
    }
}

#[test]
fn a_database_goes_aside_with_its_log_and_a_checked_one_takes_its_place() {
    let dir = tempfile::tempdir().unwrap();
    let (path, aside, staged) = (dir.path().join("a.db"), dir.path().join("a.db.old"), dir.path().join("a.db.restoring"));
    let backup = dir.path().join("a.db.bak");
    Connection::open(&backup).unwrap().execute_batch("CREATE TABLE kept (a);").unwrap();
    files_at(&path, "damaged");
    stage(&staged, Depth::Full, |to| copy_durably(&backup, to)).unwrap();
    assert!(holds(&path, "damaged"), "nothing moves while the candidate is built");
    set_aside(&path, &aside).unwrap();
    assert!(holds(&aside, "damaged"));
    place_restored(&path, &staged, &aside).unwrap();
    assert!(Connection::open(&path).unwrap().prepare("SELECT a FROM kept").is_ok());
    assert!(backup.exists() && !staged.exists());
    assert!(!beside(&path, "-wal").exists(), "the damaged one's log is not read as the restored one's");
}

#[test]
fn a_candidate_that_fails_its_check_or_is_not_built_is_removed() {
    let dir = tempfile::tempdir().unwrap();
    let staged = dir.path().join("a.db.restoring");
    let half = stage(&staged, Depth::Quick, |to| {
        files_at(to, "half a copy");
        Ok::<(), Error>(())
    });
    // Its journal has to be undone before anything is read, and a check only
    // reads: SQLite never comes to say that it is no database.
    assert!(matches!(half, Err(Error::Io { .. })), "{half:?}");
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0, "with everything it had beside it");
    let gone = dir.path().join("gone.bak");
    assert_eq!(step_of(stage(&staged, Depth::Quick, |to| copy_durably(&gone, to))), (Step::CopyFile, gone));
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[test]
fn a_file_in_the_way_of_any_of_them_keeps_the_database_where_it_was() {
    for suffix in FILES {
        let dir = tempfile::tempdir().unwrap();
        let (path, aside) = (dir.path().join("a.db"), dir.path().join("a.db.old"));
        files_at(&path, "ours");
        std::fs::write(beside(&aside, suffix), "an earlier one").unwrap();
        assert_eq!(step_of(set_aside(&path, &aside)), (Step::MoveAside, path.clone()));
        assert!(holds(&path, "ours"), "in the way: {suffix:?}");
        assert_eq!(std::fs::read_to_string(beside(&aside, suffix)).unwrap(), "an earlier one", "never written over");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), FILES.len() + 1);
    }
    // Nothing there is nothing to move, and no refusal.
    let dir = tempfile::tempdir().unwrap();
    set_aside(&dir.path().join("none.db"), &dir.path().join("aside")).unwrap();
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[test]
fn a_candidate_that_cannot_move_in_brings_the_database_back() {
    let dir = tempfile::tempdir().unwrap();
    let (path, aside, staged) = (dir.path().join("a.db"), dir.path().join("a.db.old"), dir.path().join("a.db.restoring"));
    files_at(&path, "ours");
    set_aside(&path, &aside).unwrap();
    files_at(&staged, "restored");
    // Another process put a log where the database is to be.
    std::fs::write(beside(&path, "-shm"), "in the way").unwrap();
    assert_eq!(step_of(place_restored(&path, &staged, &aside)), (Step::PlaceRestored, path.clone()));
    assert!(holds(&aside, "ours"), "it stays whole where it is while its own place is taken");
    assert!(!staged.exists(), "the candidate goes: it is built anew");
    std::fs::remove_file(beside(&path, "-shm")).unwrap();

    // Only the candidate cannot move: the database is back in its place.
    use std::os::unix::fs::PermissionsExt;
    let folder = dir.path().join("read-only");
    std::fs::create_dir(&folder).unwrap();
    let elsewhere = folder.join("a.db.restoring");
    files_at(&elsewhere, "restored");
    std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o555)).unwrap();
    let outcome = place_restored(&path, &elsewhere, &aside);
    std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(step_of(outcome), (Step::PlaceRestored, path.clone()));
    assert!(holds(&path, "ours"), "moved back whole");
    assert!(!aside.exists());
}

#[test]
fn a_database_is_held_only_while_nobody_has_it_open_and_its_log_stays() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.db");
    let other = Connection::open(&path).unwrap();
    other.execute_batch("PRAGMA journal_mode = WAL; CREATE TABLE t (n); INSERT INTO t VALUES (1);").unwrap();
    assert!(matches!(hold(&path), Err(Error::Busy)), "open, and not used");
    // Its log is left behind, as by a program that was killed.
    let (killed, log) = (dir.path().join("killed.db"), std::fs::read(beside(&path, "-wal")).unwrap());
    std::fs::copy(&path, &killed).unwrap();
    std::fs::write(beside(&killed, "-wal"), &log).unwrap();
    let before = std::fs::read(&killed).unwrap();
    let held = hold(&killed).unwrap();
    let late = Connection::open(&killed).unwrap();
    late.busy_timeout(std::time::Duration::ZERO).unwrap();
    assert!(late.query_row("SELECT count(*) FROM t", [], |row| row.get::<_, i64>(0)).is_err(), "nobody reads it meanwhile");
    drop((late, held));
    assert_eq!((std::fs::read(&killed).unwrap(), std::fs::read(beside(&killed, "-wal")).unwrap()), (before, log), "not a byte is changed");
}

#[test]
fn what_is_no_database_is_not_taken_for_one_in_use() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.db");
    std::fs::write(&path, "no database, and longer than the hundred bytes a database begins with, so that it is read as one at all, and refused").unwrap();
    assert!(matches!(hold(&path), Err(Error::NotADatabase { .. })));
}

/// Cut short after each of the moves, one way and the other.
#[test]
fn moves_that_were_cut_short_are_gone_on_with_and_no_file_is_moved_over_another() {
    for moved in 0..=FILES.len() {
        let dir = tempfile::tempdir().unwrap();
        let (path, aside) = (dir.path().join("a.db"), dir.path().join("a.db.old"));
        files_at(&path, "ours");
        for suffix in &FILES[..moved] {
            std::fs::rename(beside(&path, suffix), beside(&aside, suffix)).unwrap();
        }
        set_aside_rest(&path, &aside).unwrap();
        assert!(holds(&aside, "ours"), "{moved} had moved");
        for suffix in FILES.iter().rev().take(moved) {
            std::fs::rename(beside(&aside, suffix), beside(&path, suffix)).unwrap();
        }
        put_back(&path, &aside).unwrap();
        assert!(holds(&path, "ours"), "{moved} were back");
        std::fs::write(&aside, "an earlier one").unwrap();
        assert_eq!(step_of(set_aside_rest(&path, &aside)), (Step::MoveAside, path.clone()));
        assert!(holds(&path, "ours") && std::fs::read_to_string(&aside).unwrap() == "an earlier one");
    }
}

/// Cut short anywhere, a database at its own name has all of its log there.
#[test]
fn a_database_goes_aside_ahead_of_its_log_and_comes_back_behind_it() {
    let dir = tempfile::tempdir().unwrap();
    let (path, aside) = (dir.path().join("a.db"), dir.path().join("a.db.old"));
    files_at(&path, "ours");
    std::fs::write(beside(&aside, "-wal"), "in the way").unwrap();
    assert_eq!(step_of(set_aside_rest(&path, &aside)).0, Step::MoveAside);
    assert!(aside.exists() && !path.exists() && beside(&path, "-wal").exists());

    let dir = tempfile::tempdir().unwrap();
    let (path, aside) = (dir.path().join("a.db"), dir.path().join("a.db.old"));
    files_at(&aside, "ours");
    std::fs::write(&path, "in the way").unwrap();
    assert_eq!(step_of(put_back(&path, &aside)).0, Step::PlaceRestored);
    assert!(aside.exists() && !beside(&aside, "-wal").exists() && beside(&path, "-wal").exists());
}
