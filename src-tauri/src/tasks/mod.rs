//! Tasks: the team-owned board of work orders, every board in ONE
//! database (keepdeck-tasks). The store owns the disk. Each board's rules
//! are its machine's, run by the boards' registry, which follows the
//! lifecycle's facts and asks its gate at every write; the hub carries
//! what the boards publish to the page. Until the page moves onto them
//! (task-1039) the TS owner still keeps the live board and hands the store
//! the change from what the database confirmed.
//! No display server and no delivery: a task never reaches an agent on
//! its own — the board is a record (the user's decision, 2026-09-19).

mod link;
mod store;
#[cfg(test)]
mod testing;
#[cfg(test)]
mod tests;

use std::sync::Arc;

use tauri::ipc::Channel;
use tauri::State;

pub use link::Answer;
pub use store::TasksStore;

use keepdeck_fsm_runtime::At;
use keepdeck_lifecycle::domain::command::Owner;
use keepdeck_lifecycle::domain::machine::State as Lifecycle;
use keepdeck_tasks::domain::machine::Op;
use keepdeck_tasks::domain::model::Actor;
use keepdeck_tasks::domain::read::Hit;
use keepdeck_tasks::domain::refusal::CappedField;
use keepdeck_tasks::domain::text::{measure, measure_label, prepare_label_pattern, LabelMeasure, Measure};
use keepdeck_tasks::infrastructure::base::now_ms;
use keepdeck_tasks::infrastructure::board::doors::{AgentAnswer, AgentRead, Answered, Asked, NotRead, PageAnswer, PageRead, TaskSearch};
use keepdeck_tasks::infrastructure::board::hub::{self, Hub};
use keepdeck_tasks::infrastructure::board::publisher::{publish_store, Published};
use keepdeck_tasks::infrastructure::board::registry::{Registry, Unread};
use keepdeck_tasks::infrastructure::store::{
    Applied, ChangeSet, LegacyBoard, MigrationSource, MigrationState, SearchHit, StoreError, StoreStatus, StoredBoard,
};
use tokio::sync::watch;

use crate::forgotten::{Gate, Source};

/// The tasks of this run, or why there are none: no KeepDeck home to hold
/// them.
pub struct TasksState {
    tasks: Result<Tasks, String>,
}

/// The store, the boards over it, and the page's channel to them.
struct Tasks {
    store: TasksStore,
    registry: Registry,
    hub: Arc<Hub>,
}

impl TasksState {
    /// The tasks of this run, on the lifecycle's commit `gate` and the
    /// `lifecycle` machine's states: the store's standing published from
    /// now, each board's workspace followed from its start. Call where a
    /// tokio runtime is entered.
    pub fn start(gate: Gate, lifecycle: watch::Receiver<At<Lifecycle>>) -> TasksState {
        prepare_label_pattern();
        TasksState { tasks: store_root().map(|root| Tasks::start(root, gate, lifecycle)) }
    }

    fn tasks(&self) -> Result<&Tasks, String> {
        self.tasks.as_ref().map_err(Clone::clone)
    }

    fn store(&self) -> Result<&TasksStore, String> {
        self.tasks().map(|tasks| &tasks.store)
    }

    /// The store, for the database's calls. With no home to hold it, the
    /// boards never went on: they are off, as they always answered — the
    /// enable is what says why.
    fn db(&self) -> Result<&TasksStore, StoreError> {
        self.tasks.as_ref().map(|tasks| &tasks.store).map_err(|_| StoreError::Off)
    }

    /// Turns the boards on, through their registry: after a turn-off under
    /// way. A refusal says why in the toggle's words.
    pub async fn enable(&self) -> Result<(), String> {
        let tasks = self.tasks()?;
        tasks.registry.enable().await.map_err(|refused| tasks.store.enabling_words(refused))?;
        log::info!("tasks: board store claimed at {}", tasks.store.base().root().display());
        Ok(())
    }

    /// Turns the boards off, whole: once no recovery is open, every board
    /// retired and let go.
    pub async fn disable(&self) {
        if let Ok(tasks) = self.tasks() {
            tasks.registry.disable().await;
        }
        log::info!("tasks: board store released");
    }

    /// `channel` is the page's from now: every board, and the store, tell
    /// it their state all over.
    pub fn subscribe(&self, channel: Arc<dyn hub::Channel>) {
        if let Ok(tasks) = self.tasks() {
            tasks.hub.subscribe(channel);
        }
    }

    /// The lifecycle's commands to the boards carried from its `states` to
    /// the registry, and answered by `answer` — while `carried` names the
    /// boards. With no home there are no boards to carry them to.
    pub fn carry_lifecycle(&self, states: watch::Receiver<At<Lifecycle>>, carried: &'static [Owner], answer: link::Answer) {
        if let Ok(tasks) = self.tasks() {
            link::carry_boards(states, carried, tasks.registry.clone(), answer);
        }
    }

    /// The board of `ws` opened for the page: the life it is shown.
    pub async fn open(&self, ws: &str) -> Result<u64, Unread> {
        match self.tasks() {
            Ok(tasks) => tasks.registry.open(ws).await,
            Err(_) => Err(Unread::Off),
        }
    }

    /// `op` from `source` — the writer the app set — by `actor` of the
    /// team's `roster`, now: the caller closing when the gate refuses its
    /// source.
    pub async fn intend(&self, gate: &Gate, source: &Source, actor: Actor, roster: Vec<String>, op: Op) -> Asked {
        match self.tasks() {
            Ok(tasks) => tasks.registry.intend(&source.workspace, actor, closing(gate, source), roster, op, now_ms()).await,
            Err(_) => Asked::Off,
        }
    }

