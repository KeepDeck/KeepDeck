//! The board machine: one instance per project board, the one writer of
//! it (artifact `board-machine`, §4–§6). It reads the board from the store,
//! decides every intent on it whole, and answers each once the write that
//! carries it has landed or not.

mod facts;
mod forget;
mod intent;
mod port;
mod reread;
mod write;

use std::collections::{BTreeMap, BTreeSet};

use keepdeck_fsm::{stay, to, Next, Owed};
use serde::Serialize;
use ts_rs::TS;

use super::board::Board;
use super::create::NotCarried;
use super::diff::BoardDiff;
use super::model::{Actor, LogField, Task, TaskField};

pub use forget::{CommandId, Deleted, DropFault, Forgetting, Forgot};
pub use intent::{AskedAct, BoardRefusal, Condition, IntentGuard, LoadFault, Op, ReadFailure, Refusal, Touched};
pub use port::{BoardStore, BoardWrite};
pub use reread::{Notice, Rereading, Why, ROUNDS_MAX};
pub use write::{Fault, Flight, NotSaved, Phase, Saving, WriteOutcome, WriteRefusal, RESEND_AFTER, RETRY_AFTER, UNKNOWNS_TOLD};

/// A caller's ask, by the id its requester minted: what a reply names.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AskId(pub u64);

/// The store as the board last heard of it, for the file it is at.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "kebab-case", tag = "kind")]
#[ts(export, export_to = "tasks/")]
pub enum Store {
    /// It has not said yet: before its first fact, or for a newer file a
    /// board learned of from an answer before that file's fact came — which
    /// may be ready or not. Short, since the fact is sent in the same step
    /// that changes the file: a load waits for it, a write already taken is
    /// held, and a new intent is refused read-only, as while a board loads.
    Pending,
    /// Open: it takes writes.
    Ready,
    Damaged,
    Missing,
    TooNew,
}

impl Store {
    /// Why nothing can be written now, or nothing when it can.
    fn read_only(self) -> Option<Condition> {
        match self {
            Store::Ready => None,
            Store::Pending => Some(Condition::Pending),
            Store::Damaged => Some(Condition::Damaged),
            Store::Missing => Some(Condition::Missing),
            Store::TooNew => Some(Condition::TooNew),
        }
    }

    /// What a board not yet read may do with the store: a load goes to a
    /// store that is ready, and waits while it has not said.
    fn readable(self) -> Readable {
        match self {
            Store::Ready => Readable::Read,
            Store::Pending => Readable::Wait,
            Store::Damaged | Store::Missing | Store::TooNew => Readable::Once,
        }
    }
}

/// How a board not yet read meets the store.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Readable {
    /// It takes writes: read, and read again after a read it could not make.
    Read,
    /// Not ready: read once — the store refuses, saying why — and not again
    /// until a new file.
    Once,
    /// It has not said yet: nothing is read until it has.
    Wait,
}

/// The last value of each fact the board follows (§3, §10): read at the
/// start from the streams it then follows, so none is missed between.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Facts {
    pub store: Store,
    /// Rises with every replacement of the store's file.
    pub generation: u64,
    /// The project's live teams; `None` while there is no such fact, and
    /// then no team's tasks are touched.
    pub teams: Option<BTreeSet<String>>,
    /// Closing is a write barrier. Absence from a confirmed roster releases tasks.
    pub leaving: BTreeSet<String>,
    pub observed_at: i64,
    /// The lifecycle forgot the project.
    pub forgotten: bool,
}

/// Where each task's parts landed in the store, by the store's revisions —
/// what `task.since` reads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Landing {
    pub created: i64,
    pub rev: i64,
    pub comments: Vec<i64>,
    pub log: Vec<i64>,
    /// Positions in the confirmed log, rebuilt on load and extended on commit.
    pub team_changes: Vec<usize>,
}

impl Landing {
    pub fn index_team_changes(&mut self, task: &Task, from: usize) {
        self.team_changes.extend((from..task.log.len()).filter(|&i| task.log[i].field == LogField::Field(TaskField::Team)));
    }
}

