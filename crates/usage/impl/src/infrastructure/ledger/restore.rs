//! The store put back from a backup.
//!
//! The backup is copied beside the store, checked, and only then named
//! `usage.sqlite.restoring.<n>`. The store goes aside under the same number,
//! never deleted, and the copy takes its place. Every start looks for such a
//! copy ahead of opening the store and ends what was cut short: the store is
//! the old one whole or the backup whole. The backup itself is only read.

#[cfg(test)]
mod tests;

use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use keepdeck_sqlite::{check, compare, copy, hold, last_written, place_copy, place_restored, put_back, set_aside_rest, stage, Depth, Error, Held, Result, Step};
use rusqlite::{Connection, OpenFlags};
use serde::Serialize;
use ts_rs::TS;

use super::schema::{is_from_before_a_change, is_from_before_a_repair, SCHEMA_VERSION};
use super::store::has_table;
use super::{LOG, STORE_FILE};
use crate::domain::restore::{way, Way};
use crate::infrastructure::kept_beside;

/// What came of a restore.
#[derive(Debug, PartialEq)]
pub struct Answer {
    /// An earlier restore, of another backup, had been cut short and was
    /// ended first, whatever came of this one.
    pub ended: Option<Ended>,
    pub outcome: std::result::Result<Restored, NotRestored>,
}

/// A restore cut short that was ended.
#[derive(Debug, PartialEq)]
pub struct Ended {
    /// Where the store of before it is now; none if there was none.
    pub aside: Option<PathBuf>,
}

/// A restore that was done.
#[derive(Debug, PartialEq)]
pub struct Restored {
    /// Where the store of before is now; none if there was none.
    pub aside: Option<PathBuf>,
    /// How many entries were booked since the backup, and are in the store
    /// set aside alone; none if that cannot be told.
    pub since: Option<i64>,
}

/// Why nothing was restored. The store is as it was, unless `Disk` says at
/// which file it ended: the next start, or the next try, goes on from there.
#[derive(Debug, PartialEq)]
pub enum NotRestored {
    /// It is the store itself.
    TheStore,
    /// The backup cannot be read.
    Backup(Error),
    /// It is damaged, or no usage history this build can use.
    NotSound,
    /// A program has the store open.
    InUse,
    Disk(Error),
}

/// A copy that is offered to go back to.
#[derive(Clone, Debug, PartialEq)]
pub struct Backup {
    pub name: String,
    pub bytes: u64,
    /// When it was last written to, in ms.
    pub at: f64,
    /// None of a file nobody here made.
    pub kind: Option<BackupKind>,
}

/// How a copy came to be.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "usage/", rename = "UsageBackupKind")]
pub enum BackupKind {
    BeforeUpdate,
    /// Before double counts were taken out.
    BeforeRepair,
    ReplacedByRestore,
}

/// Put the backup in the place of the store in `home`, whose folder the
/// caller has claimed. `backup` is a file's name in `home`, or a whole path.
pub fn restore(home: &Path, backup: &Path) -> Answer {
    let (store, backup) = (home.join(STORE_FILE), home.join(backup));
    let is_store = || Some(fs::canonicalize(&backup).ok()? == fs::canonicalize(&store).ok()?);
    if backup == store || is_store() == Some(true) {
        return Answer { ended: None, outcome: Err(NotRestored::TheStore) };
    }
    match finish(&store) {
        // The same command given again after it was cut short.
        Ok(Some(ended)) if compare(&backup, &store) == Ok(None) => Answer { ended: None, outcome: Ok(restored(&backup, ended.aside)) },
        Ok(ended) => Answer { ended, outcome: replace(&store, &backup) },
        Err(error) => Answer { ended: None, outcome: Err(disk(error)) },
    }
}

