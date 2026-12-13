//! Durable opaque JSON documents owned by the webview: the deck state
//! ([F7], `deck.json`) and the app settings ([F6], `settings.json`).
//!
//! All schema knowledge (validation, versioning, migration) lives in
//! `src/domain/deck/persist.ts` / `src/domain/settings`, next to the models it
//! mirrors; this adapter only moves the bytes durably. The documents live
//! under `<keepdeck_home>` (legacy installs are adopted by
//! `crate::migration`). Writes are atomic (tmp + rename) so a crash
//! mid-write can never leave a torn document, and a document the webview
//! rejects is quarantined to a `.bak` sibling instead of being overwritten
//! by the next save.

use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

use keepdeck_fs::{quarantine, snapshot};

const DECK_FILE: &str = "deck.json";
const SETTINGS_FILE: &str = "settings.json";
const USAGE_CACHE_FILE: &str = "usage-cache.json";
const ACHIEVEMENTS_FILE: &str = "achievements.json";
const DIGEST_FILE: &str = "digest.json";

/// The stored deck JSON, or `None` on first run. `(async)`, like every
/// command here: disk IO stays off the main thread (the frontend already
/// serializes saves, so ordering is preserved).
#[tauri::command(async)]
pub fn deck_state_load() -> Result<Option<String>, String> {
    load(&state_path()?).map_err(|e| e.to_string())
}

/// Persist the deck JSON (already serialized and versioned by the webview).
/// Only the copy that owns the settings folder runs at all, so it is the one
/// writer.
#[tauri::command(async)]
pub fn deck_state_save(json: String) -> Result<(), String> {
    save_atomic(&state_path()?, &json).map_err(|e| e.to_string())
}

/// The webview failed to parse/validate the stored deck — keep the evidence
/// as `deck.json.bak` so the next save can't silently destroy it.
#[tauri::command(async)]
pub fn deck_state_quarantine() -> Result<(), String> {
    quarantine(&state_path()?).map_err(|e| e.to_string())
}

/// The last-known usage snapshot (account rate-limit windows), or `None`.
/// A CACHE, not a document: the webview validates tolerantly and a bad file
/// just means an empty bar until fresh reports — no quarantine ceremony.
#[tauri::command(async)]
pub fn usage_cache_load() -> Result<Option<String>, String> {
    load(&usage_cache_path()?).map_err(|e| e.to_string())
}

/// Persist the usage snapshot (already serialized by the webview).
#[tauri::command(async)]
pub fn usage_cache_save(json: String) -> Result<(), String> {
    save_atomic(&usage_cache_path()?, &json).map_err(|e| e.to_string())
}

/// The achievement ids the user has already been congratulated for. A CACHE
/// like the usage snapshot — tolerant webview read, no quarantine: the worst
/// a bad file causes is one repeated congratulation.
#[tauri::command(async)]
pub fn achievements_load() -> Result<Option<String>, String> {
    load(&achievements_path()?).map_err(|e| e.to_string())
}

/// Persist the congratulated set (already serialized by the webview).
#[tauri::command(async)]
pub fn achievements_save(json: String) -> Result<(), String> {
    save_atomic(&achievements_path()?, &json).map_err(|e| e.to_string())
}

/// The week the weekly digest last reported. A CACHE like the congratulated
/// set — tolerant webview read, no quarantine: the worst a bad file causes is
/// one repeated digest.
#[tauri::command(async)]
pub fn digest_load() -> Result<Option<String>, String> {
    load(&doc_path(DIGEST_FILE)?).map_err(|e| e.to_string())
}

/// Persist the digest's last week (already serialized by the webview).
#[tauri::command(async)]
pub fn digest_save(json: String) -> Result<(), String> {
    save_atomic(&doc_path(DIGEST_FILE)?, &json).map_err(|e| e.to_string())
}

/// The stored settings JSON, or `None` on first run ([F6]).
#[tauri::command(async)]
pub fn settings_load() -> Result<Option<String>, String> {
    load(&settings_path()?).map_err(|e| e.to_string())
}

/// Persist the settings JSON (already serialized and versioned by the webview).
#[tauri::command(async)]
pub fn settings_save(json: String) -> Result<(), String> {
    save_atomic(&settings_path()?, &json).map_err(|e| e.to_string())
}

/// The webview failed to parse the stored settings — keep the evidence as
/// `settings.json.bak` (the file is hand-editable, so a typo must not be
/// silently destroyed by the next save).
#[tauri::command(async)]
pub fn settings_quarantine() -> Result<(), String> {
    quarantine(&settings_path()?).map_err(|e| e.to_string())
}

/// Keep a copy of the settings before an app update — the restore point and
/// the evidence if the document comes back changed. See [`snapshot`].
#[tauri::command(async)]
pub fn settings_snapshot() -> Result<(), String> {
    snapshot(&settings_path()?).map_err(|e| e.to_string())
}

fn state_path() -> Result<PathBuf, String> {
    doc_path(DECK_FILE)
}

fn settings_path() -> Result<PathBuf, String> {
    doc_path(SETTINGS_FILE)
}

fn usage_cache_path() -> Result<PathBuf, String> {
    doc_path(USAGE_CACHE_FILE)
}

fn achievements_path() -> Result<PathBuf, String> {
    doc_path(ACHIEVEMENTS_FILE)
}

fn doc_path(file: &str) -> Result<PathBuf, String> {
    let dir = crate::paths::keepdeck_home().ok_or("no home directory for app state")?;
    Ok(dir.join(file))
}

fn load(path: &Path) -> io::Result<Option<String>> {
    match fs::read_to_string(path) {
        Ok(json) => Ok(Some(json)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

fn save_atomic(path: &Path, json: &str) -> io::Result<()> {
    keepdeck_fs::write_atomic(path, json.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::{load, save_atomic};
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU32, Ordering};

    static SEQ: AtomicU32 = AtomicU32::new(0);

    /// A unique temp file path per test (std-only; no tempfile dependency).
    fn temp_deck() -> PathBuf {
        std::env::temp_dir()
            .join(format!(
                "kd-state-test-{}-{}",
                std::process::id(),
                SEQ.fetch_add(1, Ordering::Relaxed)
            ))
            .join("deck.json")
    }

    #[test]
    fn round_trips_and_overwrites_atomically() {
        let path = temp_deck();
        assert_eq!(load(&path).unwrap(), None); // first run

        save_atomic(&path, r#"{"version":1}"#).unwrap();
        assert_eq!(load(&path).unwrap().as_deref(), Some(r#"{"version":1}"#));

        save_atomic(&path, r#"{"version":1,"activeId":"ws-2"}"#).unwrap();
        assert_eq!(
            load(&path).unwrap().as_deref(),
            Some(r#"{"version":1,"activeId":"ws-2"}"#)
        );
        // The tmp staging file never survives a completed save.
        assert!(!path.with_extension("json.tmp").exists());
    }
}