/// The board as the store confirmed it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Confirmed {
    pub board: Board,
    /// The store's own id of the board — never the project's, which is
    /// used again; none while the store holds no row of it.
    pub id: Option<String>,
    /// The store's revision of the board.
    pub store_rev: i64,
    /// Each task's landings, by uid.
    pub landings: BTreeMap<String, Landing>,
    /// The id of the last request the store applied to the board.
    pub receipt: Option<String>,
}

/// An intent taken but not yet written: what deciding it again needs. One
/// that changed nothing is kept too: deciding again may find it refused,
/// or changing something after all.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unsaved {
    /// The board's revision it made, or that stood when it changed nothing.
    pub rev: u64,
    pub ask: AskId,
    pub op: Op,
    /// The task can change team while keeping its uid across a conflict.
    pub guard: Option<IntentGuard>,
    /// What each key it names stood for when it was taken — a task's uid,
    /// or none — in the order the op names them: deciding it again follows
    /// those tasks, under whatever keys they stand then.
    pub binding: Vec<Option<String>>,
    pub board_id: Option<String>,
    pub actor: Actor,
    pub roster: Vec<String>,
    pub at: i64,
    /// The keys of the tasks its caller hears it touched — as they stand
    /// when it is answered: what its withdrawal names, once it is.
    pub heard: Vec<String>,
}

/// A caller waiting for the write of revision `rev` to land.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Waiter {
    pub ask: AskId,
    pub rev: u64,
    pub tasks: Vec<Touched>,
    pub not_carried: Vec<NotCarried>,
}

/// A board read and held: what it is now, what the store confirmed, and
/// what is still owed between the two.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Held {
    /// The board now.
    pub data: Board,
    /// Rises by one with every intent taken.
    pub rev: u64,
    pub confirmed: Confirmed,
    /// The revision `confirmed` covers.
    pub saved: u64,
    pub unsaved: Vec<Unsaved>,
    pub waiting: Vec<Waiter>,
    /// The write frozen and not yet known to have landed or not.
    pub flight: Option<Flight>,
    /// The last write that did not land, until a new one is frozen.
    pub fault: Option<Fault>,
    /// The write's unknown outcomes in a row.
    pub unknowns: u32,
    /// The read of the board owed, and why.
    pub reread: Option<Rereading>,
    /// The reads of the board asked for in this hold: a read's attempt.
    pub rereads: u32,
    /// Conflict rounds since a write last landed.
    pub rounds: u32,
    /// The store's generation the board owes an overlay to: a replaced file
    /// all it holds is written over.
    pub overlay: Option<u64>,
    /// Confirmed project state from before a file replacement, until the
    /// overlay lands. Pending edits replay on this state, never on a backup.
    pub overlay_base: Option<Board>,
}

impl Held {
    /// A rejected write leaves no trace in task.since. A list that
    /// includes provisional changes must not offer a resumption point.
    pub fn list_base(&self) -> Option<&Confirmed> {
        (!self.owes()).then_some(&self.confirmed)
    }

    /// Whether it owes the store what was asked of it: an intent not yet
    /// written, a system release pending or a replaced file to fill.
    pub fn owes(&self) -> bool {
        self.rev != self.saved || self.overlay.is_some() || !self.unsaved.is_empty()
    }

    /// A board read — `None` for one the store has no row of yet, which is
    /// born empty — brought to the live `teams`.
    fn read(read: Option<LoadedBoard>, facts: &Facts) -> Held {
        let read = read.unwrap_or_else(LoadedBoard::empty);
        let mut data = read.board.clone();
        let released = facts.teams.as_ref().is_some_and(|teams| data.reconcile_assignments(teams, facts.observed_at));
        Held {
            data,
            rev: u64::from(released),
            confirmed: Confirmed { board: read.board, id: read.id, store_rev: read.store_rev, landings: read.landings, receipt: read.receipt },
            saved: 0,
            unsaved: Vec::new(),
            waiting: Vec::new(),
            flight: None,
            fault: None,
            unknowns: 0,
            reread: None,
            rereads: 0,
            rounds: 0,
            overlay: None,
            overlay_base: None,
        }
    }
}

