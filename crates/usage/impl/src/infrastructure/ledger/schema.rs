//! Bringing the store to what this build needs, a checked copy of it first.
//!
//! The schema's number stays 4 and no table of it changes, so an older build
//! opens the store, books into it and shows the same figures. What this
//! build adds are tables of its own beside them.
//!
//! WITHOUT A GOOD COPY NOTHING CHANGES: a store an older build already books
//! into is used as it is. An older one has no place for a booking, and waits.

#[cfg(test)]
mod tests;

use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

use keepdeck_sqlite::{keep_copy, Error, NotKept, Result};
use rusqlite::{Connection, Transaction, TransactionBehavior};

use super::store::{connect, data_version, has_table, Store};
use super::{prices, restore, trouble, LOG};
use crate::domain::catalogue::SeedHistory;
use crate::domain::ledger::{NoBackup, Trouble, TroubleCode};
use crate::infrastructure::migrations;

/// The schema this build writes. Raised by a migration, never by a wipe.
pub const SCHEMA_VERSION: i64 = 4;

/// How often a copy is made again because the store was written to after it.
const TRIES: u32 = 3;

/// Open the store at `path`, made if there is none, and bring it to what this
/// build needs, a restore that was cut short ended first. Beside it, why it was left as it is, if it was.
pub fn prepare(path: &Path, seed: &SeedHistory, number: i64, now: f64) -> std::result::Result<(Store, Option<NoBackup>), Trouble> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(|error| refused(error.to_string()))?;
    }
    restore::finish(path).map_err(trouble)?;
    if fs::metadata(path).map_or(0, |file| file.len()) == 0 {
        let kept = kept_beside(path).map_err(|error| refused(error.to_string()))?;
        if !kept.is_empty() {
            return Err(Trouble { code: TroubleCode::Gone, why: kept.join(", ") });
        }
    }
    let mut conn = connect(path, true).map_err(trouble)?;
    let limited = migrated(&mut conn, path, now, keep_copy)?;
    // Kept in the file: only a new store, or one put back from a copy, is not
    // in it yet.
    conn.pragma_update(None, "journal_mode", "WAL").map_err(|error| trouble(error.into()))?;
    let changed = prices::adopt(&mut conn, seed, now).map_err(trouble)?;
    if changed > 0 {
        log::info!(target: LOG, "the shipped price history changed {changed} rows of the journal");
    }
    Ok((Store::on(conn, number).map_err(trouble)?, limited))
}

fn refused(why: String) -> Trouble {
    Trouble { code: TroubleCode::Refused, why }
}

/// The copies kept of the store, and what was put aside from its place: by
/// their names, `<store>.*.bak`.
pub(super) fn kept_beside(path: &Path) -> std::io::Result<Vec<String>> {
    let store = format!("{}.", path.file_name().unwrap_or_default().to_string_lossy());
    let mut names = Vec::new();
    for file in fs::read_dir(path.parent().unwrap_or(Path::new(".")))? {
        let name = file?.file_name().to_string_lossy().into_owned();
        if name.starts_with(&store) && Path::new(&name).extension() == Some(OsStr::new("bak")) {
            names.push(name);
        }
    }
    names.sort();
    Ok(names)
}

/// The store has this build's tables, or stays as it was, for the reason
/// given. `keep` makes the copy, named after what it is told.
fn migrated(
    conn: &mut Connection,
    path: &Path,
    now: f64,
    keep: impl Fn(&Path, &str) -> std::result::Result<PathBuf, NotKept>,
) -> std::result::Result<Option<NoBackup>, Trouble> {
    for _ in 0..TRIES {
        // Ahead of anything read: what changes from here on is noticed.
        let version = data_version(conn).map_err(trouble)?;
        let schema: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0)).map_err(|error| trouble(error.into()))?;
        if schema > SCHEMA_VERSION {
            return Err(Trouble { code: TroubleCode::Newer, why: format!("schema {schema}") });
        }
        if schema == SCHEMA_VERSION && missing(conn).map_err(trouble)?.is_empty() {
            return Ok(None);
        }
        // Nothing is lost with a store that holds nothing.
        if has_table(conn, "meta").map_err(trouble)? {
            match keep(path, &copy_of(schema)) {
                Ok(kept) => log::info!(target: LOG, "a copy of the store as it was is kept: {}", kept.display()),
                Err(why) => return left_as_it_is(schema, why),
            }
        }
        if migrate(conn, version, schema, now).map_err(trouble)? {
            return Ok(None);
        }
    }
    let schema: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0)).map_err(|error| trouble(error.into()))?;
    let why = "the store was written to after each copy".to_string();
    left_as_it_is(schema, NotKept::Failed(Error::Other { detail: why }))
}

fn left_as_it_is(schema: i64, why: NotKept) -> std::result::Result<Option<NoBackup>, Trouble> {
    log::warn!(target: LOG, "there is no good copy of the store, so it stays as it is: {why:?}");
    if schema < SCHEMA_VERSION {
        return Err(match why {
            NotKept::NoRoom { .. } => Trouble { code: TroubleCode::Full, why: format!("{why:?}") },
            NotKept::Differs(_) => refused(format!("{why:?}")),
            NotKept::Failed(error) => trouble(error),
        });
    }
    Ok(Some(no_backup(why)))
}

