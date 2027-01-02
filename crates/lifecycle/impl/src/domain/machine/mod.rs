//! The lifecycle machine: its state, its events and effects, and the two pure
//! functions the runtime calls — `update` for an event, `work` for what a
//! state needs.
//!
//! `update` applies the event, then lets every operation advance as far as
//! the state now allows (`settle`): an operation's next step depends on facts
//! — a durable deck command, the last session of its team ended — and not on
//! which event made them true, so the order events arrive in changes nothing.

mod assignments;
mod boot;
mod boundary;
mod capture;
mod create;
mod edit;
pub mod history;
mod launch;
mod managed;
pub mod migration;
mod page;
mod project;
mod receipts;
mod sessions;
mod rows;
mod roots;
pub mod queries;
pub mod snapshot;
pub mod start;
pub mod teams;
mod teardown;

use crate::domain::command::{Cmd, Command, Outcome, Owner, Revision, WakeEdit, Why};
use crate::domain::dir::Dir;
use crate::domain::ids::{AskId, AttemptId, CommandId, Counter, OpId, PaneId, PermitId, TeamId, WorkspaceId};
use crate::domain::journal::{Entry, Receipt, Step, Ticket};
use crate::domain::model::{Answer, ExitReport, Intent, Refusal, RunId};
use crate::domain::world::{DeckFacts, World};
use keepdeck_fsm::{stay, to, Next, Owed, Work as Owe};
use keepdeck_lifecycle_api::SessionId;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Duration;

pub(crate) use assignments::registry::{starts_empty, Limit, StoredLimit};
pub(crate) use assignments::Claimants;
pub use assignments::registry::{MembershipWrite, Roster, SavedSeat};
pub use boot::Load;
pub use page::PageEvent;
pub use create::{check_team_share, Create, CreateStage, Fork, ForkStage, TeamShareCheck};
pub use sessions::Sessions;
pub use launch::{Attempt, LaunchOwner, LaunchPlace, LeaseAsk, Permit, PlaceAt, Session, SessionOwner, SessionState, WriteTarget};
pub use teardown::{TearPhase, Teardown};

/// How long a Close waits for the launch state to answer «retire».
pub const RETIRE_WAIT: Duration = Duration::from_secs(2);
/// How long a Close waits for planting leases given before it.
pub const LEASE_WAIT: Duration = Duration::from_secs(5);
/// Warn when a started launch has not reported its session by this time.
pub const REGISTRATION_WAIT: Duration = Duration::from_secs(5);
/// How long a launch permit lives unspent.
pub const PERMIT_LIFE: Duration = Duration::from_secs(30);
/// How long a plugin's hook the machine waits on may take to answer: the
/// fork step's, and a resume's plan.
pub const HOOK_DEADLINE: Duration = Duration::from_secs(120);

/// What has been forgotten — only grows. A write whose source is here is
/// refused at its commit; what was accepted before is removed by the
/// operation's cleanup.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS)]
#[ts(export, export_to = "lifecycle/")]
pub struct Forgotten {
    pub workspaces: BTreeSet<WorkspaceId>,
    pub teams: BTreeSet<TeamId>,
    pub panes: BTreeSet<PaneId>,
}

impl Forgotten {
    /// The commit check: a write from this source is refused. The source is
    /// the writer's trusted one — its workspace and, when it has them, its
    /// team and pane — so the check needs nothing but the set.
    pub fn source(&self, workspace: &WorkspaceId, team: Option<&TeamId>, pane: Option<&PaneId>) -> bool {
        self.workspaces.contains(workspace)
            || team.is_some_and(|team| self.teams.contains(team))
            || pane.is_some_and(|pane| self.panes.contains(pane))
    }

    pub fn pane(&self, world: &World, pane: &PaneId) -> bool {
        if self.panes.contains(pane) {
            return true;
        }
        world.panes.get(pane).is_some_and(|row| {
            self.workspaces.contains(&row.workspace) || self.teams.contains(&row.team)
        })
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Counters {
    pub op: Counter,
    pub permit: Counter,
    pub attempt: Counter,
}

/// A command an operation sent, and its owner's answer when it came.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Sent {
    pub cmd: Cmd,
    pub outcome: Option<Outcome>,
    /// An earlier page answered, but the write was never confirmed on disk.
    #[serde(default)]
    needs_receipt: bool,
    /// Asked in a launch that ended before it was answered, and not asked
    /// again: a plan's build, which nobody in this launch asked for, or what
    /// a fork asked of a team no longer its own. It is settled, with no
    /// answer.
    #[serde(default)]
    pub lapsed: bool,
    /// Number of retries for this particular write in this launch.
    pub retries: usize,
}

impl Sent {
    pub fn new(cmd: Cmd) -> Sent {
        Sent { cmd, outcome: None, needs_receipt: false, lapsed: false, retries: 0 }
    }

    fn clears_conversation(&self) -> bool {
        matches!(self.cmd, Cmd::BeginFresh { .. } | Cmd::SetWake { edit: WakeEdit::ClearConversation, .. })
    }

    /// No answer is awaited for it any more: its owner's came, or it lapsed
    /// with its launch and none will come.
    pub fn answered(&self) -> bool {
        self.outcome.is_some() || self.lapsed
    }

    /// Settled: answered — and a deck command applied, also on disk — or
    /// lapsed with its launch.
    pub fn settled(&self, saved: Option<Revision>) -> bool {
        if self.lapsed {
            return true;
        }
        if self.needs_receipt {
            return false;
        }
        match (&self.outcome, self.cmd.owner()) {
            (None, _) => false,
            (Some(Outcome::Rejected { .. }), _) => true,
            (Some(outcome), Owner::Deck) => match outcome.revision() {
                Some(revision) => saved.is_some_and(|saved| saved >= revision),
                None => true,
            },
            (Some(_), _) => true,
        }
    }

