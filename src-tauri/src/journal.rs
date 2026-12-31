//! `journal.jsonl` — the workspace session journal's event log ([F8]).
//!
//! Unlike the opaque JSON *documents* in `crate::state`, this is an append-
//! only line log: a save appends encoded event lines instead of rewriting the
//! file, so every event is durable the moment it happened (no debounce loss,
//! no quit race) and a crash can tear at most the final line — which the
//! webview-side decoder skips. All schema knowledge (codec, folding, per-line
//! versioning, compaction policy) lives in `src/domain/journal`; these
//! commands only move bytes.

use keepdeck_fs::jsonl::{append, join};
use std::fs;
use std::io::{self, ErrorKind};
use std::path::PathBuf;

const JOURNAL_FILE: &str = "journal.jsonl";

/// Every stored line, in order (empty on first run). A torn final line is
/// returned as-is — classifying it is the decoder's job, not ours.
#[tauri::command(async)]
pub fn journal_load() -> Result<Vec<String>, String> {
    load(&journal_path()?).map_err(|e| e.to_string())
}

/// Append encoded lines as one write, synced to disk before returning.
#[tauri::command(async)]
pub fn journal_append(lines: Vec<String>) -> Result<(), String> {
    append(&journal_path()?, &lines).map_err(|e| e.to_string())
}

/// Rewrite the whole log (compaction) with the same atomicity as a document
/// save. The frontend serializes this against appends — it never issues both
/// concurrently.
#[tauri::command(async)]
pub fn journal_compact(lines: Vec<String>) -> Result<(), String> {
    let joined = join(&lines).map_err(|e| e.to_string())?;
    keepdeck_fs::write_atomic(&journal_path()?, joined.as_bytes())
        .map_err(|e| e.to_string())
}

fn journal_path() -> Result<PathBuf, String> {
    let dir = crate::paths::keepdeck_home().ok_or("no home directory for app state")?;
    Ok(dir.join(JOURNAL_FILE))
}

// Keep UTF-8 strict so compaction cannot write replacement characters back to disk.
fn load(path: &std::path::Path) -> io::Result<Vec<String>> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(text
            .lines()
            .filter(|l| !l.trim().is_empty())
            .map(str::to_owned)
            .collect()),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn load_missing_file_is_empty() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(load(&dir.path().join("journal.jsonl")).unwrap(), Vec::<String>::new());
    }

    #[test]
    fn load_skips_blank_lines_and_keeps_the_first_binding_after_a_torn_line() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(JOURNAL_FILE);
        let old = r#"{"e":"wsDeleted","v":1,"wsId":"old","at":"1"}"#;
        let torn = r#"{"e":"bound","v":1,"#;
        let binding = concat!(
            r#"{"e":"bound","v":1,"wsId":"ws","record":{"agent":"codex","sessionId":"new","#,
            r#""cwd":"/b","transcriptPath":"/b/trace","boundAt":"2","paneId":"p"}}"#,
        );
        fs::write(&path, format!("{old}\n\n{torn}")).unwrap();
        append(&path, &[binding.into()]).unwrap();
        assert_eq!(load(&path).unwrap(), [old, torn, binding]);
    }
}
