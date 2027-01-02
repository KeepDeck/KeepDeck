//! Both roster files once called a seat's project its `workspace`. The key is
//! renamed in the file itself before anything reads it, so a file is written
//! in the new form even when none of its grants changes.

use super::{read_file, write_file};
use crate::domain::machine::{Roster, StoredLimit};
use serde::{de::DeserializeOwned, Deserialize};
use serde_json::{Map, Value};
use std::io;
use std::path::Path;

/// The limit goes first, as it does when the registry is settled.
pub(super) fn carry_over(active: &Path, limit: &Path) -> io::Result<()> {
    file::<StoredLimit>(limit, |document| {
        // A bare limit is keyed by assignment id, and `seen` is no id.
        if document.get("seen").is_none() {
            return owners(Some(document));
        }
        let seen = owners(document.pointer_mut("/seen/kept"));
        let unseen = owners(document.pointer_mut("/unseen/kept"));
        seen || unseen
    })?;
    file::<Roster>(active, |document| owners(Some(document)))
}

/// A file that would not read as `T` once renamed keeps its bytes: the read
/// that follows reports it, and it stays as evidence.
fn file<T: DeserializeOwned>(path: &Path, rename: impl FnOnce(&mut Value) -> bool) -> io::Result<()> {
    let Some(mut document) = read_file::<Value>(path)? else {
        return Ok(());
    };
    if rename(&mut document) && T::deserialize(&document).is_ok() {
        write_file(path, &document)?;
    }
    Ok(())
}

/// Whether any seat of this roster still named its project the old way.
fn owners(roster: Option<&mut Value>) -> bool {
    let mut renamed = false;
    let seats = roster.and_then(Value::as_object_mut).into_iter().flat_map(Map::values_mut);
    for seat in seats.filter_map(Value::as_object_mut) {
        if let Some(project) = seat.remove("workspace") {
            seat.insert("project".into(), project);
            renamed = true;
        }
    }
    renamed
}
