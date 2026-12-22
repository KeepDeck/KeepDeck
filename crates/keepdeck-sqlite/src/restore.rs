//! The moves of a restore. The candidate is built and checked beside the
//! database before anything is moved; the database goes aside whole, never
//! deleted and never over another; and a step the disk refuses leaves
//! everything where it was.

use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use rusqlite::config::DbConfig;
use rusqlite::{Connection, OpenFlags};

use crate::copy::{check, Depth};
use crate::error::{refused, Error, Result, Step};

/// The files of a database: the main file, its write-ahead log and the
/// log's index, and the journal of a change cut short. Any of them left
/// beside another database would be played into that one, and every check
/// would call it sound.
fn files_of(path: &Path) -> [PathBuf; 4] {
    let with = |suffix: &str| {
        let mut name = path.as_os_str().to_owned();
        name.push(suffix);
        PathBuf::from(name)
    };
    [path.to_path_buf(), with("-wal"), with("-shm"), with("-journal")]
}

/// When the database was last written to: what is newest may be in its log
/// alone. An empty log says nothing, whoever only holds the database leaves
/// one.
pub fn last_written(path: &Path) -> io::Result<SystemTime> {
    let [file, log, ..] = files_of(path);
    let at = std::fs::metadata(file)?.modified()?;
    match std::fs::metadata(log) {
        Ok(log) if log.len() > 0 => Ok(at.max(log.modified()?)),
        _ => Ok(at),
    }
}

/// Move a database aside, with its log. It is the evidence, and what a
/// recovery by hand works from. Nothing there, nothing moved.
pub fn set_aside(path: &Path, aside: &Path) -> Result<()> {
    move_files(path, aside).map_err(|e| refused(Step::MoveAside, path, e))
}

/// A database nobody else has open, until this is dropped.
pub struct Held(#[allow(dead_code)] Connection);

/// How long another opener may take to let go before it is told as `Busy`.
const HOLD_TIMEOUT: Duration = Duration::from_secs(2);

/// Have the database at `path` alone. `Busy` says that somebody has it open,
/// also without using it; any other error is the file's own. A change that
/// was cut short in it is undone, as by whoever opens it next. Nothing else
/// in it is changed, and its log is left as it is when it is let go.
pub fn hold(path: &Path) -> Result<Held> {
    let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX)?;
    conn.busy_timeout(HOLD_TIMEOUT)?;
    // Or the last one to close it would write its log into it.
    conn.set_db_config(DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, true)?;
    // Ahead of the first read: only then is a database with a log locked
    // whole, and not only its writers.
    conn.pragma_update(None, "locking_mode", "EXCLUSIVE")?;
    conn.execute_batch("BEGIN EXCLUSIVE")?;
    Ok(Held(conn))
}

/// Set a database aside, or go on with it where that was cut short: what of
/// its files is still at `path` joins what is at `aside` already. The
/// database goes first and its log after it, so that one still at `path` has
/// all of its log there. On the disk when this returns.
pub fn set_aside_rest(path: &Path, aside: &Path) -> Result<()> {
    let files = files_of(path).into_iter().zip(files_of(aside));
    move_rest(files, path).map_err(|e| refused(Step::MoveAside, path, e))
}

/// Move a database set `aside` back to `path`, or go on with it: its log
/// first and the database last, so that one back at `path` has all of its
/// log there.
pub fn put_back(path: &Path, aside: &Path) -> Result<()> {
    let files = files_of(aside).into_iter().zip(files_of(path)).rev();
    move_rest(files, path).map_err(|e| refused(Step::PlaceRestored, path, e))
}

/// Move each file that is there, over no other.
fn move_rest(files: impl Iterator<Item = (PathBuf, PathBuf)>, path: &Path) -> io::Result<()> {
    for (from, to) in files {
        if !is_there(&from)? {
            continue;
        }
        if is_there(&to)? {
            return Err(ErrorKind::AlreadyExists.into());
        }
        std::fs::rename(from, to)?;
    }
    flush_folder_of(path);
    Ok(())
}

fn is_there(file: &Path) -> io::Result<bool> {
    match std::fs::symlink_metadata(file) {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

/// The renames themselves are on the disk, not only the files.
fn flush_folder_of(path: &Path) {
    if let Some(dir) = path.parent() {
        let _ = std::fs::File::open(dir).and_then(|dir| dir.sync_all());
    }
}

/// Build a restore's candidate at `staged` and check it there, `depth` deep.
/// One that fails is removed.
pub fn stage<E: From<Error>>(staged: &Path, depth: Depth, build: impl FnOnce(&Path) -> std::result::Result<(), E>) -> std::result::Result<(), E> {
    remove_files(staged);
    let built = build(staged).and_then(|()| check(staged, depth).map_err(E::from));
    if built.is_err() {
        remove_files(staged);
    }
    built
}

/// A copy of the file `from` at `to` that is on the disk when this returns.
pub fn copy_durably(from: &Path, to: &Path) -> Result<()> {
    let copied = std::fs::copy(from, to).and_then(|_| std::fs::File::open(to)?.sync_all());
    copied.map_err(|e| refused(Step::CopyFile, from, e))
}

/// Put a checked candidate in the place of the database already set `aside`.
/// It moves in, or the database set aside moves back — as far as the disk
/// lets it.
pub fn place_restored(path: &Path, staged: &Path, aside: &Path) -> Result<()> {
    if let Err(e) = move_files(staged, path) {
        if let Err(back) = move_files(aside, path) {
            log::error!("sqlite: the database stays at {} — moving it back failed: {back}", aside.display());
        }
        remove_files(staged);
        return Err(refused(Step::PlaceRestored, path, e));
    }
    flush_folder_of(path);
    Ok(())
}

/// Move a database's files from one name to another. Nothing moves unless
/// all the names are free: over another file it would be lost, and a log
/// left under the new name would be read as this database's own. A failure
/// halfway moves back what had moved.
fn move_files(from: &Path, to: &Path) -> io::Result<()> {
    let targets = files_of(to);
    for target in &targets {
        if is_there(target)? {
            return Err(ErrorKind::AlreadyExists.into());
        }
    }
    let mut moved: Vec<(PathBuf, PathBuf)> = Vec::new();
    for (source, target) in files_of(from).into_iter().zip(targets) {
        if !source.exists() {
            continue;
        }
        if let Err(e) = std::fs::rename(&source, &target) {
            for (source, target) in moved.iter().rev() {
                let _ = std::fs::rename(target, source);
            }
            return Err(e);
        }
        moved.push((source, target));
    }
    Ok(())
}

fn remove_files(path: &Path) {
    for file in files_of(path) {
        let _ = std::fs::remove_file(file);
    }
}