    pub fn rejected(&self) -> Option<&Why> {
        match &self.outcome {
            Some(Outcome::Rejected { why }) => Some(why),
            _ => None,
        }
    }
}

/// The journal side of an operation: what is on disk, and the write or
/// removal on its way. Writes go one at a time: the next starts only once
/// the previous one's result is in.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Book {
    pub written: Option<Entry>,
    pub flying: Option<(u32, Entry)>,
    pub removing: Option<u32>,
    pub attempts: u32,
    /// The operation is over and waits only for its last steps to be on disk.
    #[serde(default)]
    pub ending: bool,
    /// The creation receipts that go with the entry, before it.
    #[serde(default)]
    pub spent: Arc<Vec<Receipt>>,
}

/// One operation of the machine.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Op {
    pub workspace: WorkspaceId,
    /// The door waiting for this operation's answer; gone once answered, and
    /// absent for an operation restored from the journal.
    pub ask: Option<AskId>,
    /// Journaled operations only.
    pub book: Option<Book>,
    pub sent: Vec<Sent>,
    pub kind: Kind,
    /// A step of its own failed this launch: it waits for the next one.
    pub owed: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Kind {
    InspectProject(Box<project::Pending>),
    CreateWorkspace,
    AddFolder,
    #[serde(alias = "detachFolder")]
    EditFolders {
        checked_page: Option<u64>,
        #[serde(default)]
        change: Option<Box<project::Change>>,
    },
    EditWorkspace,
    Create(Box<Create>),
    ChangeTeamTarget(Box<create::TargetChange>),
    MoveTeam(Box<create::TeamMove>),
    /// A pane added to a team: a seat, or a resume.
    Seat(create::Seat),
    Fork(Box<Fork>),
    Relocate(create::Relocate),
    Fresh(Box<crate::domain::command::FreshStart>),
    Teardown(Box<Teardown>),
    Restore,
    Resume { pane: PaneId },
    RemoveUnheld(teardown::Unheld),
    ManageWorktree(Box<managed::Job>),
    Reconcile(boot::Reconcile),
    /// One step of bringing a pane up, while its command is out.
    Start { pane: PaneId, run: RunId },
}

impl Op {
    pub fn new(workspace: WorkspaceId, ask: AskId, journaled: bool, kind: Kind) -> Op {
        Op { workspace, ask: Some(ask), book: journaled.then(Book::default), sent: Vec::new(), kind, owed: false }
    }

    /// Send a command; its id is its place among this operation's commands.
    pub fn send(&mut self, cmd: Cmd) -> usize {
        self.sent.push(Sent::new(cmd));
        self.sent.len() - 1
    }

    /// Send a command this operation has not sent yet: a step taken again
    /// asks nothing twice.
    pub fn send_once(&mut self, cmd: Cmd) {
        if !self.sent.iter().any(|sent| sent.cmd == cmd) {
            self.send(cmd);
        }
    }

    pub fn all_settled(&self, saved: Option<Revision>) -> bool {
        self.sent.iter().all(|sent| sent.settled(saved))
    }

    /// The entry this operation wants on disk now. A command is written
    /// settled by the one rule that settles it here — a deck command once its
    /// revision is saved — so a crash between the owner's answer and the
    /// deck's save asks it again; a refusal keeps its reason.
    pub fn entry(&self, id: OpId, saved: Option<Revision>) -> Option<Entry> {
        let work = match &self.kind {
            Kind::Create(create) => create.journaled()?,
            Kind::MoveTeam(change) => change.journaled()?,
            // The probe can still refuse and drop the operation. Never
            // dispatch a write which could outlive that refusal.
            Kind::Fork(fork) if fork.stage == ForkStage::Placing => return None,
            Kind::Fork(fork) => fork.journaled(),
            Kind::Teardown(teardown) => teardown.journaled()?,
            Kind::RemoveUnheld(unheld) => unheld.journaled(),
            Kind::ManageWorktree(job) => crate::domain::journal::Work::ManageWorktree { request: job.request.clone(), space: job.space.clone() },
            Kind::InspectProject(_)
            | Kind::CreateWorkspace
            | Kind::AddFolder | Kind::EditFolders { .. }
            | Kind::EditWorkspace
            | Kind::ChangeTeamTarget(_)
            | Kind::Seat(_)
            | Kind::Fresh(_)
            | Kind::Relocate(_)
            | Kind::Restore
            | Kind::Resume { .. }
            | Kind::Reconcile(_)
            | Kind::Start { .. } => return None,
        };
        let commands = self
            .sent
            .iter()
            .enumerate()
            .map(|(index, sent)| crate::domain::journal::Sent {
                command: Command { id: CommandId { op: id, index: index as u32 }, cmd: sent.cmd.clone() },
                settled: sent.settled(saved),
                rejected: sent.rejected().cloned(),
            })
            .collect();
        let (joined, done) = match &self.kind {
            Kind::Teardown(teardown) => (teardown.joined.clone(), teardown.done.clone()),
            Kind::RemoveUnheld(unheld) => (Vec::new(), unheld.done.clone()),
            Kind::Fork(fork) => (Vec::new(), fork.done.clone()),
            _ => (Vec::new(), Vec::new()),
        };
        Some(Entry { op: id, workspace: self.workspace.clone(), work, joined, commands, done })
    }
}

