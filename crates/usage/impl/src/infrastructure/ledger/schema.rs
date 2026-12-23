//! Bringing the store to what this build needs, a checked copy of it first.
//!
//! WITHOUT A GOOD COPY NOTHING CHANGES: a store of an older schema has no
//! place for a booking, so it waits, and is tried again as long as the app
//! runs.
//!
//! The change done, the room it freed goes back to the disk. That is no part
//! of it: a store that keeps its room is as good, and the next start tries
//! again.

#[cfg(test)]
mod tests;

use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use keepdeck_sqlite::{check, free_space, keep_copy, last_written, remove_half_copies, Depth, Error, NotKept, Result};
use rusqlite::{Connection, Transaction, TransactionBehavior};

use super::store::{connect, data_version, has_table, Store};
use super::{prices, restore, trouble, LOG};
use crate::domain::catalogue::SeedHistory;
use crate::domain::ledger::{NoBackup, Trouble, TroubleCode};
use crate::domain::restore::{which_stays, Copy};
use crate::domain::room::{rewrite, Pages, Rewrite};
use crate::infrastructure::{kept_beside, migrations};

/// The schema this build writes. Raised by a migration, never by a wipe.
pub const SCHEMA_VERSION: i64 = 5;

/// How often a copy is made again because the store was written to after it.
const TRIES: u32 = 3;

/// Open the store at `path`, made if there is none, and bring it to what this
/// build needs, a restore that was cut short ended first. Beside it, the copy
/// that was made of it, if it was changed.
pub fn prepare(path: &Path, seed: &SeedHistory, number: i64, now: f64) -> std::result::Result<(Store, Option<PathBuf>), Trouble> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(|error| refused(error.to_string()))?;
    }
    restore::finish(path).map_err(trouble)?;
    // Any other copy is made again where it was cut short; whether a repair is
    // asked for again is the user's to say.
    remove_half_copies(path, BEFORE_REPAIR);
    if fs::metadata(path).map_or(0, |file| file.len()) == 0 {
        let kept = kept_beside(path).map_err(|error| refused(error.to_string()))?;
        if !kept.is_empty() {
            return Err(Trouble { code: TroubleCode::Gone, why: kept.join(", ") });
        }
    }
    let mut conn = connect(path, true).map_err(trouble)?;
    let copy = migrated(&conn, path, now, keep_copy)?;
    // Kept in the file: only a new store, or one put back from a copy, is not
    // in it yet.
    conn.pragma_update(None, "journal_mode", "WAL").map_err(|error| trouble(error.into()))?;
    let changed = prices::adopt(&mut conn, seed, now).map_err(trouble)?;
    if changed > 0 {
        log::info!(target: LOG, "the shipped price history changed {changed} rows of the journal");
    }
    if let Err(why) = give_back_room(&conn, path) {
        log::warn!(target: LOG, "the store keeps the room it does not need: {why:?}");
    }
    Ok((Store::on(conn, number), copy))
}

fn refused(why: String) -> Trouble {
    Trouble { code: TroubleCode::Refused, why }
}

/// Bring the store to this build's schema, or leave it as it was and say why.
/// `keep` makes the copy, named after what it is told; which one it is, or
/// none if nothing had to change.
fn migrated(
    conn: &Connection,
    path: &Path,
    now: f64,
    keep: impl Fn(&Path, &str) -> std::result::Result<PathBuf, NotKept>,
) -> std::result::Result<Option<PathBuf>, Trouble> {
    for _ in 0..TRIES {
        // Ahead of anything read: what changes from here on is noticed.
        let version = data_version(conn).map_err(trouble)?;
        let schema: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0)).map_err(|error| trouble(error.into()))?;
        if schema > SCHEMA_VERSION {
            return Err(Trouble { code: TroubleCode::Newer, why: format!("schema {schema}") });
        }
        if schema == SCHEMA_VERSION {
            return Ok(None);
        }
        // Nothing is lost with a store that holds nothing.
        let copy = match has_table(conn, "meta").map_err(trouble)? {
            true => Some(keep(path, &copy_of(schema)).map_err(no_copy)?),
            false => None,
        };
        if let Some(copy) = &copy {
            log::info!(target: LOG, "a copy of the store as it was is kept: {}", copy.display());
        }
        if migrate(conn, version, schema, now).map_err(trouble)? {
            return Ok(copy);
        }
    }
    Err(refused("the store was written to after each copy".to_string()))
}

