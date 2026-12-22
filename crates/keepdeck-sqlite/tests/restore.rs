//! The moves of a restore, on real files: what is in the way at each step
//! leaves everything where it was.

use std::path::{Path, PathBuf};

use keepdeck_sqlite::{copy_durably, place_restored, set_aside, stage, Depth, Error, Step};
use rusqlite::Connection;

fn beside(path: &Path, suffix: &str) -> PathBuf {
    PathBuf::from(format!("{}{suffix}", path.display()))
}

/// A database's three files at `path`, each saying whose it is.
fn files_at(path: &Path, whose: &str) {
    for suffix in ["", "-wal", "-shm"] {
        std::fs::write(beside(path, suffix), format!("{whose}{suffix}")).unwrap();
    }
}

fn holds(path: &Path, whose: &str) -> bool {
    ["", "-wal", "-shm"].iter().all(|suffix| std::fs::read_to_string(beside(path, suffix)).is_ok_and(|text| text == format!("{whose}{suffix}")))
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
    assert!(matches!(half, Err(Error::NotADatabase { .. })));
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0, "with everything it had beside it");
    let gone = dir.path().join("gone.bak");
    assert_eq!(step_of(stage(&staged, Depth::Quick, |to| copy_durably(&gone, to))), (Step::CopyFile, gone));
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[test]
fn a_file_in_the_way_of_any_of_the_three_keeps_the_database_where_it_was() {
    for suffix in ["", "-wal", "-shm"] {
        let dir = tempfile::tempdir().unwrap();
        let (path, aside) = (dir.path().join("a.db"), dir.path().join("a.db.old"));
        files_at(&path, "ours");
        std::fs::write(beside(&aside, suffix), "an earlier one").unwrap();
        assert_eq!(step_of(set_aside(&path, &aside)), (Step::MoveAside, path.clone()));
        assert!(holds(&path, "ours"), "in the way: {suffix:?}");
        assert_eq!(std::fs::read_to_string(beside(&aside, suffix)).unwrap(), "an earlier one", "never written over");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 4);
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