/// The lifecycle machine's state.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct State {
    #[serde(default)]
    pub page: u64,
    #[serde(default)]
    facts_page: u64,
    #[serde(default)]
    revision_floor: Option<Revision>,
    pub boot: boot::Boot,
    #[serde(default)]
    migration: Option<Box<migration::Pending>>,
    #[serde(default)]
    usage: migration::Usage,
    /// The sessions machine is gone: nothing launches until a restart.
    pub sessions_down: bool,
    pub world: World,
    #[serde(default)]
    pub receipts: Vec<crate::domain::journal::Receipt>,
    #[serde(default)]
    assignments: assignments::Assignments,
    #[serde(default)]
    registration: assignments::registry::Registration,
    pub ops: BTreeMap<OpId, Op>,
    pub forgotten: Forgotten,
    pub permits: BTreeMap<PermitId, Permit>,
    /// Admitted native writes. Neither a lease timer nor a page release ends one.
    #[serde(default, rename = "plantings")]
    pub writers: BTreeMap<PermitId, Permit>,
    pub attempts: BTreeMap<AttemptId, Attempt>,
    pub sessions: Sessions,
    /// The highest deck revision reported saved.
    pub saved: Option<Revision>,
    /// Only a completed settle lets a repeated save skip the next pass.
    /// After deserialization, run a full pass first.
    #[serde(skip)]
    settled: bool,
    pub next: Counters,
    /// Pane ids from the deck, the journal, the assignment roster, and every
    /// mint of this launch. It only grows: none of them is given again.
    #[serde(default)]
    pub named: BTreeSet<PaneId>,
    #[serde(default)]
    pub starts: start::Starts,
    #[serde(default)]
    roots: roots::Assignments,
}

/// A timer of the machine.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Timer {
    Retire { op: OpId },
    Leases { op: OpId },
    RetryDeck { command: CommandId },
    Registration { op: OpId },
    Permit { permit: PermitId },
    Fork { op: OpId },
    /// A resume's plan has had its hook's deadline.
    Plan { op: OpId },
}

/// The result of a git or store step.
pub type StepResult = Result<(), String>;

