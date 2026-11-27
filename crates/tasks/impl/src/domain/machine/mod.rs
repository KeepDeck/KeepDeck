//! The board machine: one instance per workspace board, the one writer of
//! it (artifact `board-machine`, §4–§6). It reads the board from the store,
//! decides every intent on it whole, and answers each once the write that
//! carries it has landed or not.

mod facts;
mod forget;
mod intent;
mod port;
mod reread;
mod retire;
mod write;

use std::collections::{BTreeMap, BTreeSet};

use keepdeck_fsm::{stay, to, Next, Owed};
use serde::Serialize;
use ts_rs::TS;

use super::board::Board;
use super::create::NotCarried;
use super::diff::BoardDiff;
use super::model::Actor;

pub use forget::{CommandId, Deleted, DropFault, Forgetting, Forgot};
pub use intent::{BoardRefusal, Condition, LoadFault, Op, Refusal, Touched};
pub use port::{BoardStore, BoardWrite};
pub use reread::{Notice, Rereading, Why, ROUNDS_MAX};
pub use retire::{Checkout, Exit};
pub use write::{Fault, Flight, NotSaved, Phase, Saving, WriteOutcome, WriteRefusal, RESEND_AFTER, RETRY_AFTER, UNKNOWNS_TOLD};

/// A caller's ask, by the id its requester minted: what a reply names.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AskId(pub u64);

/// Whether the store takes writes for the generation it is in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "kebab-case")]
#[ts(export, export_to = "tasks/")]
pub enum Writable {
    /// The store has not said yet: before its first fact, or for a newer
    /// file a board learned of from an answer before that file's fact came.
    /// Short — the fact is sent in the same step that changes the file —
    /// so a load waits for it, a write already taken is held, and a new
    /// intent is refused read-only, as while a board loads.
    Pending,
    Writable,
    /// Moving them in failed.
    Failed,
}

/// The store as the board last heard of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "kebab-case", tag = "kind")]
#[ts(export, export_to = "tasks/")]
pub enum Store {
    Ready { writable: Writable },
    Damaged,
    Missing,
    TooNew,
}

impl Store {
    /// Why nothing can be written now, or nothing when it can.
    fn read_only(self) -> Option<Condition> {
        match self {
            Store::Ready { writable: Writable::Writable } => None,
            Store::Ready { writable: Writable::Pending } => Some(Condition::Pending),
            Store::Ready { writable: Writable::Failed } => Some(Condition::Failed),
            Store::Damaged => Some(Condition::Damaged),
            Store::Missing => Some(Condition::Missing),
            Store::TooNew => Some(Condition::TooNew),
        }
    }

    /// What a board not yet read may do with the store: a load goes to a
    /// store that said it takes writes, and waits while it has not said.
    fn readable(self) -> Readable {
        match self {
            Store::Ready { writable: Writable::Writable } => Readable::Read,
            Store::Ready { writable: Writable::Pending } => Readable::Wait,
            Store::Ready { writable: Writable::Failed } => Readable::Refuse,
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
    /// Moving them in failed: nothing is read — the board is unreadable for
    /// it, every ask refused at once.
    Refuse,
}

/// `stage` as the store now meets it: a board not yet read under a failed
/// move is unreadable for it, and one unreadable for it is to be read again
/// once a move is under way or through.
fn meeting_store(stage: Stage, store: Store) -> Stage {
    match (stage, store.readable()) {
        (Stage::Loading { attempt }, Readable::Refuse) => Stage::Unreadable { fault: LoadFault::MoveFailed, attempt, reading: false },
        (Stage::Unreadable { fault: LoadFault::MoveFailed, attempt, .. }, Readable::Read | Readable::Once | Readable::Wait) => {
            Stage::Loading { attempt: attempt + 1 }
        }
        (stage, _) => stage,
    }
}

/// The last value of each fact the board follows (§3, §10): read at the
/// start from the streams it then follows, so none is missed between.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Facts {
    pub store: Store,
    /// Rises with every replacement of the store's file.
    pub generation: u64,
    /// The workspace's live teams; `None` while there is no such fact, and
    /// then no team's tasks are touched.
    pub teams: Option<BTreeSet<String>>,
    /// The lifecycle forgot the workspace.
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
}

/// The board as the store confirmed it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Confirmed {
    pub board: Board,
    /// The store's own id of the board — never the workspace's, which is
    /// used again; none while the store holds no row of it.
    pub id: Option<String>,
    /// The store's revision of the board.
    pub store_rev: i64,
    /// Each task's landings, by uid.
    pub landings: BTreeMap<String, Landing>,
    /// The id of the last request the store applied to the board.
    pub receipt: Option<String>,
    /// The store's generation it was confirmed under.
    pub generation: u64,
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
    /// What each key it names stood for when it was taken — a task's uid,
    /// or none — in the order the op names them: deciding it again follows
    /// those tasks, under whatever keys they stand then.
    pub binding: Vec<Option<String>>,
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
}

