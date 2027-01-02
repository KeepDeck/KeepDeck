//! Tasks: the project board of work orders, every board in ONE
//! database (keepdeck-tasks). The store owns the disk. Each board's rules
//! are its machine's, run by the boards' registry, which follows the
//! lifecycle's facts and asks its gate at every write; the hub carries
//! what the boards publish to the page.
//! No display server and no delivery: a task never reaches an agent on
//! its own — the board is a record (the user's decision, 2026-09-19).

mod link;
mod store;
#[cfg(test)]
mod testing;
#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::sync::Arc;

use tauri::ipc::Channel;
use tauri::{Manager, State};

pub use link::Answer;
pub use store::TasksStore;

use keepdeck_fsm_runtime::At;
use keepdeck_lifecycle::domain::machine::State as Lifecycle;
use keepdeck_roles::domain::role::Capability;
use keepdeck_tasks::domain::machine::{Intent, IntentGuard, Op};
use keepdeck_tasks::domain::matches::{Matches, PaletteRange};
use keepdeck_tasks::domain::model::Actor;
use keepdeck_tasks::domain::read::Hit;
use keepdeck_tasks::domain::refusal::CappedField;
use keepdeck_tasks::domain::text::{measure, measure_label, prepare_label_pattern, LabelMeasure, Measure};
use keepdeck_tasks::infrastructure::base::{now_ms, Enabling};
use keepdeck_tasks::infrastructure::board::doors::{AgentAnswer, AgentRead, Answered, Asked, NotRead, PageAnswer, PageRead, TaskSearch, SEARCHED_DOCUMENTS};
use keepdeck_tasks::infrastructure::board::hub::{self, Hub};
use keepdeck_tasks::infrastructure::board::publisher::{publish_store, Published};
use keepdeck_tasks::infrastructure::board::registry::{Registry, Unread};
use keepdeck_tasks::infrastructure::store::{StoreError, StoreStatus};
use tokio::sync::watch;

use crate::asker::Asker;
use crate::forgotten::{Gate, Source};
use crate::roles::RolesState;

/// The tasks of this run — none with no KeepDeck home to hold them.
pub struct TasksState {
    tasks: Option<Tasks>,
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
    /// now, each board's project followed from its start. Call where a
    /// tokio runtime is entered.
    pub fn start(gate: Gate, lifecycle: watch::Receiver<At<Lifecycle>>) -> TasksState {
        prepare_label_pattern();
        TasksState { tasks: store_root().map(|root| Tasks::start(root, gate, lifecycle)) }
    }

    fn tasks(&self) -> Option<&Tasks> {
        self.tasks.as_ref()
    }

    /// The store, for the database's calls. With no home to hold it, the
    /// boards never open: they are off — the enable is what says why.
    fn db(&self) -> Result<&TasksStore, StoreError> {
        self.tasks().map(|tasks| &tasks.store).ok_or(StoreError::Off)
    }

    /// Opens the boards, through their registry, for the rest of the run.
    /// A refusal is a code the page words.
    pub async fn enable(&self) -> Result<(), Enabling> {
        let tasks = self.tasks().ok_or(Enabling::NoRoot)?;
        tasks.registry.enable().await?;
        log::info!("tasks: board store claimed at {}", tasks.store.base().root().display());
        Ok(())
    }

    /// `channel` is the page's from now: every board, and the store, tell
    /// it their state all over.
    pub fn subscribe(&self, channel: Arc<dyn hub::Channel>) {
        if let Some(tasks) = self.tasks() {
            tasks.hub.subscribe(channel);
        }
    }

    /// The lifecycle's commands to the boards carried from its `states` to
    /// the registry, and answered by `answer`. With no home there are no
    /// boards to carry them to, and each is answered done at once — a close
    /// waits on no row that is not there.
    pub fn carry_lifecycle(&self, states: watch::Receiver<At<Lifecycle>>, answer: link::Answer) {
        link::carry_boards(states, self.tasks().map(|tasks| tasks.registry.clone()), answer);
    }

