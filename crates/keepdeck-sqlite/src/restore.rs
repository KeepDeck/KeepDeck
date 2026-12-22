//! The moves of a restore. The candidate is built and checked beside the
//! database before anything is moved; the database goes aside whole, never
//! deleted and never over another; and a step the disk refuses leaves
//! everything where it was.

use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

use crate::copy::{check, Depth};
use crate::error::{refused, Error, Result, Step};

/// The files of a database: the main file, its write-ahead log and the
/// log's index.
fn files_of(path: &Path) -> [PathBuf; 3] {
    let with = |suffix: &str| {
        let mut name = path.as_os_str().to_owned();
        name.push(suffix);
        PathBuf::from(name)
    };
    [path.to_path_buf(), with("-wal"), with("-shm")]
}

/// Move a database aside, with its log. It is the evidence, and what a
/// recovery by hand works from. Nothing there, nothing moved.
pub fn set_aside(path: &Path, aside: &Path) -> Result<()> {
    move_files(path, aside).map_err(|e| refused(Step::MoveAside, path, e))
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
    if let Some(dir) = path.parent() {
        // The renames themselves are on the disk, not only the files.
        let _ = std::fs::File::open(dir).and_then(|dir| dir.sync_all());
    }
    Ok(())
}

/// Move a database's files from one name to another. Nothing moves unless
/// all three names are free: over another file it would be lost, and a log
/// left under the new name would be read as this database's own. A failure
/// halfway moves back what had moved.
fn move_files(from: &Path, to: &Path) -> io::Result<()> {
    let targets = files_of(to);
    for target in &targets {
        match std::fs::symlink_metadata(target) {
            Ok(_) => return Err(io::Error::from(ErrorKind::AlreadyExists)),
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            Err(e) => return Err(e),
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