impl Held {
    /// Whether it owes the store what was asked of it: an intent not yet
    /// written, or all it holds written over a replaced file. A team pruned
    /// with nobody asking is pruned again at the next load: it is owed
    /// nobody, and never holds a turn-off.
    pub fn owes(&self) -> bool {
        self.overlay.is_some() || !self.unsaved.is_empty()
    }

    /// A board read under `generation` — `None` for one the store has no
    /// row of yet, which is born empty — brought to the live `teams`.
    fn read(read: Option<LoadedBoard>, generation: u64, teams: Option<&BTreeSet<String>>) -> Held {
        let read = read.unwrap_or_else(LoadedBoard::empty);
        let mut data = read.board.clone();
        let pruned = teams.is_some_and(|teams| data.keep_teams(teams));
        Held {
            data,
            rev: u64::from(pruned),
            confirmed: Confirmed { board: read.board, id: read.id, store_rev: read.store_rev, landings: read.landings, receipt: read.receipt, generation },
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
    /// The boards are being turned off: no new intent is taken, what was
    /// taken is written while there is something to write, and the last
    /// step is owed once it is done.
    Retiring { held: Box<Held>, checkout: Option<Checkout>, checkouts: u32 },
    /// The workspace was forgotten: the board's rows are being deleted.
    Forgetting(Box<Forgetting>),
    /// The last stage: the registry lets the instance go.
    Done { why: Ended },
}

impl Stage {
    /// The board held, in a stage that holds one.
    fn held_mut(&mut self) -> Option<&mut Held> {
        match self {
            Stage::Ready(held) | Stage::Retiring { held, .. } => Some(held),
            Stage::Loading { .. } | Stage::Unreadable { .. } | Stage::Forgetting(_) | Stage::Done { .. } => None,
        }
    }
}

/// Why a board's life ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ended {
    /// The boards were turned off.
    Off,
    /// The workspace was forgotten, and the board never read.
    Forgotten,
    /// The workspace was forgotten, and the board's rows deleted.
    Dropped,
}

/// Why an instance is started: to open the board, or to forget it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Start {
    Open,
    /// Started for a forget: it goes to forgetting at once, though the
    /// workspace is already forgotten when it does. The command comes as a
    /// `Forget` of its own, which its caller can wait on; the rows are
    /// deleted once it has, so there is always a command to hear how.
    Forget,
}

