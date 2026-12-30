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

use crate::lifecycle::Lifecycle;
use keepdeck_fs::{quarantine, snapshot};
use keepdeck_lifecycle::domain::command::Revision;
use keepdeck_lifecycle::domain::machine::{Event, PageEvent, SavedSeat};
use keepdeck_lifecycle::infrastructure::memberships::Memberships;
use keepdeck_lifecycle::domain::model::{Answer, Reply};
use keepdeck_lifecycle::infrastructure::requester::reply;
use tauri::{Runtime, Webview};
use tokio::sync::{Mutex, MutexGuard};

const DECK_FILE: &str = "deck.json";
const SETTINGS_FILE: &str = "settings.json";

/// A page joins the live machine and takes over the file under the same
/// lock. An older write either finishes first or cannot reach the file.
#[derive(Default)]
pub struct DeckFile(Mutex<Pages>);

#[derive(Default)]
pub(crate) struct Pages {
    issued: u64,
    active: Option<u64>,
    pub(crate) document: bool,
    pub(crate) memberships: Memberships,
}

impl DeckFile {
    pub(crate) async fn acquire(&self, page: u64) -> Result<MutexGuard<'_, Pages>, String> {
        let current = self.0.lock().await;
        if current.active != Some(page) {
            return Err("stalePage".into());
        }
        Ok(current)
    }
}

#[tauri::command]
pub async fn deck_connect<R: Runtime>(
    webview: Webview<R>,
    file: tauri::State<'_, DeckFile>,
    lifecycle: tauri::State<'_, Lifecycle>,
) -> Result<Answer, String> {
    if webview.label() != crate::window_frame::MAIN {
        return Err("wrongWindow".into());
    }
    let mut current = file.0.lock().await;
    // Reserve before awaiting the answer. Losing the response must never
    // resurrect the outgoing writer or reuse a possibly accepted number.
    let page = current.issued.checked_add(1).ok_or("pageLimit")?;
    current.issued = page;
    current.active = None;
    current.document = false;
    let result = lifecycle.requester().request(|ask| Event::ActivatePage { ask, page }).await;
    match reply(result) {
        Reply::Answered { answer: answer @ Answer::PageActivated { .. } } => {
            current.active = Some(page);
            Ok(answer)
        }
        _ => Err("pageUnavailable".into()),
    }
}

#[tauri::command]
pub async fn deck_state_load(file: tauri::State<'_, DeckFile>, page: u64) -> Result<Option<String>, String> {
    let mut current = file.acquire(page).await?;
    let json = load(&state_path()?).map_err(|e| e.to_string())?;
    current.document = json.is_some();
    Ok(json)
}

#[tauri::command]
pub async fn deck_state_save(
    file: tauri::State<'_, DeckFile>,
    lifecycle: tauri::State<'_, Lifecycle>,
    page: u64,
    revision: Revision,
    json: String,
    seats: Vec<SavedSeat>,
) -> Result<(), String> {
    let mut current = file.acquire(page).await?;
    let path = state_path()?;
    let requester = lifecycle.requester();
    let states = requester.machine().state();
    let change = {
        let state = states.borrow();
        if !state.value.accepts_revision(revision) {
            return Err("stalePage".into());
        }
        state.value.prepare_memberships(&seats)
    };
    let written = current.memberships.save(&seats, change, || save_atomic(&path, &json)).map_err(|e| e.to_string())?;
    // A subsequent writer must see both the retired grants and the spent
    // candidates. A notification of equal bytes alone cannot issue either.
    if let Some(write) = written {
        let answer = requester.request(|ask| Event::Page {
            page, event: PageEvent::MembershipsSaved { ask, revision, write },
        }).await;
        if !matches!(reply(answer), Reply::Answered { answer: Answer::MembershipsSaved }) {
            return Err("pageUnavailable".into());
        }
    } else {
        requester.send(Event::Page { page, event: PageEvent::DeckSaved { revision } });
    }
    Ok(())
}

#[tauri::command]
pub async fn deck_state_quarantine(file: tauri::State<'_, DeckFile>, page: u64) -> Result<(), String> {
    let _guard = file.acquire(page).await?;
    quarantine(&state_path()?).map_err(|e| e.to_string())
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