/// What happened.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Event {
    ManageWorktree { ask: AskId, request: Box<keepdeck_lifecycle_api::worktree::Request> },
    WorktreeDone { op: OpId, result: keepdeck_lifecycle_api::worktree::StepResult },
    ActivatePage { ask: AskId, page: u64 },
    Page { page: u64, event: PageEvent },
    /// The boot handshake: the deck's facts, and how it loaded — and the
    /// page's first facts about its panes, which turn the starts on.
    Handshake {
        ask: AskId,
        deck: DeckFacts,
        load: Load,
        #[serde(default)]
        starts: Option<start::StartFacts>,
    },
    /// A newer whole set of the page's facts about its panes.
    StartFacts { facts: start::StartFacts },
    /// The page saw a pane's process end: what the machine makes of it is
    /// the one answer.
    ExitObserved { ask: AskId, report: ExitReport },
    Intent { ask: AskId, intent: Intent },
    BeginTeam {
        ask: AskId, id: CommandId, read: Box<queries::FolderUsageRead>,
        disk: Box<queries::FolderUsageDisk>,
    },
    BeginChange {
        ask: AskId, id: CommandId, read: Box<queries::FolderUsageRead>,
        disk: Box<queries::FolderChangeDisk>,
    },
    BeginDetach { ask: AskId, id: CommandId, read: Box<queries::FolderUsageRead>, usage: queries::FolderUsage },
    ProjectInspected { op: OpId, result: crate::domain::doors::Inspection },
    /// The host supplies fresh ids, draws `numbers` for new panes and resolves
    /// placement aliases outside the pure machine. No fact is taken from the
    /// page.
    Assigning { ask: AskId, intent: Intent, candidates: Vec<String>, #[serde(default)] numbers: Vec<u64>, #[serde(default)] resolved: Option<Dir> },
    Lease { ask: AskId, lease: LeaseAsk },
    /// A planting lease handed back, or a launch that did not start.
    Release { permit: PermitId },
    /// Under the planting lock, immediately before the first write.
    BeginArm { ask: AskId, permit: PermitId, command: CommandId, workspace: WorkspaceId, dir: Dir },
    /// The native worker already holds the repository locks, and has read
    /// under them which linked checkout stands in the directory.
    BeginRootWrite {
        ask: AskId, workspace: WorkspaceId, team: Option<TeamId>, generation: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        folder_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        registration: Option<crate::domain::doors::LinkedKey>,
        #[serde(default)]
        claim: keepdeck_lifecycle_api::BranchClaim,
    },
    /// One relative gitlink in the leased checkout, never an arbitrary root.
    BeginNestedWrite {
        ask: AskId, workspace: WorkspaceId, team: Option<TeamId>, generation: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        folder_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        registration: Option<crate::domain::doors::LinkedKey>,
        relative: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        resolved: Option<Dir>,
    },
    /// A registered linked checkout of a project folder's repository. The
    /// native worker holds the repository locks and proves the registration
    /// before it publishes anything.
    BeginLinkedWrite {
        ask: AskId, workspace: WorkspaceId, folder_id: Option<String>, generation: u64,
        dir: Dir,
        target: WriteTarget,
    },
    #[serde(alias = "armEnded")]
    WriteEnded { permit: PermitId },
    /// The spawn door spends a permit, just before the launch.
    Admit { ask: AskId, permit: PermitId, owner: LaunchOwner, dir: Option<Dir> },
    /// The spawn door: this admitted launch did not start.
    NotStarted { attempt: AttemptId },
    /// An owner's answer to a command.
    Answered { id: CommandId, outcome: Outcome },
    DeckSaved { revision: Revision },
    /// The fork step: the hook call has really ended.
    HookEnded { op: OpId },
    JournalWritten { op: OpId, attempt: u32, result: StepResult },
    JournalRemoved { op: OpId, attempt: u32, result: StepResult },
    /// What is on disk at a candidate place.
    Probed { op: OpId, path: Dir, result: crate::domain::doors::Probe },
    Verified { op: OpId, result: StepResult },
    Created { op: OpId, result: crate::domain::doors::Created },
    BranchesRead { op: OpId, path: Dir, result: Result<Vec<(String, String)>, String> },
    StepDone { op: OpId, #[serde(default)] attempt: u32, #[serde(default)] slot: Option<usize>, step: Step, result: Result<(), crate::domain::doors::CleanError> },
    /// The spawn door's start boundary, for the attempts a Close took over.
    Cancelled { op: OpId, started: Vec<AttemptId> },
    SessionAppeared { session: SessionId, attempt: Option<AttemptId>, owner: SessionOwner, dir: Option<Dir> },
    SessionUnconfirmed { session: SessionId },
    SessionEnded { session: SessionId },
    SessionsGone,
    Timer(Timer),
}

/// What the handler does in the world.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Effect {
    ManageWorktree {
        op: OpId,
        request: Box<keepdeck_lifecycle_api::worktree::Request>,
        recovering: bool,
        protected: Vec<Dir>,
    },
    Answer { ask: AskId, answer: Answer },
    WriteJournal { op: OpId, attempt: u32, entry: Box<Entry> },
    /// The receipts first: while the entry stands, a launch that finds it
    /// can repeat this without any Git step.
    RemoveJournal { op: OpId, attempt: u32, spent: Arc<Vec<Receipt>> },
    InspectProject { op: OpId, check: Box<crate::domain::doors::FolderCheck> },
    Probe { op: OpId, repo: Dir, path: Dir, branch: String, base: Option<String> },
    VerifyCreated { op: OpId, ticket: Box<Ticket>, protected: crate::domain::doors::Protection },
    CreateWorktree { op: OpId, workspace: WorkspaceId, team: TeamId, ticket: Ticket, protected: crate::domain::doors::Protection },
    ReadBranches { op: OpId, repo: Dir, path: Dir },
    /// One removal or cleanup step; its result comes back as `StepDone`.
    Clean { op: OpId, #[serde(default)] attempt: u32, #[serde(default)] slot: Option<usize>, step: Step, how: Clean },
    /// Stop this exact session, by the sessions machine's one stop rule.
    Stop { session: SessionId },
    /// Cancel these admitted launches at the spawn door's start boundary.
    Cancel { op: OpId, attempts: Vec<AttemptId> },
    /// Something for the log. The machine names it; the handler words it.
    Warn { warning: Warning },
}

/// What the machine has the log say: a code and its data, never a sentence.
/// An error or a reason from the world travels as data.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Warning {
    /// An operation's entry was not written, by the write `attempt`.
    JournalNotWritten { op: OpId, attempt: u32, error: String },
    /// An operation's entry was not removed: the next launch finishes it.
    JournalNotRemoved { op: OpId, error: String },
    WorktreeRecovery { op: OpId, path: Dir, result: keepdeck_lifecycle_api::worktree::StepResult },
    /// The operations were still moving after `rounds` rounds of settling.
    NotSettled { rounds: u32 },
    /// The branches of a checkout to remove could not be read.
    BranchesUnread { op: OpId, path: Dir, error: String },
    /// Cleanup steps failed: the next launch retries them.
    StepsFailed { op: OpId, failed: usize },
    DeckWriteRefused { command: CommandId },
    RegistrationOverdue { op: OpId },
    /// One step of an operation failed.
    StepFailed { op: OpId, step: Step, reason: String },
    /// The stores kept data of workspaces that are gone: the next launch
    /// tries again.
    StoresKept { op: OpId, reason: String },
    CreationUncertain { op: OpId, path: Dir, reason: String },
    /// A ticket's worktree was not created at `path`.
    WorktreeNotCreated { op: OpId, path: Dir, reason: String },
    /// The workspace an operation adds to is gone: nothing more is added.
    WorkspaceGone { op: OpId },
    /// A seat's answer named panes its command did not add, or one twice:
    /// it was taken for a refusal.
    SeatStrayed { command: CommandId, panes: Vec<PaneId> },
}

/// What a cleanup step needs to be done.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Clean {
    /// Only a separate, explicit removal may request discard.
    Unheld { target: Box<crate::domain::doors::UnheldTarget> },
    Checkout { ticket: Box<Ticket>, protected: Arc<crate::domain::doors::Protection> },
    BranchAt { ticket: Box<Ticket>, protected: Arc<crate::domain::doors::Protection> },
    Disarm { dir: Dir },
    /// This workspace's data, out of the stores of Rust.
    Stores { workspace: WorkspaceId },
    /// A checkout's HEAD kept as a tag; a tag name in use is refused.
    TagHead { target: Box<crate::domain::doors::UnheldTarget> },
    Discard { plugin: String, paths: Vec<String> },
    /// Boot's reconciliation: the stores keep only these workspaces' data.
    Retain { workspaces: Vec<WorkspaceId> },
}

impl State {
    /// A machine started at app setup, on the journal read from the folder
    /// its copy holds, before the deck has loaded.
    pub fn start(journal: Vec<Entry>) -> State {
        let next = Counters {
            op: Counter::above(journal.iter().map(|entry| entry.op.0)),
            ..Counters::default()
        };
        let mut forgotten = Forgotten::default();
        for entry in &journal {
            boot::forget_closed(&mut forgotten, entry);
        }
        State {
            page: 0,
            facts_page: 0,
            revision_floor: None,
            boot: boot::Boot::Waiting { journal },
            migration: None,
            usage: migration::Usage::default(),
            sessions_down: false,
            world: World::default(),
            receipts: Vec::new(),
            assignments: assignments::Assignments::default(),
            registration: assignments::registry::Registration::default(),
            ops: BTreeMap::new(),
            forgotten,
            permits: BTreeMap::new(),
            writers: BTreeMap::new(),
            attempts: BTreeMap::new(),
            sessions: Sessions::default(),
            saved: None,
            settled: true,
            next,
            named: BTreeSet::new(),
            starts: start::Starts::default(),
            roots: roots::Assignments::default(),
        }
    }