/// One board's machine.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct State {
    pub ws: String,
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
    /// An instance started for `start`. A forgotten workspace's board is not
    /// read: an ordinary ask cannot bring a forgotten board back.
    pub fn start(start: Start, ws: impl Into<String>, life: u64, run: impl Into<String>, facts: Facts) -> State {
        let stage = match start {
            Start::Forget => Stage::Forgetting(Box::new(forget::started(Vec::new()))),
            Start::Open if facts.forgotten => Stage::Done { why: Ended::Forgotten },
            Start::Open => meeting_store(Stage::Loading { attempt: 0 }, facts.store),
        };
        State { ws: ws.into(), life, run: run.into(), facts, stage, writes: 0, notices: Vec::new() }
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
    /// The boards are off: the store takes no call.
    Off,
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
    pub ask: AskId,
    pub actor: Actor,
    pub closing: bool,
    pub roster: Vec<String>,
    pub op: Op,
    pub at: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    Intent(Box<Intent>),
    /// The board read under `generation`, by the load `attempt`.
    Loaded { generation: u64, attempt: u32, read: Read },
    /// The store's state and generation, as its housekeeping last said.
    StoreFacts { store: Store, generation: u64 },
    /// The workspace's live teams and whether it is forgotten, as the
    /// lifecycle last said.
    WorkspaceFacts { teams: Option<BTreeSet<String>>, forgotten: bool },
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
    /// The boards are being turned off; the store's generation as read
    /// under its lock.
    Retire { generation: u64 },
    /// The store answered the last step `attempt`: its file is of `generation`.
    CheckedOut { attempt: u32, generation: u64 },
    /// The lifecycle forgot the workspace and asks its board gone.
    Forget { command: CommandId },
    /// The delete `attempt` under `generation` went `result`.
    Dropped { generation: u64, attempt: u32, result: Result<Deleted, DropFault> },
    /// The store answered the release `attempt`: its file is of `generation`.
    Released { attempt: u32, generation: u64 },
}

/// What a caller hears.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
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
    Write { id: String, attempt: u32, generation: u64, board: String, expected_rev: i64, change: BoardDiff },
    /// Read the board again under `generation`, its receipt with it; it
    /// comes back as `Reread`.
    Reread { generation: u64, attempt: u32 },
    /// Ask the store, under its lock, whether its file is still of
    /// `generation`; it comes back as `CheckedOut`.
    CheckOut { attempt: u32, generation: u64 },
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
        Event::Intent(intent) => on_intent(state, *intent),
        Event::Loaded { generation, attempt, read } => on_loaded(state, generation, attempt, read),
        Event::StoreFacts { store, generation } => facts::store(state, store, generation),
        Event::WorkspaceFacts { teams, forgotten } => facts::workspace(state, teams, forgotten),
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
        Event::Retire { generation } => retire::retire(state, generation),
        Event::CheckedOut { attempt, generation } => retire::checked_out(state, attempt, generation),
        Event::Forget { command } => forget::forget(state, command),
        Event::Dropped { generation, attempt, result } => forget::dropped(state, generation, attempt, result),
        Event::Released { attempt, generation } => forget::released(state, attempt, generation),
    }
}

