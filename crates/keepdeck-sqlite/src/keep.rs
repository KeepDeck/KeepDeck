//! A copy kept until a person removes it: numbered, checked, and compared
//! with the database whole.

use std::path::{Path, PathBuf};

use crate::copy::{check, compare, copy, free_space, place_copy, Depth, Difference};
use crate::error::{refused, Error, Result, Step};
use crate::files::{files_of, remove};

/// How often a copy is taken when the database is written to meanwhile.
const TRIES: u32 = 3;

/// Why no copy was kept. The database is as it was.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotKept {
    /// The disk has less room than a copy and what is done after it may take,
    /// in bytes.
    NoRoom { needed: u64, free: u64 },
    /// The copy is not the database, however often it was taken.
    Differs(Difference),
    Failed(Error),
}

impl From<Error> for NotKept {
    fn from(error: Error) -> NotKept {
        NotKept::Failed(error)
    }
}

/// Keep a copy of the database at `path` beside it, and answer its name: the
/// first free one of [`keepdeck_fs::kept_names`]. It is checked in full and
/// compared with the database table by table before it has that name. A sound
/// copy with the same content that is there already — of an attempt cut short
/// after it — is that copy, and no second is made; any other stays, and is
/// never written over.
pub fn keep_copy(path: &Path, label: &str) -> std::result::Result<PathBuf, NotKept> {
    for name in keepdeck_fs::kept_names(path, label) {
        if keepdeck_fs::finish_placing(&name).map_err(|error| refused(Step::PlaceCopy, &name, error))? {
            if is_copy_of(path, &name) {
                return Ok(name);
            }
            continue;
        }
        room_for(path)?;
        let built = keepdeck_fs::building(&name);
        let taken = take(path, &built, copy);
        if taken.is_err() {
            let _ = remove(&built);
        }
        taken?;
        place_copy(&built, &name)?;
        return Ok(name);
    }
    unreachable!("the names never end")
}

/// Remove what every [`keep_copy`] of that label that was killed left half
/// made, for one that may never be asked for again. Not while one is at work.
/// What cannot be removed stays.
pub fn remove_half_copies(path: &Path, label: &str) {
    for name in keepdeck_fs::kept_names(path, label) {
        let _ = remove(&keepdeck_fs::building(&name));
        // None is built beside a later name than the first free one.
        if std::fs::symlink_metadata(&name).is_err() {
            return;
        }
    }
}

/// One that cannot be read is none: another is made.
fn is_copy_of(path: &Path, kept: &Path) -> bool {
    check(kept, Depth::Full).is_ok() && compare(path, kept) == Ok(None)
}

/// Twice the database with its log: once for the copy, once for what the
/// database may grow by when it is changed after it.
fn room_for(path: &Path) -> std::result::Result<(), NotKept> {
    let [file, log, ..] = files_of(path);
    let size = |path: &Path| std::fs::metadata(path).map_or(0, |file| file.len());
    let needed = 2 * (size(&file) + size(&log));
    let free = free_space(path)?;
    if free < needed {
        return Err(NotKept::NoRoom { needed, free });
    }
    Ok(())
}

/// Take a copy that is sound and the same. One that differs may only have
/// been overtaken by a writer, so it is taken again.
fn take(path: &Path, built: &Path, copy: impl Fn(&Path, &Path) -> Result<()>) -> std::result::Result<(), NotKept> {
    let mut tries = 1;
    loop {
        copy(path, built)?;
        check(built, Depth::Full)?;
        match compare(path, built)? {
            None => return Ok(()),
            Some(difference) if tries == TRIES => return Err(NotKept::Differs(difference)),
            Some(_) => tries += 1,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::Connection;
    use std::cell::Cell;

    /// How often a copy is taken while a writer overtakes the first `writes`
    /// of them, and what comes of it.
    fn overtaken(writes: u32) -> (u32, std::result::Result<(), NotKept>) {
        let dir = tempfile::tempdir().unwrap();
        let (path, built) = (dir.path().join("a.db"), dir.path().join("a.tmp"));
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch("CREATE TABLE t (n)").unwrap();
        let taken = Cell::new(0);
        let outcome = take(&path, &built, |path, to| {
            copy(path, to)?;
            taken.set(taken.get() + 1);
            if taken.get() <= writes {
                conn.execute("INSERT INTO t VALUES (1)", []).unwrap();
            }
            Ok(())
        });
        (taken.get(), outcome)
    }

    #[test]
    fn a_copy_overtaken_by_a_writer_is_taken_again_but_not_for_ever() {
        assert_eq!(overtaken(0), (1, Ok(())));
        assert_eq!(overtaken(2), (3, Ok(())));
        let differs = Difference::Rows { table: "t".into(), left: 3, right: 2 };
        assert_eq!(overtaken(3), (3, Err(NotKept::Differs(differs))));
    }
}
