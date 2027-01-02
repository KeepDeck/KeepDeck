//! The boards' registry (§7 "Реестр экземпляров"): one instance of a board
//! per project, found or started under one lock, its lives numbered and
//! never two at once; the facts each instance follows linked to it; a forget
//! sent through an instance. It allocates, finds and lets go — every decision
//! about a board is its machine's.

use std::collections::{BTreeSet, HashMap};
use std::panic::AssertUnwindSafe;
use std::sync::{Arc, Mutex, Weak};

use keepdeck_fsm_runtime::request::{self, Response};
use keepdeck_fsm_runtime::{At, Runtime};
use serde::Serialize;
use tokio::sync::watch;
use ts_rs::TS;
use tokio::task::JoinHandle;

use super::handler::Handler;
use super::port::StorePort;
use super::hub::Hub;
use super::publisher::{publish, Published, Showing};
use super::{PendingCommands, PendingReplies, Requester};
use crate::domain::machine::{update, work, Answer, AskId, BoardRefusal, CommandId, Event, Facts, Forgot, Held, Stage, Start, State};
use crate::infrastructure::base::{lock, now_ms, Base, BaseFacts, Enabling, Fence};

/// What the lifecycle says of a project, for its board.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectFacts {
    /// Its live teams, while the lifecycle allows its boards cleaned; none
    /// before that, and for a project it does not hold.
    pub teams: Option<BTreeSet<String>>,
    /// Fenced by the lifecycle before removal from the team list.
    pub leaving: BTreeSet<String>,
    pub forgotten: bool,
}

/// The lifecycle's facts of each project.
pub trait Projects: Send + Sync {
    /// The facts of `project`: the latest, then each change of them — of them
    /// only, so no board is moved by another project's. Asked under the
    /// registry's lock: it does not wait.
    fn follow(&self, project: &str) -> watch::Receiver<ProjectFacts>;
}

/// The boards are not open: no board is started for an ask, and none answers it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Off;

/// A running board, for the lifecycle's forget commands.
type Commands = request::Requester<State, Event, CommandId, Forgot>;

/// The registry: one per process, over its one base — a second would keep
/// a second map, and a board two writers. A handle, cheap to clone; its last
/// handle dropped lets every board it holds go.
#[derive(Clone)]
pub struct Registry(Arc<Shared>);

struct Shared {
    base: Base,
    /// The app's run, which a board's writes are named in.
    run: String,
    fence: Arc<dyn Fence>,
    hub: Arc<Hub>,
    projects: Arc<dyn Projects>,
    boards: Mutex<Boards>,
    /// The registry's life, which every fact link follows: never sent on,
    /// it closes when the registry is gone, and the links end with it.
    alive: watch::Sender<()>,
}

#[derive(Default)]
struct Boards {
    /// Each project's instance, until it is let go.
    live: HashMap<String, Instance>,
    /// The last life of each project's board: lives only rise in a run.
    lives: HashMap<String, u64>,
}

/// One life of a board.
#[derive(Clone)]
struct Instance {
    asks: Requester,
    commands: Commands,
    /// True once it is let go.
    released: watch::Receiver<bool>,
    /// How far it has been shown to the page; closed once it is let go.
    showing: watch::Receiver<Showing>,
}

/// Why a board was not read, or not opened for the page.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "kebab-case", tag = "kind", content = "refusal")]
#[ts(export, export_to = "tasks/")]
pub enum Unread {
    /// The boards are not open: none is started for a read.
    Off,
    /// The board's own refusal, as an ask meets it.
    Refused(BoardRefusal),
    /// Its life's publisher broke: the page is told it is gone and shown
    /// nothing more of it, though its board still answers reads and asks.
    Unpublished,
}

/// A board as a read meets it, past its loading.
pub struct Reading<'a> {
    pub life: u64,
    /// The machine's state version it is read at.
    pub version: u64,
    pub held: &'a Held,
}

impl Instance {
    async fn released(&self) {
        let mut released = self.released.clone();
        // Its sender gone unsaid is the runtime ending: nothing to wait for.
        let _ = released.wait_for(|released| *released).await;
    }
}

impl Registry {
    pub fn new(base: Base, run: impl Into<String>, fence: Arc<dyn Fence>, hub: Arc<Hub>, projects: Arc<dyn Projects>) -> Registry {
        let alive = watch::Sender::new(());
        Registry(Arc::new(Shared { base, run: run.into(), fence, hub, projects, boards: Mutex::default(), alive }))
    }

    /// What the board of `project` answers the ask `make` makes, once it is past
    /// its loading. An ask that reached no machine is made once more, once
    /// that life is let go.
    pub async fn ask(&self, project: &str, make: impl Fn(AskId) -> Event) -> Result<Response<Answer>, Off> {
        let mut again = true;
        loop {
            let board = self.board(project).await?;
            match board.asks.request(&make).await {
                Response::NotSent if again => {
                    again = false;
                    board.released().await;
                }
                response => return Ok(response),
            }
        }
    }