    pub fn mint_op(&mut self) -> OpId {
        let (n, next) = self.next.op.next();
        self.next.op = next;
        OpId(n)
    }

    /// The first of the `drawn` numbers that names no pane yet; none when the
    /// host handed over no such number.
    pub fn mint_pane(&mut self, drawn: &mut impl Iterator<Item = u64>) -> Option<PaneId> {
        drawn.map(PaneId).find(|pane| self.named.insert(*pane))
    }

    /// The barrier is down: launches, removals and new operations may go.
    pub fn open(&self) -> bool {
        self.boot.open()
    }
}

/// Effects of one step, collected.
pub struct Fx(Vec<Effect>);

impl Fx {
    pub fn answer(&mut self, ask: AskId, answer: Answer) {
        self.0.push(Effect::Answer { ask, answer });
    }

    pub fn warn(&mut self, warning: Warning) {
        self.0.push(Effect::Warn { warning });
    }
}

/// Answer an operation's door, once.
pub fn answer_op(op: &mut Op, fx: &mut Fx, answer: Answer) {
    if let Some(ask) = op.ask.take() {
        fx.answer(ask, answer);
    }
}

pub fn update(state: &State, event: Event) -> Next<State, Effect> {
    // The writer and the page can report the same save. MembershipsSaved
    // still publishes a roster and answers its writer at the same revision.
    if state.settled && matches!(event,
        Event::Page { event: PageEvent::DeckSaved { revision }, .. } | Event::DeckSaved { revision }
            if Some(revision) <= state.saved
    ) {
        return stay();
    }
    let mut next = state.clone();
    let mut fx = Fx(Vec::new());
    step(&mut next, event, &mut fx);
    next.settled = settle(&mut next, &mut fx);
    next.registration.retain(&next.ops);
    roots::refresh(&mut next);
    let mut out = if &next == state { stay() } else { to(next) };
    for effect in fx.0 {
        out = out.run(effect);
    }
    out
}

fn step(state: &mut State, event: Event, fx: &mut Fx) {
    match event {
        Event::ManageWorktree { ask, request } => managed::capture(state, ask, request, fx),
        Event::WorktreeDone { op, result } => managed::done(state, op, result, fx),
        Event::ActivatePage { ask, page } => page::activate(state, ask, page, fx),
        Event::Page { page, event } => page::receive(state, page, event, fx),
        // Events recorded before pages were numbered belong to page zero.
        Event::Handshake { ask, deck, load, starts } => page::receive(state, 0, PageEvent::Handshake { ask, deck, load, starts, bindings: None, candidates: Vec::new(), roster: None }, fx),
        Event::StartFacts { facts } => page::receive(state, 0, PageEvent::StartFacts { facts }, fx),
        Event::ExitObserved { ask, report } => start::exit_observed(state, ask, report, fx),
        Event::BeginDetach { ask, id, read, usage } =>
            project::begin_edit(state, ask, id, &read, project::Check::Detach(usage), fx),
        Event::BeginTeam { ask, id, read, disk } =>
            create::begin_target(state, ask, id, &read, &disk, fx),
        Event::BeginChange { ask, id, read, disk } =>
            project::begin_edit(state, ask, id, &read, project::Check::Change(disk), fx),
        Event::ProjectInspected { op, result } => project::inspected(state, op, result, fx),
        Event::Intent { ask, intent } => capture::intent(state, ask, intent, Vec::new(), Vec::new(), None, fx),
        Event::Assigning { ask, intent, candidates, numbers, resolved } => {
            let first = OpId(state.next.op.upcoming());
            let fresh = candidates.clone();
            capture::intent(state, ask, intent, candidates, numbers, resolved, fx);
            if !fresh.is_empty() {
                if let Some((&op, _)) = state.ops.range(first..).find(|(_, op)| op.ask == Some(ask)) {
                    state.registration.issue(op, fresh);
                }
            }
        }
        Event::Lease { ask, lease } => launch::lease(state, ask, lease, fx),
        Event::Release { permit } => launch::release(state, permit),
        Event::BeginArm { ask, permit, command, workspace, dir } => launch::begin_arm(state, ask, permit, command, workspace, dir, fx),
        Event::BeginRootWrite { ask, workspace, team, folder_id, generation, registration, claim } => launch::begin_root_write(
            state, ask, workspace, launch::Assignment { team, folder_id, generation, registration, linked: None }, launch::WriteTarget::Root(claim), fx,
        ),
        Event::BeginNestedWrite { ask, workspace, team, folder_id, generation, registration, relative, resolved } => launch::begin_root_write(
            state, ask, workspace, launch::Assignment { team, folder_id, generation, registration, linked: None }, launch::WriteTarget::Nested { relative, resolved }, fx,
        ),
        Event::BeginLinkedWrite { ask, workspace, folder_id, generation, dir, target } => launch::begin_root_write(
            state, ask, workspace, launch::Assignment { team: None, folder_id, generation, registration: None, linked: Some(dir) }, target, fx,
        ),
        Event::WriteEnded { permit } => {
            state.writers.remove(&permit);
        }
        Event::Admit { ask, permit, owner, dir } => launch::admit(state, ask, permit, owner, dir, fx),
        Event::NotStarted { attempt } => {
            state.attempts.remove(&attempt);
        }
        Event::Answered { id, outcome } => answered(state, id, outcome, false, fx),
        Event::DeckSaved { revision } => page::receive(state, 0, PageEvent::DeckSaved { revision }, fx),
        Event::HookEnded { op } => {
            if let Some(Kind::Fork(fork)) = state.ops.get_mut(&op).map(|op| &mut op.kind) {
                fork.hook_ended = true;
            }
        }
        Event::JournalWritten { op, attempt, result } => journal_written(state, op, attempt, result, fx),
        Event::JournalRemoved { op, attempt, result } => journal_removed(state, op, attempt, result, fx),
        Event::Probed { op, path, result } => create::probed(state, op, path, result, fx),
        Event::Verified { op, result } => create::verified(state, op, result, fx),
        Event::Created { op, result } => create::created(state, op, result, fx),
        Event::BranchesRead { op, path, result } => teardown::branches_read(state, op, path, result, fx),
        Event::StepDone { op, attempt, slot, step, result } => teardown::step_done(state, op, attempt, slot, step, result, fx),
        Event::Cancelled { op, started } => boundary::cancelled(state, op, started),
        Event::SessionAppeared { session, attempt, owner, dir } => launch::appeared(state, session, attempt, owner, dir),
        Event::SessionUnconfirmed { session } => state.sessions.unconfirm(session),
        Event::SessionEnded { session } => state.sessions.end(session),
        Event::SessionsGone => {
            state.sessions_down = true;
            state.sessions.lost_watcher();
        }
        Event::Timer(timer) => self::timer(state, timer, fx),
    }
}

