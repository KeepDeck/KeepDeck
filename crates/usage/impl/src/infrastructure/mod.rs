//! The machines at work: their handlers and what lies between them, the store
//! and the way old stores are brought to its schema, the price list, and the
//! small files of the awards, the digest and the days of activity.

pub mod activity;
pub mod awards;
pub mod digest;
pub mod doors;
mod files;
pub mod ledger;
mod legacy_migration;
mod migrations;
pub mod price_list;
pub mod prices;
pub mod publisher;
pub mod wire;

use std::ffi::OsStr;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};
use std::{fs, io};

/// What the log files its lines under.
const LOG: &str = "usage";

/// By the wall clock, unix ms.
fn now() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0.0, |since| since.as_millis() as f64)
}

/// The copies kept of a file, and what was put aside from its place: by their
/// names, `<file>.*.bak`.
fn kept_beside(path: &Path) -> io::Result<Vec<String>> {
    let file = format!("{}.", path.file_name().unwrap_or_default().to_string_lossy());
    let mut names = Vec::new();
    for entry in fs::read_dir(path.parent().unwrap_or(Path::new(".")))? {
        let name = entry?.file_name().to_string_lossy().into_owned();
        if name.starts_with(&file) && Path::new(&name).extension() == Some(OsStr::new("bak")) {
            names.push(name);
        }
    }
    names.sort();
    Ok(names)
}