/// A copy of the backup in the store's place.
fn replace(store: &Path, backup: &Path) -> std::result::Result<Restored, NotRestored> {
    if !is_usable(backup).map_err(NotRestored::Backup)? {
        return Err(NotRestored::NotSound);
    }
    let held = held(store).map_err(disk)?;
    let number = next_number(store).map_err(disk)?;
    let half = beside(store, HALF);
    stage(&half, Depth::Full, |to| copy(backup, to)).map_err(disk)?;
    // It is as old as what it holds, also once it is set aside itself. A date
    // is no reason to stop.
    let dated = last_written(backup).and_then(|at| fs::File::options().write(true).open(&half)?.set_modified(at));
    if let Err(why) = dated {
        log::warn!(target: LOG, "the restored store has the date of today: {why}");
    }
    place_copy(&half, &staged(store, number)).map_err(disk)?;
    Ok(restored(backup, place(store, number, held).map_err(disk)?))
}

fn restored(backup: &Path, aside: Option<PathBuf>) -> Restored {
    let since = aside.as_deref().and_then(|aside| Some(entries(aside)? - entries(backup)?)).filter(|since| *since >= 0);
    Restored { aside, since }
}

fn disk(error: Error) -> NotRestored {
    match error {
        Error::Busy => NotRestored::InUse,
        error => NotRestored::Disk(error),
    }
}

/// End what restores that were cut short left beside the store, ahead of
/// opening it. The last one ended with the copy in its place, if any was;
/// `Busy` while somebody has the store open.
pub fn finish(store: &Path) -> Result<Option<Ended>> {
    let mut finished = None;
    for left in left_beside(store)? {
        let Left::Copy(number) = left else {
            fs::remove_file(beside(store, HALF)).map_err(|error| refused(Step::CopyFile, store, error))?;
            continue;
        };
        let (copy, aside) = (staged(store, number), aside(store, number));
        let way = way(is_usable(&copy)?, is_there(store)?, is_there(&aside)?);
        log::warn!(target: LOG, "a restore of the store was cut short: {} is there, {way:?}", copy.display());
        if let Way::Finish { anew } = way {
            let held = held(store)?;
            let mut number = number;
            if anew {
                number = next_number(store)?;
                place_copy(&copy, &staged(store, number))?;
            }
            finished = Some(Ended { aside: place(store, number, held)? });
            continue;
        }
        if way == Way::PutBack {
            put_back(store, &aside)?;
        }
        place_copy(&copy, &beside(store, &format!("{DAMAGED}.{number}.bak")))?;
    }
    Ok(finished)
}

/// The copies one can go back to, how large they are and of when.
pub fn backups(home: &Path) -> std::io::Result<Vec<Backup>> {
    let store = home.join(STORE_FILE);
    let damaged = format!("{STORE_FILE}.{DAMAGED}.");
    let names = kept_beside(&store)?.into_iter().filter(|name| !name.starts_with(&damaged));
    let read = |name: String| {
        let file = fs::metadata(home.join(&name))?;
        let at = last_written(&home.join(&name))?.duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as f64;
        Ok(Backup { bytes: file.len(), at, kind: kind_of(&store, &name), name })
    };
    names.map(read).collect()
}

fn kind_of(store: &Path, name: &str) -> Option<BackupKind> {
    if is_from_before_a_change(store, name) {
        return Some(BackupKind::BeforeUpdate);
    }
    if is_from_before_a_repair(store, name) {
        return Some(BackupKind::BeforeRepair);
    }
    let replaced = format!("{STORE_FILE}.{ASIDE}.");
    name.starts_with(&replaced).then_some(BackupKind::ReplacedByRestore)
}

/// The copy while it is made.
const HALF: &str = "restoring.tmp";
const COPY: &str = "restoring";
const ASIDE: &str = "aside";
/// A copy the disk changed after it was checked. It counts as a copy of the
/// store that lies there, so that no empty one is made in its stead.
const DAMAGED: &str = "damaged";

fn beside(store: &Path, what: &str) -> PathBuf {
    let mut name = store.as_os_str().to_owned();
    name.push(".");
    name.push(what);
    PathBuf::from(name)
}

fn staged(store: &Path, number: u32) -> PathBuf {
    beside(store, &format!("{COPY}.{number}"))
}