    /// The board of `project` opened for the page: the life it is shown.
    pub async fn open(&self, project: &str) -> Result<u64, Unread> {
        match self.tasks() {
            Some(tasks) => tasks.registry.open(project).await,
            None => Err(Unread::Off),
        }
    }

    /// `op` from `source` — the writer the app set — by `actor` of the
    /// team's `roster`, now: the caller closing when the gate refuses its
    /// source.
    pub async fn intend(&self, gate: &Gate, source: &Source, actor: Actor, roster: Vec<String>, op: Op, guard: Option<IntentGuard>) -> Asked {
        match self.tasks() {
            Some(tasks) => {
                let intent = Intent { closing: closing(gate, source, &actor), actor, roster, op, guard, at: now_ms() };
                tasks.registry.intend(&source.project, intent).await
            }
            None => Asked::Off,
        }
    }

    /// What `actor`, from `source`, reads of its project's tasks, the
    /// team's roles now being `roster`.
    pub async fn agent_read(&self, gate: &Gate, source: &Source, actor: &Actor, roster: &[String], ask: &AgentRead) -> Result<Answered<AgentAnswer>, NotRead> {
        let tasks = self.tasks().ok_or(NotRead::Board(Unread::Off))?;
        tasks.registry.agent_read(&source.project, closing(gate, source, actor), actor, roster, ask).await
    }

    /// `search` of its project's tasks for `actor` from `source`,
    /// the team's roles now being `roster`.
    pub async fn search_tasks(&self, gate: &Gate, source: &Source, actor: &Actor, roster: &[String], search: &TaskSearch) -> Result<Answered<Vec<Hit>>, NotRead> {
        let tasks = self.tasks().ok_or(NotRead::Board(Unread::Off))?;
        tasks.registry.search_tasks(&source.project, closing(gate, source, actor), actor, roster, search).await
    }

    /// The person's search of every team's tasks on the board of `project`.
    pub async fn person_search(&self, project: &str, query: &str) -> Result<Answered<Matches>, NotRead> {
        let tasks = self.tasks().ok_or(NotRead::Board(Unread::Off))?;
        tasks.registry.person_search(project, query, SEARCHED_DOCUMENTS).await
    }

    /// What the page reads of the task `id` a person has open on the board
    /// of `project`.
    pub async fn page_read(&self, project: &str, id: &str, ask: PageRead) -> Result<Answered<PageAnswer>, NotRead> {
        let tasks = self.tasks().ok_or(NotRead::Board(Unread::Off))?;
        tasks.registry.page_read(project, id, ask).await
    }

    /// The keys a task the person makes now on the board of `project`,
    /// under `epic` or none, could wait on.
    pub async fn new_blockers(&self, project: &str, epic: Option<&str>) -> Result<Answered<Vec<String>>, NotRead> {
        let tasks = self.tasks().ok_or(NotRead::Board(Unread::Off))?;
        tasks.registry.new_blockers(project, epic).await
    }
}

/// Whether the caller from `source` is being closed: the gate refuses it.
fn closing(gate: &Gate, source: &Source, actor: &Actor) -> bool {
    gate.admit(source).is_err() || actor.team().is_some_and(|team| source.team.as_deref() != Some(team))
}

