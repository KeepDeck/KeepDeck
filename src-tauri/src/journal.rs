//! Tauri doors for the project session journal (`journal.jsonl`).

use keepdeck_lifecycle::{
    domain::{ids::ProjectId, session_history::JournalCleanupLine},
    infrastructure::session_history,
};
use std::{collections::HashSet, io, path::PathBuf};

/// Bring an older build's journal to this version. Run before the window is
/// built: everything that reads the file expects the current lines.
pub fn upgrade() -> io::Result<()> {
    session_history::upgrade(&journal_path().map_err(io::Error::other)?)
}

#[tauri::command(async)]
pub fn journal_load() -> Result<Vec<String>, String> {
    session_history::load(&journal_path()?).map_err(|error| error.to_string())
}

#[tauri::command(async)]
pub fn journal_append(lines: Vec<String>) -> Result<(), String> {
    session_history::append(&journal_path()?, &lines).map_err(|error| error.to_string())
}

#[tauri::command(async)]
pub fn journal_compact(expected: Vec<String>, lines: Vec<String>) -> Result<(), String> {
    session_history::compact(&journal_path()?, &expected, &lines).map_err(|error| error.to_string())
}

#[tauri::command(async)]
pub fn journal_prune(
    expected: Vec<String>,
    decoded: Vec<JournalCleanupLine>,
    eligible: HashSet<ProjectId>,
) -> Result<usize, String> {
    session_history::prune(&journal_path()?, &expected, &decoded, &eligible)
        .map_err(|error| error.to_string())
}

fn journal_path() -> Result<PathBuf, String> {
    let dir = crate::paths::keepdeck_home().ok_or("no home directory for app state")?;
    Ok(dir.join("journal.jsonl"))
}