    /// `f` of the board of `project`, past its loading, for a caller `closing` or
    /// not: refused as an ask is, in the same order. `f` runs under the
    /// borrow of the board's state, so the machine waits for it to publish
    /// its next one: it makes no store call, takes no lock, and calls
    /// nothing of the registry.
    pub async fn read<T>(&self, project: &str, closing: bool, f: impl FnOnce(Reading<'_>) -> T) -> Result<T, Unread> {
        self.read_for(project, closing, None, f).await
    }

    pub(super) async fn read_for<T>(&self, project: &str, closing: bool, team: Option<&str>, f: impl FnOnce(Reading<'_>) -> T) -> Result<T, Unread> {
        let board = self.board(project).await.map_err(|Off| Unread::Off)?;
        let states = board.asks.machine().state();
        let at = states.borrow();
        let held = at.value.met_by(closing, team).map_err(Unread::Refused)?;
        Ok(f(Reading { life: at.value.life, version: at.version, held }))
    }

    /// The board of `project` opened for the page to watch, past its loading:
    /// the life the page is shown, once the page that subscribed last has
    /// been handed the board as it was met — a board that could not be read
    /// shown so too. A life whose publisher broke shows the page nothing
    /// more, and is refused here; one that ended before it showed the board
    /// leaves it to the next.
    pub async fn open(&self, project: &str) -> Result<u64, Unread> {
        loop {
            let board = self.board(project).await.map_err(|Off| Unread::Off)?;
            // The page asked for, taken before the board is met: a state met
            // after it is shown to this page, or a later one, before its
            // life ends — the publisher heeds a page subscribed first.
            let page = *self.0.hub.epoch().borrow();
            let states = board.asks.machine().state();
            let met = {
                let at = states.borrow();
                match at.value.met(false) {
                    Ok(_) | Err(BoardRefusal::Unreadable { .. }) => Ok((at.value.life, at.version)),
                    Err(refusal) => Err(refusal),
                }
            };
            match met {
                Ok((life, version)) => {
                    let mut showing = board.showing.clone();
                    match showing.wait_for(|showing| showing.settles(page, version)).await.map(|showing| *showing) {
                        Ok(Showing::Broke) => return Err(Unread::Unpublished),
                        Ok(_) => return Ok(life),
                        // Its life ended, and was let go, before the page
                        // was shown the board as met: the next life is opened.
                        Err(_) => {}
                    }
                }
                Err(refusal) => return Err(Unread::Refused(refusal)),
            }
        }
    }

    /// The base the boards are over.
    pub(super) fn base(&self) -> &Base {
        &self.0.base
    }

    /// The board of `project` past its loading, at whatever stage it is then.
    async fn board(&self, project: &str) -> Result<Instance, Off> {
        let board = self.find(project, Start::Open)?;
        let mut states = board.asks.machine().state();
        // A machine gone while loading is what the ask then hears.
        let _ = states.wait_for(|at| !matches!(at.value.stage, Stage::Loading { .. })).await;
        Ok(board)
    }

    /// Forgets the board of `project` through its instance, or one started for it
    /// — before the boards have opened too, deleting cold. A life that ended
    /// otherwise sends the forget to the next, once it is let go; a machine
    /// gone without an answer, once more: a delete is safe to make twice.
    /// What it then hears is the caller's to word.
    pub async fn forget(&self, project: &str) -> Response<Forgot> {
        let mut again = true;
        loop {
            let Ok(board) = self.find(project, Start::Forget) else { unreachable!("a forget's board is started before the boards have opened too") };
            match board.commands.request(|command| Event::Forget { command }).await {
                Response::Replied(Forgot::Closed) => board.released().await,
                Response::NotSent | Response::Unanswered if again => {
                    again = false;
                    board.released().await;
                }
                response => return response,
            }
        }
    }

    /// Opens the boards.
    pub async fn enable(&self) -> Result<(), Enabling> {
        on_base(&self.0.base, Base::enable).await
    }

    /// The instance of `project`, or one started for `start` while none stands:
    /// one to open the board only with a lease, which the base does not give
    /// until the boards are open.
    fn find(&self, project: &str, start: Start) -> Result<Instance, Off> {
        let shared = &self.0;
        let mut boards = lock(&shared.boards);
        if let Some(board) = boards.live.get(project) {
            return Ok(board.clone());
        }
        let lease = shared.base.lease().ok();
        if lease.is_none() && start == Start::Open {
            return Err(Off);
        }
        let life = {
            let life = boards.lives.entry(project.to_string()).or_default();
            *life += 1;
            *life
        };
        // Read from the receivers that then follow them: a change in between
        // is the links' first.
        let mut store = shared.base.facts();
        let mut updates = shared.projects.follow(project);
        let (store_now, project_now) = (store.borrow_and_update().clone(), updates.borrow_and_update().clone());
        let facts = Facts {
            store: store_now.store,
            generation: store_now.generation,
            teams: project_now.teams.clone(),
            leaving: project_now.leaving.clone(),
            forgotten: project_now.forgotten,
            observed_at: now_ms(),
        };
        let (replies, commands) = (PendingReplies::default(), PendingCommands::default());
        let port = Arc::new(StorePort::new(&shared.base, lease, Arc::clone(&shared.fence)));
        let handler = Handler::new(project, port, replies.clone(), commands.clone());
        let machine = Runtime::start(State::start(start, project, life, shared.run.as_str(), facts), update, work, handler);
        let links = [
            tokio::spawn(forward(store, shared.alive.subscribe(), machine.clone(), store_now, store_facts)),
            tokio::spawn(forward(updates, shared.alive.subscribe(), machine.clone(), project_now, project_facts)),
        ];
        let (release, released) = watch::channel(false);
        let (shown, showing) = watch::channel(Showing::Nothing);
        let ending = Ending { shared: Arc::downgrade(shared), project: project.to_string(), life, links, release, showing: Arc::new(shown) };
        tokio::spawn(ending.run(machine.state(), Arc::clone(&shared.hub)));
        let asks = Requester::new(machine.clone(), replies, AskId);
        let board = Instance { asks, commands: Commands::new(machine, commands, CommandId), released, showing };
        boards.live.insert(project.to_string(), board.clone());
        Ok(board)
    }
}

fn store_facts(facts: &BaseFacts) -> Event {
    Event::StoreFacts { store: facts.store, generation: facts.generation }
}

fn project_facts(facts: &ProjectFacts) -> Event {
    Event::ProjectFacts { teams: facts.teams.clone(), leaving: facts.leaving.clone(), forgotten: facts.forgotten, observed_at: now_ms() }
}

/// Tells `machine` of each change of `facts`, as the event `event` makes of
/// it — only one it has not been told, `told` the first. It ends with the
/// registry, which `alive` follows: what holds a board's machine does not
/// outlive what holds the board.
async fn forward<T: Clone + PartialEq + Send + Sync + 'static>(
    mut facts: watch::Receiver<T>,
    mut alive: watch::Receiver<()>,
    machine: Runtime<State, Event>,
    mut told: T,
    event: fn(&T) -> Event,
) {
    loop {
        tokio::select! {
            changed = facts.changed() => {
                if changed.is_err() {
                    return;
                }
            }
            // Never sent on: it changes only by the registry going.
            _ = alive.changed() => return,
        }
        // Compare the facts before attaching the time of observation.
        let next = facts.borrow_and_update();
        if *next != told {
            told = next.clone();
            if !machine.send(event(&told)) {
                return;
            }
        }
    }
}

/// How one life ends: published to its end, then let go — by its drop, so
/// that whatever breaks on the way, an unwind included, lets it go too.
struct Ending {
    shared: Weak<Shared>,
    project: String,
    life: u64,
    /// They hold the machine; the streams they follow outlast it.
    links: [JoinHandle<()>; 2],
    release: watch::Sender<bool>,
    /// How far the life has been shown to the page: the publisher's to move
    /// on, this one's to say it broke. Dropped with it, so whoever waits on
    /// it hears the life let go.
    showing: Arc<watch::Sender<Showing>>,
}

impl Ending {
    /// Publishes the life to its end: the machine at `Done`, or gone. A
    /// publisher that broke on the way has the page told the life is gone for
    /// it; the life itself goes on to its end — its board still answers — and
    /// only then is it let go, by the drop.
    async fn run(self, states: watch::Receiver<At<State>>, hub: Arc<Hub>) {
        let mut end = states.clone();
        if tokio::spawn(publish(states, Arc::clone(&hub), Arc::clone(&self.showing))).await.is_err() {
            self.showing.send_replace(Showing::Broke);
            let gone = Published::Gone { project: self.project.clone(), life: self.life };
            let _ = std::panic::catch_unwind(AssertUnwindSafe(|| hub.send(gone)));
            let _ = end.wait_for(|at| matches!(at.value.stage, Stage::Done { .. })).await;
        }
    }
}

impl Drop for Ending {
    /// The life let go, the one place that does it: its links stopped — so
    /// nothing holds the machine, its store or its claim once they are — and
    /// under the registry's lock its entry taken out and its release told
    /// together: whoever hears it released finds the project free. The
    /// entry is this life's: no other starts while it stands.
    fn drop(&mut self) {
        for link in &self.links {
            link.abort();
        }
        let shared = self.shared.upgrade();
        let mut boards = shared.as_ref().map(|shared| lock(&shared.boards));
        let ended = boards.as_mut().and_then(|boards| boards.live.remove(&self.project));
        self.release.send_replace(true);
        drop(boards);
        drop(ended);
    }
}

/// `call` on the base, off the async threads: it waits on the store's lock.
pub(super) async fn on_base<T: Send + 'static>(base: &Base, call: impl FnOnce(&Base) -> T + Send + 'static) -> T {
    let base = base.clone();
    blocking(move || call(&base)).await
}

/// `call` off the async threads: it waits, or is long to compute.
pub(super) async fn blocking<T: Send + 'static>(call: impl FnOnce() -> T + Send + 'static) -> T {
    match tokio::task::spawn_blocking(call).await {
        Ok(value) => value,
        Err(failed) => std::panic::resume_unwind(failed.into_panic()),
    }
}

#[cfg(test)]
mod tests;
