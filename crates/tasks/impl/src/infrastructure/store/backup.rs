//! Backups of the task database: consistent copies taken while it is in
//! use, kept in `backups/` beside it, the latest three.
//!
//! Three rules make "never rotate away the last good copy" true by
//! construction: a copy enters the set only after it has itself passed
//! the check; only a NEWER verified copy can push the oldest out; and a
//! session that has seen damage takes no copy at all (the store's job —
//! a copy of a damaged database would launder the damage into a good slot).

use std::path::{Path, PathBuf};

use keepdeck_sqlite::Depth;

use super::error::{refused, DiskStep, Result, StoreError};

pub const BACKUP_DIR: &str = "backups";
pub const BACKUPS_KEPT: usize = 3;
/// A backup is due when the newest is older than this and the boards changed.
pub const BACKUP_EVERY_MS: i64 = 60 * 60 * 1000;

const PREFIX: &str = "tasks-";
const SUFFIX: &str = ".db";
/// The name a copy taken before a schema step starts with (`take_before`).
const PRE_STEP: &str = "tasks-pre-";

/// The copies taken before schema steps that are in `dir` — a half-written
/// `.tmp` is none.
pub fn copies_before(dir: &Path) -> Result<Vec<PathBuf>> {
    Ok(super::folder_entries(dir)?
        .into_iter()
        .filter(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            name.starts_with(PRE_STEP) && name.ends_with(SUFFIX)
        })
        .map(|entry| entry.path())
        .collect())
}

/// One verified backup, newest first in every list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Backup {
    pub path: PathBuf,
    /// When it was taken, ms since the epoch — its name.
    pub at: i64,
}

/// The backups in `dir`, newest first. A file that is not one of ours —
/// including a half-written `.tmp` — is not a backup.
pub fn list(dir: &Path) -> Result<Vec<Backup>> {
    let mut backups: Vec<Backup> = super::folder_entries(dir)?
        .into_iter()
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let at = name.strip_prefix(PREFIX)?.strip_suffix(SUFFIX)?.parse::<i64>().ok()?;
            Some(Backup { path: entry.path(), at })
        })
        .collect();
    backups.sort_by_key(|backup| std::cmp::Reverse(backup.at));
    Ok(backups)
}

/// Whether a backup is due: none yet, or the newest older than an hour
/// while the boards changed since. A newest taken "in the future" — the
/// clock was ahead then — is no reason to wait: due on any change.
pub fn due(dir: &Path, now_ms: i64, changed: bool) -> Result<bool> {
    Ok(match list(dir)?.first() {
        None => true,
        Some(newest) => changed && (newest.at > now_ms || now_ms - newest.at >= BACKUP_EVERY_MS),
    })
}

/// Take a backup of the database at `db_path` — on a connection of its own,
/// so the store's writes are never held up — verify it, and only then let
/// it into the set of three.
pub fn take(db_path: &Path, dir: &Path, now_ms: i64) -> Result<Backup> {
    let tmp = snapshot(db_path, dir, &format!("{PREFIX}{now_ms}{SUFFIX}"))?;
    admit(&tmp, dir, now_ms)
}

/// The copy taken before the schema step `migration`: the database as the
/// step found it — the way back if the step goes wrong. Its own name
/// (`tasks-pre-<step>.db`), outside the set of three — never rotated
/// away, never offered as an hourly backup — and taken once per step: a
/// step that fails again finds its copy there and takes no second. A copy
/// found there is checked first. One found damaged is no way back, and
/// goes — the step has not run, so the database is still as it found it,
/// and a fresh copy is the same copy; one that cannot be checked now (held
/// by another opener, the disk refusing) is kept as it is, and the open
/// waits for it, answering why.
pub fn take_before(db_path: &Path, dir: &Path, migration: &str) -> Result<PathBuf> {
    let path = dir.join(format!("{PRE_STEP}{migration}{SUFFIX}"));
    if path.exists() {
        match check(&path) {
            Ok(()) => return Ok(path),
            Err(StoreError::Corrupt { .. }) => {
                let _ = std::fs::remove_file(&path);
            }
            Err(other) => return Err(other),
        }
    }
    let tmp = snapshot(db_path, dir, &format!("{PRE_STEP}{migration}{SUFFIX}"))?;
    verify(&tmp)?;
    place(&tmp, &path)?;
    Ok(path)
}