/// An owner's answer, taken once — the first; one for a command already
/// answered, or lapsed, changes nothing. A seat's answer owes the panes it
/// names their start; one naming a pane its command did not add, or one
/// twice, is not taken for a seat at all: the command reads refused. A
/// start's step moves its row.
fn answered(state: &mut State, id: CommandId, outcome: Outcome, from_page: bool, fx: &mut Fx) {
    let Some(op) = state.ops.get_mut(&id.op) else { return };
    let Some(sent) = op.sent.get_mut(id.index as usize) else { return };
    let guarded = matches!(&op.kind, Kind::Create(create) if create.selection.is_some());
    if !op.kind.accepts_receipt(state.page, &sent.cmd, &outcome) { return; }
    if let Kind::EditFolders { checked_page, .. } = op.kind {
        // A replacement may acknowledge an already durable write. A new
        // write always needs a check on the page about to perform it.
        match outcome {
            Outcome::Rejected { .. } => {}
            Outcome::Unchanged { .. } if matches!(sent.cmd, Cmd::DetachFolder { instance: None, .. } | Cmd::ChangeFolder { instance: None, .. }) => {}
            Outcome::Applied { .. } if checked_page == Some(state.page) => {}
            _ => return,
        }
    }
    let native = crate::domain::command::CARRIED.contains(&sent.cmd.owner());
    if (from_page && native) || (!from_page && !native && state.page != 0) {
        return;
    }
    // A project may already be visible. An incomplete receipt cannot
    // release its holds or be treated as a refusal before application.
    let receipt = matches!(outcome,
        Outcome::Applied { revision: Some(_) } | Outcome::Unchanged { revision: Some(_) } | Outcome::Rejected { .. }
    );
    if matches!(sent.cmd, Cmd::AddWorkspace { .. } | Cmd::AddFolder { .. } | Cmd::DetachFolder { .. } | Cmd::ChangeFolder { .. } | Cmd::MoveTeam { .. }) && !receipt {
        return;
    }
    if sent.needs_receipt {
        page::confirm(sent, outcome);
        if !sent.needs_receipt { state.assignments.received(sent, &state.world); }
        return;
    }
    if sent.answered() {
        return;
    }
    // A row write carries its revision even on an idempotent repeat. Only
    // boot may reconstruct a saved answer without a revision.
    let outcome = if rows::row_write(&sent.cmd) && !receipt {
        Outcome::Rejected { why: Why(serde_json::json!({ "kind": "failed" })) }
    } else {
        outcome
    };
    if rows::row_write(&sent.cmd) && matches!(outcome, Outcome::Rejected { .. }) {
        fx.warn(Warning::DeckWriteRefused { command: id });
    }
    let revision = outcome.revision();
    let seat = start::seat(&sent.cmd, &outcome);
    sent.outcome = Some(match &seat {
        Some(Err(_)) => Outcome::Rejected { why: Why(serde_json::json!({ "kind": "failed" })) },
        _ => outcome,
    });
    state.assignments.received(sent, &state.world);
    start::step_answered(state, id.op);
    match seat {
        Some(Ok(_)) if guarded => {} // A new team owes its starts only once saved.
        Some(Ok(panes)) => start::seated(state, id.op, panes, revision),
        Some(Err(panes)) => fx.warn(Warning::SeatStrayed { command: id, panes }),
        None => {}
    }
}

fn timer(state: &mut State, timer: Timer, fx: &mut Fx) {
    match timer {
        Timer::Permit { permit } => launch::release(state, permit),
        Timer::RetryDeck { command } => rows::retry(state, command),
        Timer::Retire { op } | Timer::Leases { op } => teardown::waited(state, op, &timer),
        Timer::Registration { op } => boundary::waited(state, op, fx),
        Timer::Fork { op } => create::fork_deadline(state, op),
        Timer::Plan { op } => create::plan_deadline(state, op),
    }
}

