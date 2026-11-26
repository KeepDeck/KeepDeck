//! Tasks: the team-owned board of work orders, every board in ONE
//! database (keepdeck-tasks). The store owns the disk; the TS domain owns
//! every rule about what a board holds; the TS owner keeps the live board
//! and hands the store the change from what the database confirmed.
//! No display server and no delivery: a task never reaches an agent on
//! its own — the board is a record (the user's decision, 2026-09-19).

mod store;

use tauri::State;

pub use store::TasksStore;

use keepdeck_tasks::infrastructure::base::now_ms;
use keepdeck_tasks::infrastructure::store::{
    Applied, ChangeSet, LegacyBoard, MigrationSource, MigrationState, SearchHit, StoreError, StoreStatus, StoredBoard,
};

/// The store, or why there is none: no KeepDeck home to hold it.
pub struct TasksState {
    store: Result<TasksStore, String>,
}

impl TasksState {
    pub fn new() -> Self {
        Self { store: store_root().map(TasksStore::new) }
    }

    fn store(&self) -> Result<&TasksStore, String> {
        self.store.as_ref().map_err(Clone::clone)
    }

    /// The store, for the database's calls. With no home to hold it, the
    /// boards never went on: they are off, as they always answered — the
    /// enable is what says why.
    fn db(&self) -> Result<&TasksStore, StoreError> {
        self.store.as_ref().map_err(|_| StoreError::Off)
    }
}

impl Default for TasksState {
    fn default() -> Self {
        Self::new()
    }
}

/// The store root: `<keepdeck home>/tasks` — the app's OWN home, like the
/// artifacts store and for the same reason: Tauri's data dir is shared by
/// a debug and an installed build while the claim is exclusive.
fn store_root() -> Result<std::path::PathBuf, String> {
    crate::paths::keepdeck_home()
        .map(|home| home.join("tasks"))
        .ok_or_else(|| "no KeepDeck home to hold the task board".to_string())
}

#[tauri::command(async)]
pub fn tasks_enable(state: State<TasksState>) -> Result<(), String> {
    let store = state.store()?;
    store.enable()?;
    log::info!("tasks: board store claimed at {}", store.base().root().display());
    Ok(())
}

#[tauri::command(async)]
pub fn tasks_disable(state: State<TasksState>) {
    if let Ok(store) = state.store() {
        store.disable();
    }
    log::info!("tasks: board store released");
}

/// Drop a closing workspace's board — its rows in the database and its
/// files (the board's old JSON and every copy of it), the board on or off.
/// Idempotent.
#[tauri::command(async)]
pub fn tasks_drop_workspace(state: State<TasksState>, ws_id: String) -> Result<(), String> {
    state.store()?.drop_workspace(&ws_id)
}

// ── The database (keepdeck-tasks): every board in one store ──────────────
// Errors are CODES (`StoreError`), never sentences: the TS owner decides
// from them whether a write is tried again and whether the store is in doubt.

#[tauri::command(async)]
pub fn tasks_status(state: State<TasksState>) -> Result<StoreStatus, StoreError> {
    state.db()?.base().status()
}

/// A workspace's board, or null when it has none yet.
#[tauri::command(async)]
pub fn tasks_load(state: State<TasksState>, workspace: String) -> Result<Option<StoredBoard>, StoreError> {
    state.db()?.with_db(|db| db.load_workspace(&workspace))
}

/// Every board, attached or not — what a migration is read back as.
#[tauri::command(async)]
pub fn tasks_load_all(state: State<TasksState>) -> Result<Vec<StoredBoard>, StoreError> {
    state.db()?.with_db(|db| db.load_all())
}

/// A change from `source` — the writer, set by the app: its workspace, and
/// its team and pane when it has them.
#[tauri::command(async)]
pub fn tasks_apply(
    state: State<TasksState>,
    gate: State<crate::forgotten::Gate>,
    source: crate::forgotten::Source,
    change: ChangeSet,
) -> Result<Applied, StoreError> {
    state.db()?.apply(&gate, &source, &change)
}

#[tauri::command(async)]
pub fn tasks_search(
    state: State<TasksState>,
    query: String,
    boards: Vec<String>,
    limit: i64,
) -> Result<Vec<SearchHit>, StoreError> {
    state.db()?.with_db(|db| db.search(&query, &boards, limit))
}

// ── The migration from the JSON files: every board at once ───────────────

/// Every board file on disk, read at once.
#[tauri::command(async)]
pub fn tasks_legacy_boards(state: State<TasksState>) -> Result<Vec<LegacyBoard>, String> {
    state.store()?.legacy_boards()
}

#[tauri::command(async)]
pub fn tasks_import(
    state: State<TasksState>,
    boards: Vec<StoredBoard>,
    sources: Vec<MigrationSource>,
) -> Result<(), StoreError> {
    state.db()?.base().import(&boards, &sources)
}

#[tauri::command(async)]
pub fn tasks_migration_sources(state: State<TasksState>) -> Result<Vec<MigrationSource>, StoreError> {
    state.db()?.with_db(|db| db.migration_sources())
}

/// The import read back equal: the database becomes the source.
#[tauri::command(async)]
pub fn tasks_activate_migration(state: State<TasksState>) -> Result<(), StoreError> {
    state.db()?.base().activate()
}

/// The database is the source: every board file left becomes its
/// `board.pre-db.json` copy. Asked after the activation and at every
/// enable while active, so a retire cut short (a crash, a refused rename)
/// is finished by the next.
#[tauri::command(async)]
pub fn tasks_retire_legacy(state: State<TasksState>) -> Result<(), StoreError> {
    let store = state.db()?;
    if store.with_db(|db| db.migration_state())? != MigrationState::Active {
        return Err(StoreError::NotMoved);
    }
    store.base().retire_legacy()
}

/// An import not activated thrown away: the files stay the source.
#[tauri::command(async)]
pub fn tasks_discard_migration(state: State<TasksState>) -> Result<(), StoreError> {
    state.db()?.base().discard()
}

/// The move ended without the boards moving in: a recovery waiting on it
/// closes, and the boards are not written to until a move succeeds.
#[tauri::command(async)]
pub fn tasks_fail_migration(state: State<TasksState>) -> Result<(), StoreError> {
    state.db()?.base().move_failed()
}

// ── Restoring a damaged database: only ever the person's act ─────────────

#[tauri::command(async)]
pub fn tasks_restore_backup(state: State<TasksState>, at: i64) -> Result<(), StoreError> {
    state.db()?.base().restore(at, now_ms())
}

/// No backup to restore: the person starts an empty database, what was
/// there set aside.
#[tauri::command(async)]
pub fn tasks_start_empty(state: State<TasksState>) -> Result<(), StoreError> {
    state.db()?.base().start_empty(now_ms())
}