    /// What `actor`, from `source`, reads of `team`'s tasks.
    pub async fn agent_read(&self, gate: &Gate, source: &Source, actor: &Actor, team: &str, ask: &AgentRead) -> Result<Answered<AgentAnswer>, NotRead> {
        let tasks = self.tasks().map_err(|_| NotRead::Board(Unread::Off))?;
        tasks.registry.agent_read(&source.workspace, closing(gate, source), actor, team, ask).await
    }

    /// `search` of `team`'s tasks, for `actor` from `source`.
    pub async fn search_tasks(&self, gate: &Gate, source: &Source, actor: &Actor, team: &str, search: &TaskSearch) -> Result<Answered<Vec<Hit>>, NotRead> {
        let tasks = self.tasks().map_err(|_| NotRead::Board(Unread::Off))?;
        tasks.registry.search_tasks(&source.workspace, closing(gate, source), actor, team, search).await
    }

    /// What the page reads of the task `id` a person has open on the board
    /// of `ws`.
    pub async fn page_read(&self, ws: &str, id: &str, ask: PageRead) -> Result<Answered<PageAnswer>, NotRead> {
        let tasks = self.tasks().map_err(|_| NotRead::Board(Unread::Off))?;
        tasks.registry.page_read(ws, id, ask).await
    }
}

/// Whether the caller from `source` is being closed: the gate refuses it.
fn closing(gate: &Gate, source: &Source) -> bool {
    gate.admit(source).is_err()
}

impl Tasks {
    fn start(root: std::path::PathBuf, gate: Gate, lifecycle: watch::Receiver<At<Lifecycle>>) -> Tasks {
        let store = TasksStore::new(root);
        let hub = Arc::new(Hub::default());
        tokio::spawn(publish_store(store.base().facts(), Arc::clone(&hub)));
        let workspaces = link::LifecycleWorkspaces::start(lifecycle);
        let registry = Registry::new(store.base().clone(), run(), Arc::new(store::GateFence(gate)), Arc::clone(&hub), workspaces);
        Tasks { store, registry, hub }
    }
}

/// This run's name, which every write a board makes is named in: the
/// store keeps the last one on the board's row, and a board tells its own
/// landed by it, so no other run's may read as this one's.
fn run() -> String {
    format!("{}-{}", std::process::id(), now_ms())
}

/// The page's end of the boards' channel. A page gone is no failure: the
/// next page subscribes anew.
struct PageChannel(Channel<Published>);

impl hub::Channel for PageChannel {
    fn send(&self, message: Published) {
        let _ = self.0.send(message);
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

#[tauri::command]
pub async fn tasks_enable(state: State<'_, TasksState>) -> Result<(), String> {
    state.enable().await
}

/// Answers once every board has retired and been let go; never refused.
#[tauri::command]
pub async fn tasks_disable(state: State<'_, TasksState>) -> Result<(), String> {
    state.disable().await;
    Ok(())
}

/// The page's channel for what the boards and the store publish.
#[tauri::command]
pub fn tasks_subscribe(state: State<TasksState>, on_published: Channel<Published>) {
    state.subscribe(Arc::new(PageChannel(on_published)));
}

#[tauri::command]
pub async fn tasks_open(state: State<'_, TasksState>, workspace: String) -> Result<u64, Unread> {
    state.open(&workspace).await
}

/// What a caller asks of its workspace's board; never refused here — every
/// answer, the board's refusals and the boards off among them, is `Asked`.
/// A `Result` only because Tauri wants one of an async command that borrows
/// its state.
#[tauri::command]
pub async fn tasks_intent(
    state: State<'_, TasksState>,
    gate: State<'_, Gate>,
    source: Source,
    actor: Actor,
    roster: Vec<String>,
    op: Op,
) -> Result<Asked, String> {
    Ok(state.intend(&gate, &source, actor, roster, op).await)
}

/// What an agent reads of its team's tasks.
#[tauri::command]
pub async fn tasks_read(
    state: State<'_, TasksState>,
    gate: State<'_, Gate>,
    source: Source,
    actor: Actor,
    team: String,
    read: AgentRead,
) -> Result<Answered<AgentAnswer>, NotRead> {
    state.agent_read(&gate, &source, &actor, &team, &read).await
}

/// An agent's search of its team's tasks.
#[tauri::command]
pub async fn tasks_find(
    state: State<'_, TasksState>,
    gate: State<'_, Gate>,
    source: Source,
    actor: Actor,
    team: String,
    search: TaskSearch,
) -> Result<Answered<Vec<Hit>>, NotRead> {
    state.search_tasks(&gate, &source, &actor, &team, &search).await
}

/// What the page reads of the task a person has open.
#[tauri::command]
pub async fn tasks_task(state: State<'_, TasksState>, workspace: String, id: String, read: PageRead) -> Result<Answered<PageAnswer>, NotRead> {
    state.page_read(&workspace, &id, read).await
}

/// A capped field as a person types it: how long it is kept, its cap, and
/// what it would be refused for.
#[tauri::command]
pub fn tasks_measure(field: CappedField, text: String) -> Measure {
    measure(field, &text)
}

/// A label as a person types it: as the board would keep it, and what it
/// would be refused for.
#[tauri::command]
pub fn tasks_measure_label(text: String) -> LabelMeasure {
    measure_label(&text)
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