fn journal_written(state: &mut State, id: OpId, attempt: u32, result: StepResult, fx: &mut Fx) {
    let Some(op) = state.ops.get_mut(&id) else { return };
    let Some(book) = op.book.as_mut() else { return };
    let Some((flying, entry)) = book.flying.take_if(|(flying, _)| *flying == attempt) else { return };
    let saved = result.is_ok();
    match result {
        Ok(()) => {
            book.ending = false;
            book.written = Some(entry);
        }
        Err(error) => {
            fx.warn(Warning::JournalNotWritten { op: id, attempt: flying, error });
            if book.written.is_none() {
                // Nothing of the operation is on disk yet, but the file may
                // be: take it back before letting the capture go.
                book.attempts += 1;
                book.removing = Some(book.attempts);
                rollback(op);
            } else if std::mem::take(&mut book.ending) {
                // Git did all of it, but the disk cannot say so: the receipts
                // stay, here and there, and only the entry goes. Left owed,
                // the next launch would ask Git again and be refused forever.
                book.attempts += 1;
                book.removing = Some(book.attempts);
            } else {
                op.owed = true;
            }
        }
    }
    teardown::resolution_written(op, id, saved, fx);
}

/// A failed first write: the operation becomes its own rollback.
fn rollback(op: &mut Op) {
    match &mut op.kind {
        Kind::Teardown(teardown) => teardown.phase = TearPhase::RollingBack,
        Kind::Create(create) => create.stage = CreateStage::RollingBack,
        Kind::MoveTeam(change) => change.roll_back(),
        Kind::Fork(fork) => fork.stage = ForkStage::RollingBack,
        Kind::RemoveUnheld(unheld) => unheld.rolling_back = true,
        Kind::ManageWorktree(job) => job.rolling_back = true,
        Kind::InspectProject(_) | Kind::CreateWorkspace | Kind::AddFolder | Kind::EditFolders { .. } | Kind::EditWorkspace | Kind::ChangeTeamTarget(_) | Kind::Seat(_) | Kind::Fresh(_) | Kind::Relocate(_) | Kind::Restore | Kind::Resume { .. } | Kind::Reconcile(_) | Kind::Start { .. } => {}
    }
}

fn rolling_back(op: &Op) -> bool {
    match &op.kind {
        Kind::Teardown(teardown) => teardown.phase == TearPhase::RollingBack,
        Kind::Create(create) => create.stage == CreateStage::RollingBack,
        Kind::MoveTeam(change) => change.rolling_back(),
        Kind::Fork(fork) => fork.stage == ForkStage::RollingBack,
        Kind::RemoveUnheld(unheld) => unheld.rolling_back,
        Kind::ManageWorktree(job) => job.rolling_back,
        Kind::InspectProject(_) | Kind::CreateWorkspace | Kind::AddFolder | Kind::EditFolders { .. } | Kind::EditWorkspace | Kind::ChangeTeamTarget(_) | Kind::Seat(_) | Kind::Fresh(_) | Kind::Relocate(_) | Kind::Restore | Kind::Resume { .. } | Kind::Reconcile(_) | Kind::Start { .. } => false,
    }
}

fn journal_removed(state: &mut State, id: OpId, attempt: u32, result: StepResult, fx: &mut Fx) {
    let Some(op) = state.ops.get_mut(&id) else { return };
    let Some(book) = op.book.as_mut() else { return };
    if book.removing != Some(attempt) {
        return;
    }
    book.removing = None;
    let spent = std::mem::take(&mut book.spent);
    let rolled_back = rolling_back(op);
    if let Some(status) = managed::job(op).and_then(|job| job.result) {
        let result = if result.is_err() { Ok(keepdeck_lifecycle_api::worktree::Status::Unknown) } else { status };
        answer_op(op, fx, Answer::Worktree { op: id, result });
    }
    match result {
        Ok(()) => {
            if rolled_back {
                answer_op(op, fx, Answer::refused(Refusal::JournalUnavailable));
            }
            state.ops.remove(&id);
            receipts::forget(state, &spent);
        }
        Err(error) => {
            fx.warn(Warning::JournalNotRemoved { op: id, error });
            if rolled_back {
                answer_op(op, fx, Answer::refused(Refusal::JournalStuck));
            }
            op.owed = true;
        }
    }
}

/// Let every operation go as far as the state allows, and each pane on its
/// way up take its next step, then keep each journal in step with its
/// operation.
fn settle(state: &mut State, fx: &mut Fx) -> bool {
    const ROUNDS: u32 = 64;
    for _ in 0..ROUNDS {
        let before = state.clone();
        let ids: Vec<OpId> = state.ops.keys().copied().collect();
        for id in ids {
            advance(state, id, fx);
        }
        start::reconcile(state);
        let saved = state.saved;
        for (&id, op) in state.ops.iter_mut() {
            sync_journal(id, op, saved);
        }
        if *state == before {
            return true;
        }
    }
    fx.warn(Warning::NotSettled { rounds: ROUNDS });
    false
}

fn advance(state: &mut State, id: OpId, fx: &mut Fx) {
    let Some(op) = state.ops.get(&id) else { return };
    if op.owed || op.book.as_ref().is_some_and(|book| book.removing.is_some()) || rolling_back(op) {
        return;
    }
    // Store why this ticket cannot be retried before freezing the
    // operation. A failed write leaves the original request on disk.
    if create::create_of(op).is_some_and(Create::uncertain) {
        if durable(id, op, state.saved) {
            state.ops.get_mut(&id).expect("the op").owed = true;
        }
        return;
    }
    match &op.kind {
        Kind::InspectProject(_) => {}
        Kind::CreateWorkspace | Kind::AddFolder | Kind::EditFolders { .. } => project::advance(state, id, fx),
        Kind::EditWorkspace => edit::advance(state, id, fx),
        Kind::ChangeTeamTarget(_) => create::advance_target(state, id, fx),
        Kind::MoveTeam(_) => create::advance_move(state, id, fx),
        Kind::Create(_) => create::advance_create(state, id, fx),
        Kind::Seat(_) => create::advance_seat(state, id, fx),
        Kind::Fork(_) => create::advance_fork(state, id, fx),
        Kind::Fresh(_) => start::advance_fresh(state, id, fx),
        Kind::Relocate(_) => create::advance_relocate(state, id, fx),
        Kind::Teardown(_) => teardown::advance(state, id, fx),
        Kind::Restore | Kind::Resume { .. } => create::advance_flag(state, id, fx),
        Kind::ManageWorktree(_) => managed::advance(state, id),
        Kind::RemoveUnheld(_) => teardown::advance_unheld(state, id, fx),
        Kind::Reconcile(_) => boot::advance_reconcile(state, id, fx),
        // A step ends with its command's answer: what it moved, its row took
        // when the answer came, and the facts confirm what it wrote. A
        // conversation cleared is the one write kept until the deck is saved:
        // carried on from disk, the old one would come back.
        Kind::Start { .. } => {
            let clears = op.sent.iter().any(Sent::clears_conversation);
            let over = if clears { op.all_settled(state.saved) } else { op.sent.iter().all(Sent::answered) };
            if over {
                finish(state, id);
            }
        }
    }
}

