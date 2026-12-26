//! The files a database lies in.

use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

/// The files of a database: the main file, its write-ahead log and the
/// log's index, and the journal of a change cut short. Any of them left
/// beside another database would be played into that one, and every check
/// would call it sound.
pub(crate) fn files_of(path: &Path) -> [PathBuf; 4] {
    let with = |suffix: &str| {
        let mut name = path.as_os_str().to_owned();
        name.push(suffix);
        PathBuf::from(name)
    };
    [path.to_path_buf(), with("-wal"), with("-shm"), with("-journal")]
}

/// Remove the database at `path` with all its files, whichever of them are
/// there: one killed while it was written leaves its journal too. Each is
/// tried, and the first that cannot be removed is told.
pub fn remove(path: &Path) -> io::Result<()> {
    let mut removed = Ok(());
    for file in files_of(path) {
        match std::fs::remove_file(file) {
            Err(error) if error.kind() != ErrorKind::NotFound => removed = removed.and(Err(error)),
            _ => {}
        }
    }
    removed
}