/// Where the board's life stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stage {
    Loading { attempt: u32 },
    /// The board could not be read whole: its rows do not hold together, or
    /// the store could not read them. The latter is read again after the
    /// pause while the store is ready — `reading` while it is — and the
    /// stage stays, so callers hear the same and nothing else changes.
    Unreadable { fault: LoadFault, attempt: u32, reading: bool },
    Ready(Box<Held>),
    /// The project was forgotten: the board's rows are being deleted.
    Forgetting(Box<Forgetting>),
    /// The last stage: the registry lets the instance go.
    Done { why: Ended },
}

impl Stage {
    /// The board held, in a stage that holds one.
    fn held_mut(&mut self) -> Option<&mut Held> {
        match self {
            Stage::Ready(held) => Some(held),
            Stage::Loading { .. } | Stage::Unreadable { .. } | Stage::Forgetting(_) | Stage::Done { .. } => None,
        }
    }
}

/// Why a board's life ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ended {
    /// The project was forgotten, and the board never read.
    Forgotten,
    /// The project was forgotten, and the board's rows deleted.
    Dropped,
}

/// Why an instance is started: to open the board, or to forget it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Start {
    Open,
    /// Started for a forget: it goes to forgetting at once, though the
    /// project is already forgotten when it does. The command comes as a
    /// `Forget` of its own, which its caller can wait on; the rows are
    /// deleted once it has, so there is always a command to hear how.
    Forget,
}

/// One board's machine.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct State {
    pub project: String,
    /// Which birth of the board this is; the registry numbers them.
    pub life: u64,
    /// The app's run.
    pub run: String,
    pub facts: Facts,
    pub stage: Stage,
    /// The writes frozen in this life: a write's id never repeats in it.
    pub writes: u64,
    /// The changes withdrawn after their callers heard them taken, for the
    /// life of the board; the publisher sends each once.
    pub notices: Vec<Notice>,
}

impl State {
    /// An instance started for `start`. A forgotten project's board is not
    /// read: an ordinary ask cannot bring a forgotten board back.
    pub fn start(start: Start, project: impl Into<String>, life: u64, run: impl Into<String>, facts: Facts) -> State {
        let stage = match start {
            Start::Forget => Stage::Forgetting(Box::new(forget::started(Vec::new()))),
            Start::Open if facts.forgotten => Stage::Done { why: Ended::Forgotten },
            Start::Open => Stage::Loading { attempt: 0 },
        };
        State { project: project.into(), life, run: run.into(), facts, stage, writes: 0, notices: Vec::new() }
    }
}

/// A board as the store read it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoadedBoard {
    pub board: Board,
    /// The store's own id of the board; none for a board it holds no row of.
    pub id: Option<String>,
    pub store_rev: i64,
    pub landings: BTreeMap<String, Landing>,
    pub receipt: Option<String>,
}

impl LoadedBoard {
    /// A board the store holds no row of: born empty.
    fn empty() -> LoadedBoard {
        LoadedBoard { board: Board::new(1, Vec::new(), Vec::new()), id: None, store_rev: 0, landings: BTreeMap::new(), receipt: None }
    }
}

/// What a read of the board found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Read {
    Board(Box<LoadedBoard>),
    /// The store holds no row of the board yet.
    Nothing,
    Unreadable(LoadFault),
    /// Refused on entry: the read was made for another file than the one
    /// in place, which is of `generation`. Nothing was read.
    Stale { generation: u64 },
}

/// What a caller asks: who, of which team's roster, what, and when. The
/// command that sends it says whether the caller is being closed — a fact
/// the app holds; whether that refuses the ask is the machine's to say.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Intent {
    pub actor: Actor,
    pub closing: bool,
    pub roster: Vec<String>,
    pub op: Op,
    pub guard: Option<IntentGuard>,
    pub at: i64,
}