/// Start the next write when the entry an operation wants differs from what
/// is on disk and no write is on its way.
fn sync_journal(id: OpId, op: &mut Op, saved: Option<Revision>) {
    // Keep the original command list until the receipt is checked.
    if create::create_of(op).is_some_and(|create| create.stage == CreateStage::Verifying) {
        return;
    }
    let wanted = op.entry(id, saved);
    let Some(book) = op.book.as_mut() else { return };
    if book.flying.is_some() || book.removing.is_some() || op.owed {
        return;
    }
    if let Some(entry) = wanted {
        if book.written.as_ref() != Some(&entry) {
            book.attempts += 1;
            book.flying = Some((book.attempts, entry));
        }
    }
}

/// Whether the entry on disk covers what the operation needs before its next
/// step.
pub fn durable(id: OpId, op: &Op, saved: Option<Revision>) -> bool {
    match &op.book {
        None => true,
        Some(book) => book.flying.is_none() && book.written.is_some() && book.written == op.entry(id, saved),
    }
}

/// Finish an operation: take its entry off disk, or drop it at once. One
/// whose worktrees are gone first has that on disk: their receipts go before
/// the entry, and only the entry could then say why they are missing.
pub fn finish(state: &mut State, id: OpId) {
    let saved = state.saved;
    let Some(op) = state.ops.get_mut(&id) else { return };
    let Some(book) = op.book.as_ref().filter(|book| book.written.is_some() || book.flying.is_some()) else {
        state.ops.remove(&id);
        return;
    };
    if book.flying.is_some() || book.removing.is_some() {
        return;
    }
    let entry = op.entry(id, saved);
    let spent = entry.as_ref().map(receipts::spent).unwrap_or_default();
    let proven = spent.is_empty() || book.written == entry;
    let book = op.book.as_mut().expect("a journaled operation");
    if !proven {
        book.ending = true;
        return;
    }
    book.spent = Arc::new(spent);
    book.attempts += 1;
    book.removing = Some(book.attempts);
}

pub fn work(state: &State) -> Owed<Effect, Event> {
    let mut owed = Owed::nothing();
    for (&id, op) in &state.ops {
        if let Some(book) = &op.book {
            if let Some((attempt, entry)) = &book.flying {
                owed = owed.run(Effect::WriteJournal { op: id, attempt: *attempt, entry: Box::new(entry.clone()) });
            }
            if let Some(attempt) = book.removing {
                owed = owed.run(Effect::RemoveJournal { op: id, attempt, spent: Arc::clone(&book.spent) });
            }
        }
        if op.owed || rolling_back(op) {
            continue;
        }
        owed = rows::work(id, op, owed);
        owed = match &op.kind {
            Kind::Create(create) => create::work(state, id, op, create, owed),
            Kind::MoveTeam(change) => create::work_move(state, id, op, change, owed),
            Kind::Fork(fork) => create::work_fork(state, id, op, fork, owed),
            Kind::Teardown(teardown) => teardown::work(state, id, op, teardown, owed),
            Kind::ManageWorktree(job) => managed::work(id, job, owed),
            Kind::RemoveUnheld(unheld) => teardown::work_unheld(id, unheld, owed),
            Kind::Reconcile(reconcile) => boot::work(id, reconcile, owed),
            Kind::Seat(seat) => create::owe_plan_deadline(id, op, seat.plan_expired, owed),
            Kind::InspectProject(project) => owed.run(Effect::InspectProject { op: id, check: project.check.clone() }),
            Kind::CreateWorkspace | Kind::AddFolder | Kind::EditFolders { .. } | Kind::EditWorkspace | Kind::ChangeTeamTarget(_) | Kind::Fresh(_) | Kind::Relocate(_) | Kind::Restore | Kind::Resume { .. } | Kind::Start { .. } => owed,
        };
    }
    removals_only_once_loaded(state, launch::work(state, owed))
}

/// Removals — checkouts, branches, plantings, stores, a fork's scaffolding —
/// run only in a launch whose deck loaded for work. A quarantined deck is
/// not that deck: an operation restored from the journal, or begun now,
/// keeps its removal owed, and its entry with it, for a launch that reads
/// the deck whole. One gate, here where work is published, for every kind.
fn removals_only_once_loaded(state: &State, owed: Owed<Effect, Event>) -> Owed<Effect, Event> {
    if state.boot.cleans() {
        return owed;
    }
    owed.into_iter().fold(Owed::nothing(), |kept, work| match work {
        Owe::Run(Effect::Clean { .. }) => kept,
        Owe::Run(effect) => kept.run(effect),
        Owe::After(delay, event) => kept.after(delay, event),
    })
}

#[cfg(test)]
mod tests;