impl Tasks {
    fn start(root: std::path::PathBuf, gate: Gate, lifecycle: watch::Receiver<At<Lifecycle>>) -> Tasks {
        let store = TasksStore::new(root);
        let hub = Arc::new(Hub::default());
        tokio::spawn(publish_store(store.base().facts(), Arc::clone(&hub)));
        let projects = link::LifecycleProjects::start(lifecycle);
        let registry = Registry::new(store.base().clone(), run(), Arc::new(store::GateFence(gate)), Arc::clone(&hub), projects);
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
fn store_root() -> Option<std::path::PathBuf> {
    crate::paths::keepdeck_home().map(|home| home.join("tasks"))
}

/// Refused with a code the page words (`Enabling`).
#[tauri::command]
pub async fn tasks_enable(state: State<'_, TasksState>) -> Result<(), Enabling> {
    state.enable().await
}

/// The page's channel for what the boards and the store publish.
#[tauri::command]
pub fn tasks_subscribe(state: State<TasksState>, on_published: Channel<Published>) {
    state.subscribe(Arc::new(PageChannel(on_published)));
}

#[tauri::command]
pub async fn tasks_open(state: State<'_, TasksState>, project: String) -> Result<u64, Unread> {
    state.open(&project).await
}

impl Asker {
    /// The actor the board judges: the agent's address exactly as the deck
    /// holds it — an assignee is matched against it — and whether the role
    /// on its seat runs the board, as the catalog stands now.
    async fn actor(self, roles: &RolesState) -> Actor {
        match self {
            Asker::User => Actor::User,
            Asker::Agent { seat, team_id } => {
                let manages_board = crate::roles::grants_of(roles, &seat).await.may(Capability::ManageBoard);
                Actor::Agent { role: seat.address, team_id, manages_board }
            }
        }
    }
}

/// What a caller asks of its project's board; never refused here — every
/// answer, the board's refusals and the boards not open among them, is `Asked`.
#[tauri::command]
pub async fn tasks_intent<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    source: Source,
    asker: Asker,
    roster: Vec<String>,
    op: Op,
    guard: Option<IntentGuard>,
) -> Asked {
    let actor = asker.actor(&app.state::<RolesState>()).await;
    app.state::<TasksState>().intend(&app.state::<Gate>(), &source, actor, roster, op, guard).await
}

/// What an agent reads of its project's tasks.
#[tauri::command]
pub async fn tasks_read(
    state: State<'_, TasksState>,
    gate: State<'_, Gate>,
    roles: State<'_, RolesState>,
    source: Source,
    asker: Asker,
    roster: Vec<String>,
    read: AgentRead,
) -> Result<Answered<AgentAnswer>, NotRead> {
    let actor = asker.actor(&roles).await;
    state.agent_read(&gate, &source, &actor, &roster, &read).await
}

/// An agent's search of its project's tasks.
#[tauri::command]
pub async fn tasks_find(
    state: State<'_, TasksState>,
    gate: State<'_, Gate>,
    roles: State<'_, RolesState>,
    source: Source,
    asker: Asker,
    roster: Vec<String>,
    search: TaskSearch,
) -> Result<Answered<Vec<Hit>>, NotRead> {
    let actor = asker.actor(&roles).await;
    state.search_tasks(&gate, &source, &actor, &roster, &search).await
}

/// A person's search of the project's tasks, every team's.
#[tauri::command]
pub async fn tasks_search(state: State<'_, TasksState>, project: String, query: String) -> Result<Answered<Matches>, NotRead> {
    state.person_search(&project, &query).await
}

/// Search the board with the team names shown by the deck.
#[tauri::command]
pub async fn tasks_palette_search(state: State<'_, TasksState>, project: String, query: String, teams: BTreeMap<String, String>, range: Option<PaletteRange>) -> Result<Answered<Matches>, NotRead> {
    let tasks = state.tasks().ok_or(NotRead::Board(Unread::Off))?;
    tasks.registry.palette_search(&project, query, teams, range.unwrap_or_default()).await
}

/// What the page reads of the task a person has open.
#[tauri::command]
pub async fn tasks_task(state: State<'_, TasksState>, project: String, id: String, read: PageRead) -> Result<Answered<PageAnswer>, NotRead> {
    state.page_read(&project, &id, read).await
}

/// What a task a person is making could wait on, under the epic picked.
#[tauri::command]
pub async fn tasks_new_blockers(state: State<'_, TasksState>, project: String, epic: Option<String>) -> Result<Answered<Vec<String>>, NotRead> {
    state.new_blockers(&project, epic.as_deref()).await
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

// ── The database (keepdeck-tasks): every board in one store ──────────────
// Errors are CODES (`StoreError`), never sentences: the page words them.

#[tauri::command(async)]
pub fn tasks_status(state: State<TasksState>) -> Result<StoreStatus, StoreError> {
    state.db()?.base().status()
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