fn aside(store: &Path, number: u32) -> PathBuf {
    beside(store, &format!("{ASIDE}.{number}.bak"))
}

/// The number of a restore: above every one whose files are there, so that
/// what it sets aside is all under a name of its own.
fn next_number(store: &Path) -> Result<u32> {
    let number = |name: &str| {
        let (what, rest) = name.split_once('.')?;
        let digits = rest.split(|next: char| !next.is_ascii_digit()).next()?;
        [COPY, ASIDE, DAMAGED].contains(&what).then(|| digits.parse::<u32>().ok())?
    };
    Ok(names_beside(store)?.filter_map(|name| number(&name)).max().unwrap_or(0).saturating_add(1))
}

/// What a restore cut short left.
enum Left {
    /// The copy, not finished: the store was not touched.
    Half,
    Copy(u32),
}

fn left_beside(store: &Path) -> Result<Vec<Left>> {
    let left = names_beside(store)?.filter_map(|name| match name.as_str() {
        HALF => Some(Left::Half),
        name => name.strip_prefix(COPY)?.strip_prefix('.')?.parse().ok().map(Left::Copy),
    });
    Ok(left.collect())
}

/// What follows the store's own name and a dot, of every file beside it.
fn names_beside(store: &Path) -> Result<impl Iterator<Item = String>> {
    let folder = store.parent().unwrap_or(Path::new("."));
    let prefix = format!("{}.", store.file_name().unwrap_or_default().to_string_lossy());
    let files = fs::read_dir(folder).and_then(|files| files.collect::<std::io::Result<Vec<_>>>());
    let files = files.map_err(|error| refused(Step::OpenToRead, folder, error))?;
    Ok(files.into_iter().filter_map(move |file| file.file_name().to_string_lossy().strip_prefix(&prefix).map(str::to_owned)))
}

/// The store aside, and the copy of the same number in its place. Where the
/// store is now, if there was one.
fn place(store: &Path, number: u32, held: Option<Held>) -> Result<Option<PathBuf>> {
    let aside = aside(store, number);
    set_aside_rest(store, &aside)?;
    place_restored(store, &staged(store, number), &aside)?;
    drop(held);
    Ok(is_there(&aside)?.then_some(aside))
}

/// The store, so that nobody opens it meanwhile; `Busy` if somebody has it
/// open. One that is not there, or so damaged that it cannot be held, is no
/// reason to stop: then a restore is needed most.
fn held(store: &Path) -> Result<Option<Held>> {
    if !is_there(store)? {
        return Ok(None);
    }
    match hold(store) {
        Ok(held) => Ok(Some(held)),
        Err(Error::Busy) => Err(Error::Busy),
        Err(why) => {
            log::warn!(target: LOG, "the store to be set aside cannot be held: {why:?}");
            Ok(None)
        }
    }
}

/// Whether the file is sound and a store this build can open. An empty file
/// is a sound database too.
fn is_usable(path: &Path) -> Result<bool> {
    match check(path, Depth::Full) {
        Ok(()) => {}
        Err(Error::Damaged { .. } | Error::NotADatabase { .. }) => return Ok(false),
        Err(error) => return Err(error),
    }
    let conn = open_to_read(path)?;
    let schema: i64 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    Ok((1..=SCHEMA_VERSION).contains(&schema) && has_table(&conn, "meta")? && has_table(&conn, "session")? && has_table(&conn, "bucket")?)
}

/// How many entries a store holds; none if it cannot be read.
fn entries(path: &Path) -> Option<i64> {
    let conn = open_to_read(path).ok()?;
    conn.query_row("SELECT COALESCE(SUM(count), 0) FROM bucket", [], |row| row.get(0)).ok()
}

fn open_to_read(path: &Path) -> Result<Connection> {
    Ok(Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX)?)
}

fn is_there(path: &Path) -> Result<bool> {
    path.try_exists().map_err(|error| refused(Step::OpenToRead, path, error))
}

fn refused(step: Step, path: &Path, error: std::io::Error) -> Error {
    Error::Refused { step, path: path.to_path_buf(), detail: error.to_string() }
}
