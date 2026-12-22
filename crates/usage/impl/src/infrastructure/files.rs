//! What the small files in KeepDeck's home have in common: how they are read,
//! and the copies kept of them.

use std::fs;
use std::io::{self, ErrorKind};
use std::path::Path;

use keepdeck_fs::{keep_copy, kept_names};

use super::LOG;
use crate::domain::files::Read;

/// What `path` holds, by `decode`, which knows its form.
pub fn read<T>(path: &Path, decode: impl Fn(&[u8]) -> Option<T>) -> Read<T> {
    match fs::read(path) {
        Ok(bytes) => decode(&bytes).map_or(Read::NotUnderstood, Read::Held),
        Err(error) if error.kind() == ErrorKind::NotFound => Read::Missing,
        Err(error) => {
            log::warn!(target: LOG, "{} cannot be read: {error}", path.display());
            Read::Refused
        }
    }
}

/// Keep a copy of a file that is not understood. Its name.
pub fn keep_damaged(path: &Path) -> io::Result<String> {
    let kept = keep_copy(path, "unreadable")?;
    Ok(kept.file_name().unwrap_or_default().to_string_lossy().into_owned())
}

/// Keep a copy of a file as `version` left it. One is enough: what the file
/// came to hold since is in every file written from now on.
pub fn keep_way_back(path: &Path, version: u64) -> io::Result<()> {
    let label = format!("v{version}");
    for name in kept_names(path, &label).take(1) {
        if name.try_exists()? {
            return Ok(());
        }
    }
    keep_copy(path, &label).map(|_| ())
}

/// What was done, or none and a line in the log.
pub fn logged<T, E: std::fmt::Display>(done: Result<T, E>, what: &str) -> Option<T> {
    done.inspect_err(|why| log::warn!(target: LOG, "{what}: {why}")).ok()
}