fn no_copy(why: NotKept) -> Trouble {
    match why {
        NotKept::NoRoom { needed, free } => {
            Trouble { code: TroubleCode::Full, why: format!("a copy of the store needs {needed} bytes, and {free} are free") }
        }
        NotKept::Differs(_) => refused(format!("{why:?}")),
        NotKept::Failed(error) => trouble(error),
    }
}

/// Rewrite the store without the pages it does not use, once they are many: a
/// change of the schema leaves more of them than bookings fill in months.
/// That they are there says that it is due, also after a kill.
fn give_back_room(conn: &Connection, path: &Path) -> Result<()> {
    let pragma = |name: &str| conn.query_row(&format!("PRAGMA {name}"), [], |r| r.get::<_, i64>(0).map(i64::unsigned_abs));
    let pages = Pages { all: pragma("page_count")?, free: pragma("freelist_count")?, bytes: pragma("page_size")? };
    let (unused, room) = (pages.free * pages.bytes, free_space(path)?);
    match rewrite(pages, room) {
        Rewrite::Now => {}
        Rewrite::NotWorthIt => return Ok(()),
        Rewrite::NoRoom { needed } => {
            log::warn!(target: LOG, "the store keeps {unused} bytes it does not need: rewriting it takes {needed} and {room} are free");
            return Ok(());
        }
    }
    conn.execute_batch("VACUUM")?;
    // Until then the file is as large as it was, and the log beside it too.
    conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))?;
    log::info!(target: LOG, "the store gave {unused} bytes back to the disk");
    Ok(())
}

/// Delete the copies of the store at `path` from before a change of ours that
/// are too many beside the one that stays, `made` for the last change if there
/// was one. Not before that one is seen to be sound: were it not, any other
/// would be better than none.
pub fn leave_one_copy(path: &Path, made: Option<&Path>) -> Result<()> {
    let io = |error: std::io::Error| Error::Other { detail: error.to_string() };
    let mut copies = Vec::new();
    for name in kept_beside(path).map_err(io)?.into_iter().filter(|name| is_from_before_a_change(path, name)) {
        copies.push(Copy { at: written_at(&path.with_file_name(&name)).map_err(io)?, name });
    }
    let made = made.and_then(|made| made.file_name()).map(|name| name.to_string_lossy());
    let Some((stays, too_many)) = which_stays(&copies, made.as_deref()).filter(|(_, too_many)| !too_many.is_empty()) else { return Ok(()) };
    check(&path.with_file_name(&stays.name), Depth::Full)?;
    for copy in too_many {
        fs::remove_file(path.with_file_name(&copy.name)).map_err(io)?;
        log::info!(target: LOG, "an older copy of the store is gone: {}. {} is kept", copy.name, stays.name);
    }
    Ok(())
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
        Some(name) => {
            // The copy is there, whatever comes of that.
            let _ = keepdeck_fs::finish_placing(&path.with_file_name(&name));
            Ok(name)
        }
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

/// When the store or a copy of it was last written to, unix ms.
pub(super) fn written_at(path: &Path) -> std::io::Result<f64> {
    Ok(last_written(path)?.duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as f64)
}

/// What the name of a copy says, of a store with that schema.
fn copy_of(schema: i64) -> String {
    format!("v{schema}")
}

/// Whether the file `name` beside the store is such a copy, by its name. Only
/// what [`keep_copy`] names so is one, a second one with a 2 and so on: any
/// other is somebody else's.
pub(super) fn is_from_before_a_change(path: &Path, name: &str) -> bool {
    let store = format!("{}.v", path.file_name().unwrap_or_default().to_string_lossy());
    let number = |text: &str| text.parse::<u32>().ok().filter(|number| number.to_string() == text);
    let Some(numbers) = name.strip_prefix(&store).and_then(|rest| rest.strip_suffix(".bak")) else { return false };
    match numbers.split_once('.') {
        None => number(numbers).is_some(),
        Some((schema, nth)) => number(schema).is_some() && number(nth).is_some_and(|nth| nth > 1),
    }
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
    tx.commit()?;
    Ok(true)
}