pub fn work(state: &State) -> Owed<Effect, Event> {
    match &state.stage {
        Stage::Loading { attempt } => match state.facts.store.readable() {
            Readable::Read | Readable::Once => Owed::nothing().run(Effect::Load { generation: state.facts.generation, attempt: *attempt }),
            Readable::Wait | Readable::Refuse => Owed::nothing(),
        },
        Stage::Ready(held) => write::owed(held, true, Owed::nothing()),
        // Once its last step is owed, a retiring board owes nothing else: a
        // write kept as it was is not sent again, nor its receipt read, while
        // the store says whether its file is still the one the board knows.
        Stage::Retiring { checkout: Some(checkout), .. } => {
            Owed::nothing().run(Effect::CheckOut { attempt: checkout.attempt, generation: checkout.generation })
        }
        // A retiring board tries a refused write again only to wait out a
        // store that takes none now; otherwise it gives up.
        Stage::Retiring { held, checkout: None, .. } => {
            let retries = held.fault.as_ref().is_some_and(|fault| retire::waits_out(fault, &state.facts));
            write::owed(held, retries, Owed::nothing())
        }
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
        // while the store's boards have moved in — a read begun goes to its
        // end whatever the store says meanwhile; one whose rows do not hold
        // together, or whose store is not ready, waits for a new file, and
        // one unreadable for a failed move waits for a move.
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
/// receipt read, a write frozen, and for a retiring board its last step —
/// and `effects` asked for in order.
fn settle(mut state: State, mut effects: Vec<Effect>) -> Next<State, Effect> {
    let State { ws, life, run, facts, stage, writes, notices: _ } = &mut state;
    let (held, retiring) = match stage {
        Stage::Ready(held) => (held, None),
        Stage::Retiring { held, checkout, checkouts } => (held, Some((checkout, checkouts))),
        Stage::Loading { .. } | Stage::Unreadable { .. } | Stage::Forgetting(_) | Stage::Done { .. } => return effects.into_iter().fold(to(state), Next::run),
    };
    write::drop_stale(held, facts);
    facts::begin_overlay(held, facts);
    reread::confirm(held, facts);
    write::freeze(
        held,
        facts,
        || {
            *writes += 1;
            format!("{run}/{ws}/{life}/{writes}")
        },
        &mut effects,
    );
    if let Some((checkout, checkouts)) = retiring {
        retire::check(held, facts, checkout, checkouts);
    }
    effects.into_iter().fold(to(state), Next::run)
}

fn refuse(ask: AskId, refusal: impl Into<Refusal>) -> Next<State, Effect> {
    stay().run(Effect::Reply { ask, answer: Answer::Refused { refusal: refusal.into() } })
}

/// What an ask means to do with the board.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Asks {
    /// To read it: a board held answers, a retiring one too.
    ToRead,
    /// To change it: only a board taking intents does.
    ToChange,
}

impl State {
    /// The board as an ask from a caller `closing` or not meets it: held, or
    /// the board's own refusal — in the one order every ask is refused in,
    /// a read's as an intent's.
    pub fn met(&self, closing: bool, asks: Asks) -> Result<&Held, BoardRefusal> {
        let held = match &self.stage {
            Stage::Ready(held) => held,
            Stage::Retiring { held, .. } if asks == Asks::ToRead => held,
            Stage::Retiring { .. } => return Err(BoardRefusal::Off),
            Stage::Loading { .. } => return Err(BoardRefusal::Loading),
            Stage::Unreadable { fault, .. } => return Err(BoardRefusal::Unreadable { fault: fault.clone() }),
            Stage::Forgetting(_) | Stage::Done { why: Ended::Forgotten | Ended::Dropped } => return Err(BoardRefusal::Forgotten),
            Stage::Done { why: Ended::Off } => return Err(BoardRefusal::Closed),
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

fn on_intent(state: &State, intent: Intent) -> Next<State, Effect> {
    let held = match state.met(intent.closing, Asks::ToChange) {
        Ok(held) => held,
        Err(refusal) => return refuse(intent.ask, refusal),
    };
    if let Some(condition) = state.facts.store.read_only() {
        return refuse(intent.ask, BoardRefusal::ReadOnly { condition });
    }
    let decided = match intent::decide(&held.data, state.facts.teams.as_ref(), &intent.op, &intent.actor, &intent.roster, intent.at) {
        Ok(decided) => decided,
        Err(refusal) => return refuse(intent.ask, refusal),
    };
    let changed = decided.board != held.data;
    let rev = if changed { held.rev + 1 } else { held.rev };
    let waiter = Waiter { ask: intent.ask, rev, tasks: decided.tasks, not_carried: decided.not_carried };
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
    next.unsaved.push(Unsaved { rev, ask: intent.ask, op: intent.op, binding, actor: intent.actor, roster: intent.roster, at: intent.at, heard });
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
/// board is read again, its stage kept — while the store's boards have
/// moved in.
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
        Read::Board(board) => Stage::Ready(Box::new(Held::read(Some(*board), generation, state.facts.teams.as_ref()))),
        Read::Nothing => Stage::Ready(Box::new(Held::read(None, generation, state.facts.teams.as_ref()))),
        Read::Off => Stage::Done { why: Ended::Off },
        Read::Unreadable(fault) => Stage::Unreadable { fault, attempt, reading: false },
        // Refused for another file: that file is learned before this (see
        // `update`), and the load under it is owed.
        Read::Stale { .. } => return stay(),
    };
    settle(State { stage, ..state.clone() }, Vec::new())
}

#[cfg(test)]
mod tests;