impl Intent {
    pub fn asked(self, ask: AskId) -> Event {
        Event::Intent { ask, intent: Box::new(self) }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    Intent { ask: AskId, intent: Box<Intent> },
    /// The board read under `generation`, by the load `attempt`.
    Loaded { generation: u64, attempt: u32, read: Read },
    /// The store's state and generation, as its housekeeping last said.
    StoreFacts { store: Store, generation: u64 },
    /// The project's live teams and whether it is forgotten, as the
    /// lifecycle last said.
    ProjectFacts { teams: Option<BTreeSet<String>>, leaving: BTreeSet<String>, observed_at: i64, forgotten: bool },
    /// The write `id` by `attempt` went `outcome`, under `generation`.
    Wrote { id: String, attempt: u32, generation: u64, outcome: WriteOutcome },
    /// The pause after the write's unknown outcome is over.
    Resend { id: String, attempt: u32 },
    /// The pause after the write `id` was refused is over.
    RetryDue { id: String },
    /// The pause after the load `attempt` the store could not make is over.
    LoadDue { attempt: u32 },
    /// The board read again under `generation`, by the read `attempt`.
    Reread { generation: u64, attempt: u32, read: Read },
    /// The lifecycle forgot the project and asks its board gone.
    Forget { command: CommandId },
    /// The delete `attempt` under `generation` went `result`.
    Dropped { generation: u64, attempt: u32, result: Result<Deleted, DropFault> },
    /// The store answered the release `attempt`: its file is of `generation`.
    Released { attempt: u32, generation: u64 },
}

/// What a caller hears.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    /// The board or task the caller addressed is no longer there.
    Stale,
    /// Taken, as of the board's revision `rev`, with the tasks it touched as
    /// they then stood and what it changed of each — saved, or not and why.
    /// `store_rev` is the store's revision of the board as the answer is
    /// given: the one the write landed at, once it has — what an agent's
    /// `task.since` takes next.
    Applied { rev: u64, store_rev: i64, unsaved: Option<NotSaved>, tasks: Vec<Touched>, not_carried: Vec<NotCarried> },
    Refused { refusal: Refusal },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Effect {
    Reply { ask: AskId, answer: Answer },
    /// Read the board under `generation`; it comes back as `Loaded`.
    Load { generation: u64, attempt: u32 },
    /// Write `change` to the store's board `board`, computed against its
    /// revision `expected_rev`, under the request `id`, by `attempt`, under
    /// `generation`; it comes back as `Wrote`.
    Write { id: String, attempt: u32, generation: u64, board: String, expected_rev: i64, writers: BTreeSet<String>, change: BoardDiff },
    /// Read the board again under `generation`, its receipt with it; it
    /// comes back as `Reread`.
    Reread { generation: u64, attempt: u32 },
    /// Delete the board's rows under `generation`; it comes back as `Dropped`.
    Drop { generation: u64, attempt: u32 },
    /// Ask the store, under its lock, whether the rows were deleted from its
    /// file, of `generation`; it comes back as `Released`.
    Release { attempt: u32, generation: u64 },
    /// Answer a lifecycle command.
    AnswerCommand { command: CommandId, outcome: Forgot },
}

impl Event {
    /// The file in place, when the event answers a call the store refused
    /// on entry because it was made for another.
    fn stale(&self) -> Option<u64> {
        match self {
            Event::Wrote { outcome: WriteOutcome::Stale { generation }, .. }
            | Event::Loaded { read: Read::Stale { generation }, .. }
            | Event::Reread { read: Read::Stale { generation }, .. }
            | Event::Dropped { result: Err(DropFault::Stale { generation }), .. } => Some(*generation),
            _ => None,
        }
    }
}

pub fn update(state: &State, event: Event) -> Next<State, Effect> {
    // A call refused for another file tells which file is in place: that
    // is learned first, and the answer is then one under an older file —
    // passed over, let go or done again by the rules for those.
    let mut learned = state.clone();
    if !event.stale().is_some_and(|generation| facts::learned(&mut learned, generation)) {
        return handle(state, event);
    }
    let next = handle(&learned, event);
    match next.state {
        Some(_) => next,
        None => settle(learned, next.effects),
    }
}

fn handle(state: &State, event: Event) -> Next<State, Effect> {
    match event {
        Event::Intent { ask, intent } => on_intent(state, ask, *intent),
        Event::Loaded { generation, attempt, read } => on_loaded(state, generation, attempt, read),
        Event::StoreFacts { store, generation } => facts::store(state, store, generation),
        Event::ProjectFacts { teams, leaving, observed_at, forgotten } => facts::project(state, teams, leaving, observed_at, forgotten),
        Event::Wrote { id, attempt, .. } if matches!(state.stage, Stage::Forgetting(_)) => forget::landed(state, &id, attempt),
        Event::Wrote { id, attempt, generation, outcome } => {
            on_held(state, |held, _, effects| write::wrote(held, &state.facts, &id, attempt, generation, outcome, effects))
        }
        Event::Resend { id, attempt } => on_held(state, |held, _, _| write::resend(held, &id, attempt)),
        Event::RetryDue { id } => on_held(state, |held, _, _| write::retry_due(held, &id)),
        Event::LoadDue { attempt } => on_load_due(state, attempt),
        Event::Reread { generation, attempt, read } => {
            on_held(state, |held, notices, effects| reread::reread(held, &state.facts, generation, attempt, read, notices, effects))
        }
        Event::Forget { command } => forget::forget(state, command),
        Event::Dropped { generation, attempt, result } => forget::dropped(state, generation, attempt, result),
        Event::Released { attempt, generation } => forget::released(state, attempt, generation),
    }
}

pub fn work(state: &State) -> Owed<Effect, Event> {
    match &state.stage {
        Stage::Loading { attempt } => match state.facts.store.readable() {
            Readable::Read | Readable::Once => Owed::nothing().run(Effect::Load { generation: state.facts.generation, attempt: *attempt }),
            Readable::Wait => Owed::nothing(),
        },
        Stage::Ready(held) => write::owed(held),
        // The write already in the store lands before the rows go, and they go
        // once a command asks; a delete through the live store is made final
        // by its release.
        Stage::Forgetting(forgetting) => match (&forgetting.flight, forgetting.deleted) {
            (Some(_), _) => Owed::nothing(),
            (None, _) if forgetting.commands.is_empty() => Owed::nothing(),
            (None, Some(generation)) => Owed::nothing().run(Effect::Release { attempt: forgetting.attempt, generation }),
            (None, None) => Owed::nothing().run(Effect::Drop { generation: state.facts.generation, attempt: forgetting.attempt }),
        },
        // A board the store could not read is read again after the pause,
        // while the store is ready — a read begun goes to its end whatever
        // the store says meanwhile; one whose rows do not hold together, or
        // whose store is not ready, waits for a new file.
        Stage::Unreadable { fault: LoadFault::Failed { .. }, attempt, reading: true } => {
            Owed::nothing().run(Effect::Load { generation: state.facts.generation, attempt: *attempt })
        }
        Stage::Unreadable { fault: LoadFault::Failed { .. }, attempt, reading: false } if state.facts.store.readable() == Readable::Read => {
            Owed::nothing().after(RETRY_AFTER, Event::LoadDue { attempt: *attempt })
        }
        Stage::Unreadable { .. } | Stage::Done { .. } => Owed::nothing(),
    }
}

/// `step` made on the board held: when it answers that the event was the
/// board's, the board moves on and what is owed next is settled.
fn on_held(state: &State, step: impl FnOnce(&mut Held, &mut Vec<Notice>, &mut Vec<Effect>) -> bool) -> Next<State, Effect> {
    let mut next = state.clone();
    let Some(held) = next.stage.held_mut() else { return stay() };
    let mut effects = Vec::new();
    if !step(held, &mut next.notices, &mut effects) {
        return stay();
    }
    settle(next, effects)
}

/// `state` with what a held board owes next settled — an overlay begun, a
/// receipt read, a write frozen — and `effects` asked for in order.
fn settle(mut state: State, mut effects: Vec<Effect>) -> Next<State, Effect> {
    let State { project, life, run, facts, stage, writes, notices } = &mut state;
    let Some(held) = stage.held_mut() else { return effects.into_iter().fold(to(state), Next::run) };
    write::drop_stale(held, facts);
    facts::begin_overlay(held, facts);
    reread::confirm(held, facts);
    // A queued request may lose its author or destination while an earlier
    // batch is in SQL. After that receipt, re-evaluate only what is still owed.
    if held.flight.is_none() && held.reread.is_none() && held.overlay.is_none() {
        if let Some(live) = &facts.teams {
            if held.unsaved.iter().any(|u| u.actor.team().into_iter().chain(u.op.target_team()).any(|team| !live.contains(team))) {
                reread::decide_again(held, facts, notices, &mut effects);
            }
        }
    }
    write::freeze(
        held,
        facts,
        || {
            *writes += 1;
            format!("{run}/{project}/{life}/{writes}")
        },
        &mut effects,
    );
    effects.into_iter().fold(to(state), Next::run)
}

fn refuse(ask: AskId, refusal: impl Into<Refusal>) -> Next<State, Effect> {
    stay().run(Effect::Reply { ask, answer: Answer::Refused { refusal: refusal.into() } })
}

impl State {
    /// The board as an ask from a caller `closing` or not meets it: held, or
    /// the board's own refusal — in the one order every ask is refused in,
    /// a read's as an intent's.
    pub fn met_by(&self, closing: bool, team: Option<&str>) -> Result<&Held, BoardRefusal> {
        let held = self.met(closing)?;
        if let Some(team) = team {
            let teams = self.facts.teams.as_ref().ok_or(BoardRefusal::Loading)?;
            if self.facts.leaving.contains(team) {
                return Err(BoardRefusal::Closing);
            }
            if !teams.contains(team) {
                return Err(BoardRefusal::UnknownTeam { team: team.into() });
            }
        }
        Ok(held)
    }