/// A checked copy put at `path`, its name: a backup, or the copy taken
/// before a step.
fn place(copy: &Path, path: &Path) -> Result<()> {
    Ok(keepdeck_sqlite::place_copy(copy, path)?)
}

/// A consistent copy of the database at `db_path`, written beside `name`
/// in `dir` as a `.tmp`, the store's writes never held up. Not yet checked:
/// what it becomes is the caller's, once it passes (`verify`).
fn snapshot(db_path: &Path, dir: &Path, name: &str) -> Result<PathBuf> {
    super::make_folder(dir)?;
    let tmp = dir.join(format!("{name}.tmp"));
    keepdeck_sqlite::copy(db_path, &tmp)?;
    Ok(tmp)
}

/// Whether a copy passes the check — damaged (Corrupt), or not checkable
/// now (Busy, Io) said apart.
fn check(copy: &Path) -> Result<()> {
    Ok(keepdeck_sqlite::check(copy, Depth::Quick)?)
}

/// Whether a candidate copy just written passes the check — and, when it
/// does not, it is removed: a copy this store wrote and cannot vouch for is
/// never kept as one.
fn verify(candidate: &Path) -> Result<()> {
    let verified = check(candidate);
    if verified.is_err() {
        let _ = std::fs::remove_file(candidate);
    }
    verified
}

/// Let a candidate copy into the set — only once it has passed the check
/// itself. A candidate that fails is removed and the set is untouched:
/// the oldest good copy is never pushed out by a bad one.
pub fn admit(candidate: &Path, dir: &Path, at: i64) -> Result<Backup> {
    verify(candidate)?;
    let path = dir.join(format!("{PREFIX}{at}{SUFFIX}"));
    place(candidate, &path)?;
    rotate(dir, at)?;
    Ok(Backup { path, at })
}

/// Keep the newest three; the rest go. One named after `now` — taken by a
/// clock that was ahead — is the first to go, never kept as "newest".
fn rotate(dir: &Path, now_ms: i64) -> Result<()> {
    let mut backups = list(dir)?;
    backups.sort_by_key(|backup| (backup.at > now_ms, std::cmp::Reverse(backup.at)));
    for old in backups.into_iter().skip(BACKUPS_KEPT) {
        std::fs::remove_file(&old.path).map_err(|e| refused(DiskStep::RemoveBackup, &old.path, &e))?;
    }
    Ok(())
}

/// The backups that pass the check now, newest first — what the person is
/// offered to restore from. One that fails is left on disk and not offered.
pub fn verified(dir: &Path) -> Result<Vec<Backup>> {
    Ok(list(dir)?
        .into_iter()
        .filter(|backup| check(&backup.path).is_ok())
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_database_that_is_missing_unreadable_or_none_says_which_and_leaves_no_copy() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let (db, backups) = (dir.path().join("tasks.db"), dir.path().join(BACKUP_DIR));
        // Not there: the disk's refusal at opening it, the place first in its
        // words — and nothing is made where it was to be.
        match take(&db, &backups, 1) {
            Err(StoreError::Io { step: DiskStep::OpenToRead, detail }) => assert!(detail.starts_with(&db.display().to_string()), "{detail}"),
            other => panic!("expected the refusal to open, got {other:?}"),
        }
        assert!(!db.exists());
        // There, but not a database.
        std::fs::write(&db, b"garbage that is not sqlite at all, for sure").unwrap();
        assert!(matches!(take(&db, &backups, 2), Err(StoreError::Corrupt { .. })));
        // There, and not this person's to read.
        std::fs::set_permissions(&db, std::fs::Permissions::from_mode(0o000)).unwrap();
        assert!(matches!(take(&db, &backups, 3), Err(StoreError::Io { step: DiskStep::Database, .. })));
        assert_eq!(list(&backups).unwrap(), []);
    }
}