fn no_backup(why: NotKept) -> NoBackup {
    match why {
        NotKept::NoRoom { needed, free } => NoBackup::Space { needed, free },
        NotKept::Differs(_) => NoBackup::Unsound,
        NotKept::Failed(error) => NoBackup::Refused { why: format!("{error:?}") },
    }
}

/// See that a copy of the store at `path` from before a change of ours is
/// beside it, of whatever age, or make one. Its name.
pub fn see_to_a_copy(path: &Path) -> std::result::Result<String, NoBackup> {
    let kept = kept_beside(path).map_err(|error| NoBackup::Refused { why: error.to_string() })?;
    match kept.into_iter().find(|name| is_from_before_a_change(path, name)) {
        Some(name) => Ok(name),
        None => copied(path, &copy_of(SCHEMA_VERSION)),
    }
}

/// Keep a copy of the store at `path` as it is now, before double counts are
/// taken out of it. Its name.
pub fn copy_before_a_repair(path: &Path) -> std::result::Result<String, NoBackup> {
    copied(path, BEFORE_REPAIR)
}

fn copied(path: &Path, label: &str) -> std::result::Result<String, NoBackup> {
    let copy = keep_copy(path, label).map_err(no_backup)?;
    log::info!(target: LOG, "a copy of the store is kept: {}", copy.display());
    Ok(copy.file_name().unwrap_or_default().to_string_lossy().into_owned())
}

/// What the name of such a copy says. It is none from before an update: it
/// holds what this build changed.
const BEFORE_REPAIR: &str = "before-repair";

/// Whether the file `name` beside the store is one, by its name.
pub(super) fn is_from_before_a_repair(path: &Path, name: &str) -> bool {
    name.starts_with(&format!("{}.{BEFORE_REPAIR}.", path.file_name().unwrap_or_default().to_string_lossy()))
}

/// What the name of a copy says, of a store with that schema.
fn copy_of(schema: i64) -> String {
    format!("v{schema}")
}

/// Whether the file `name` beside the store is such a copy, by its name.
pub(super) fn is_from_before_a_change(path: &Path, name: &str) -> bool {
    let store = format!("{}.v", path.file_name().unwrap_or_default().to_string_lossy());
    name.strip_prefix(&store).is_some_and(|rest| rest.starts_with(|first: char| first.is_ascii_digit()))
}

/// All of it in one transaction: the store is the old one or the new one.
/// False when it was written to since `version`, so that the copy is not of
/// it; nothing was changed then.
fn migrate(conn: &Connection, version: i64, schema: i64, now: f64) -> Result<bool> {
    let tx = Transaction::new_unchecked(conn, TransactionBehavior::Immediate)?;
    if data_version(&tx)? != version {
        return Ok(false);
    }
    migrations::to_current(&tx, schema, now)?;
    for table in missing(&tx)? {
        tx.execute_batch(table)?;
    }
    tx.commit()?;
    Ok(true)
}

/// How each of [`TABLES`] is made that is not there. What is there says what
/// was done already; there is no other mark of it.
pub(super) fn missing(conn: &Connection) -> Result<Vec<&'static str>> {
    let mut missing = Vec::new();
    for (name, made) in TABLES {
        if !has_table(conn, name)? {
            missing.push(made);
        }
    }
    Ok(missing)
}

/// `account`: a running total's own dates, beside `tally` and under its key.
/// `base_at` is empty where the base is not known; `own_at` is the total's
/// date, where `tally.at` may be that of a later call. The three amounts keep
/// totals and calls apart, and are empty where they are to be worked out anew.
///
/// `set_aside`: what could not be read or booked, as it came.
///
/// `correction`: a double count the user decided about: the tokens that were
/// taken out of the bucket, or left in it, and the calls they are of.
const TABLES: [(&str, &str); 3] = [
    (
        "account",
        "CREATE TABLE account (
            key BLOB PRIMARY KEY,
            session INTEGER NOT NULL REFERENCES session(id),
            model TEXT NOT NULL,
            began REAL NOT NULL,
            base_at REAL,
            own_at REAL NOT NULL,
            level TEXT,
            unexplained TEXT,
            before_base TEXT
        ) WITHOUT ROWID;",
    ),
    (
        "set_aside",
        "CREATE TABLE set_aside (
            id INTEGER PRIMARY KEY,
            at REAL NOT NULL,
            reason TEXT NOT NULL,
            raw TEXT NOT NULL
        );",
    ),
    (
        "correction",
        "CREATE TABLE correction (
            id INTEGER PRIMARY KEY,
            session INTEGER NOT NULL REFERENCES session(id),
            model TEXT NOT NULL,
            start REAL NOT NULL,
            tokens TEXT NOT NULL,
            first_at REAL NOT NULL,
            last_at REAL NOT NULL,
            calls INTEGER NOT NULL,
            decision TEXT NOT NULL
        );",
    ),
];