    pub fn met(&self, closing: bool) -> Result<&Held, BoardRefusal> {
        let held = match &self.stage {
            Stage::Ready(held) => held,
            Stage::Loading { .. } => return Err(BoardRefusal::Loading),
            Stage::Unreadable { fault, .. } => return Err(BoardRefusal::Unreadable { fault: fault.clone() }),
            Stage::Forgetting(_) | Stage::Done { .. } => return Err(BoardRefusal::Forgotten),
        };
        if closing {
            return Err(BoardRefusal::Closing);
        }
        if self.facts.forgotten {
            return Err(BoardRefusal::Forgotten);
        }
        Ok(held)
    }
}

fn on_intent(state: &State, ask: AskId, intent: Intent) -> Next<State, Effect> {
    let stale = || stay().run(Effect::Reply { ask, answer: Answer::Stale });
    if intent.guard.as_ref().is_some_and(|guard| guard.life != state.life) {
        return stale();
    }
    let held = match state.met_by(intent.closing, intent.actor.team()) {
        Ok(held) => held,
        Err(refusal) => return refuse(ask, refusal),
    };
    if let Some(guard) = &intent.guard {
        let valid = match intent.op.target() {
            Some(id) => guard.check_task(&held.data, id).is_ok(),
            None => guard.uid.is_none(),
        };
        if !valid {
            return stale();
        }
    }
    if let Some(condition) = state.facts.store.read_only() {
        return refuse(ask, BoardRefusal::ReadOnly { condition });
    }
    if state.facts.teams.is_none() {
        return refuse(ask, BoardRefusal::Loading);
    }
    if let Some(id) = intent.op.assignment_target() {
        if let Some(current) = held.data.find(id) {
            if held.confirmed.board.find(id).is_none_or(|saved| saved.uid != current.uid) {
                return refuse(ask, BoardRefusal::Loading);
            }
            if current.team_id.as_ref().is_some_and(|id| state.facts.leaving.contains(id)) {
                return refuse(ask, BoardRefusal::Closing);
            }
        }
    }
    let decided = match intent::decide(&held.data, state.facts.teams.as_ref(), &intent.op, &intent.actor, &intent.roster, intent.at) {
        Ok(decided) => decided,
        Err(refusal) => return refuse(ask, refusal),
    };
    if decided.tasks.iter().any(|t| t.task.team_id.as_ref().is_some_and(|id| state.facts.leaving.contains(id))) {
        return refuse(ask, BoardRefusal::Closing);
    }
    let changed = decided.board != held.data;
    let rev = if changed { held.rev + 1 } else { held.rev };
    let waiter = Waiter { ask, rev, tasks: decided.tasks, not_carried: decided.not_carried };
    if !changed && held.saved >= held.rev {
        // A batch that changed nothing on a board whose writes up to now
        // have landed: nothing to wait for, nor to decide again.
        return stay().run(write::reply(waiter, held.confirmed.store_rev, None));
    }
    let binding = intent::bind(&held.data, &intent.op);
    let mut next = Held::clone(held);
    if changed {
        // A new intent asks for a write now: the last refusal does not wait.
        next.fault = None;
        next.data = decided.board;
        next.rev = rev;
    }
    // Kept to be decided again in its turn — a batch that changed nothing
    // too, and whether or not its caller still waits.
    let heard = waiter.tasks.iter().map(|touched| touched.task.id.clone()).collect();
    next.unsaved.push(Unsaved { rev, ask, op: intent.op, guard: intent.guard, binding, board_id: held.confirmed.id.clone(), actor: intent.actor, roster: intent.roster, at: intent.at, heard });
    let mut effects = Vec::new();
    match write::held_back(&next) {
        // Behind a write that has lost its outcome too often, or behind a
        // refusal nothing will try again: its caller hears so at once.
        Some(code) => effects.push(write::reply(waiter, next.confirmed.store_rev, Some(code))),
        None => next.waiting.push(waiter),
    }
    settle(State { stage: Stage::Ready(Box::new(next)), ..state.clone() }, effects)
}

/// The pause after the load `attempt` the store could not make is over: the
/// board is read again, its stage kept — while the store is ready.
fn on_load_due(state: &State, attempt: u32) -> Next<State, Effect> {
    match &state.stage {
        Stage::Unreadable { fault: fault @ LoadFault::Failed { .. }, attempt: now, reading: false }
            if *now == attempt && state.facts.store.readable() == Readable::Read =>
        {
            to(State { stage: Stage::Unreadable { fault: fault.clone(), attempt: attempt + 1, reading: true }, ..state.clone() })
        }
        _ => stay(),
    }
}

fn on_loaded(state: &State, generation: u64, attempt: u32, read: Read) -> Next<State, Effect> {
    // A read is this attempt's, under the generation the board knows; an
    // older one's is passed over — the current generation's is listed.
    let current = matches!(state.stage, Stage::Loading { attempt: now } | Stage::Unreadable { attempt: now, reading: true, .. } if now == attempt);
    if !current || generation < state.facts.generation {
        return stay();
    }
    let stage = match read {
        Read::Board(board) => Stage::Ready(Box::new(Held::read(Some(*board), &state.facts))),
        Read::Nothing => Stage::Ready(Box::new(Held::read(None, &state.facts))),
        Read::Unreadable(fault) => Stage::Unreadable { fault, attempt, reading: false },
        // Refused for another file: that file is learned before this (see
        // `update`), and the load under it is owed.
        Read::Stale { .. } => return stay(),
    };
    settle(State { stage, ..state.clone() }, Vec::new())
}

#[cfg(test)]
mod tests;
