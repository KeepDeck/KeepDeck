//! Bringing panes up. The page hands the machine its facts about each pane —
//! its marker, its slot, the folder it would run in — as whole numbered sets;
//! the machine keeps a row only for a pane owed a start, with a step out, or
//! with a write still to see in the facts: its attempt, what it is owed, its
//! one step. Everything else is read again on each pass, by one rule,
//! [`decide`].
//!
//! Until the page's first set of facts — its handshake brings it — all of
//! this is off.

mod fresh;
pub(super) use fresh::{advance_fresh, begin_fresh};

use super::snapshot::{PanePhase, Reading, TeamPhase, WorkspacePhase};
use super::create::{self, ForkStage};
use super::{launch, Fx, Kind, LaunchOwner, LeaseAsk, Op, Permit, Sent, State};
use crate::domain::command::{Cmd, MeasureResult, Outcome, Pass, PlanMode, PlanResult, ProbeResult, RegistryResult, Revision, StartResult, StartTarget, WakeEdit};
use crate::domain::dir::Dir;
use crate::domain::ids::{AskId, AttemptId, CommandId, OpId, PaneId, PermitId, TeamId, WorkspaceId};
use crate::domain::model::{Answer, ExitAction, ExitReport, Minted, Refusal, RestartMode, RunId, SessionKey, StartIdle, WakeFrom, WakeOrigin};
use crate::domain::world::TeamAt;
use keepdeck_lifecycle_api::{ModelChoice, SessionId};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use ts_rs::TS;

/// One whole set of the page's facts about its panes. Numbered: a set no
/// newer than the last one taken changes nothing.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub struct StartFacts {
    pub seq: u32,
    /// The deck's revision the set was read at.
    pub deck_rev: Revision,
    /// The workspace on screen.
    pub active: Option<WorkspaceId>,
    /// The agents' catalog is read: an agent missing from it is unavailable.
    pub catalog_ready: bool,
    /// What a plan's build needs of the app is there.
    pub context_ready: bool,
    /// Includes workspaces with no panes. A missing entry cannot identify
    /// an open workspace, even if its directory is known.
    #[serde(default)]
    pub workspaces: BTreeMap<WorkspaceId, StartWorkspace>,
    pub panes: BTreeMap<PaneId, StartPane>,
}

/// Identity of one assignment of a workspace to its root. Kept only for
/// this page lifetime, including when two moves are sent as one update.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub struct StartWorkspace {
    // Older pages reported only active workspaces with a single root.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub folder_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub archived: Option<bool>,
    pub instance: String,
    pub cwd: String,
    // First folder assignment across archive and restore. Older pages
    // only reported assigned_at, which also changes with visibility.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub folder_assigned_at: Option<Revision>,
    pub assigned_at: Revision,
    #[serde(default)]
    pub teams: BTreeMap<TeamId, StartDirectory>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub struct StartDirectory {
    /// Only a Main target follows a verified move of this folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub folder_id: Option<String>,
    pub cwd: String,
    pub assigned_at: Revision,
    /// The saved binding as a whole. Older pages reported Main alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub target: Option<crate::domain::command::TeamBinding>,
}

/// One pane, as the page has it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub struct StartPane {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub assignment_uuid: Option<String>,
    pub workspace: WorkspaceId,
    /// Which instance of its workspace the page holds: one closed and made
    /// again is another.
    pub instance: String,
    pub team: TeamId,
    pub agent: String,
    /// Its agent is in the catalog.
    pub available: bool,
    pub supports_resume: bool,
    pub remote: bool,
    /// The folder it runs in; none while the page cannot say.
    pub cwd: Option<Dir>,
    pub idle: StartIdle,
    /// The conversation it would come back to.
    pub conversation: Option<SessionKey>,
    /// The deck binds it to a conversation — a remote pane too, whose
    /// binding no resume takes and none of its starts makes.
    #[serde(default)]
    pub bound: bool,
    /// The model it was made with, for a conversation it begins here.
    #[serde(default)]
    pub choice: Option<ModelChoice>,
    /// Moves with whatever its plan is built from.
    pub input: u32,
    /// Moves with whatever its first size is measured from.
    pub size_epoch: u32,
    /// The command whose plan for it the page holds ready.
    pub plan: Option<CommandId>,
    pub slot: Slot,
}

/// The pane's process, as the page holds it: none, or the one handed to the
/// terminal by the command `open`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub enum Slot {
    Empty,
    /// Handed over, no session yet.
    Starting { open: CommandId },
    Live { open: CommandId, session: SessionId },
    Exited { open: CommandId, session: Option<SessionId> },
    Failed { open: CommandId },
}

impl Slot {
    /// The launch the slot holds, by the command that opened it.
    pub(super) fn open(&self) -> Option<CommandId> {
        match self {
            Slot::Empty => None,
            Slot::Starting { open } | Slot::Live { open, .. } | Slot::Exited { open, .. } | Slot::Failed { open } => Some(*open),
        }
    }
}

/// What the machine keeps of bringing panes up.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Starts {
    /// The last set taken; none when the handshake brought none.
    pub facts: Option<StartFacts>,
    pub rows: BTreeMap<PaneId, StartRow>,
}

/// One pane on its way up.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StartRow {
    pub run: RunId,
    pub debt: Option<Debt>,
    /// The pane as its last step named it: one that is not that pane any
    /// more — another instance, other inputs — is another start.
    pub target: Option<StartTarget>,
    /// The step out, by its operation: one at a time.
    pub step: Option<OpId>,
    /// The number of the facts the last step was decided on.
    pub asked_at: u32,
    /// A change of the marker the deck took and the facts do not show yet.
    pub pending_edit: Option<WakeEdit>,
    /// The deck's revision that has this row's last write — a seat, a change
    /// of the marker: facts read before it say nothing of the pane yet.
    pub need_rev: Option<Revision>,
    /// A step refused on the facts of its time: nothing is asked again before
    /// a set numbered this or later.
    pub wait_seq: Option<u32>,
    /// How far preparing it has come.
    pub stage: Stage,
    /// The exits of its launches taken, and what was made of each: the
    /// same exit said again is answered the same. A few at most: each one
    /// taken up is replaced once or twice, and a new row starts anew.
    #[serde(default)]
    pub exits: Vec<Exit>,
}

/// An exit of a pane's launch as taken — its attempt and its open — and
/// what was made of it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Exit {
    pub workspace: WorkspaceId,
    pub run: RunId,
    pub open: CommandId,
    pub action: ExitAction,
}

/// Why a pane is owed a start where it would wait otherwise: off screen, a
/// pane comes up only for one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Debt {
    /// An operation seated it: a new member, or one brought back.
    Seated,
    /// The person asked for it by name.
    Manual,
    /// An explicit Start taking over a finished slot, pinned to its chosen plan.
    StartAgain,
    /// The person asked it up anew, `mode`'s way, by `by`: the restart
    /// that stopped it to bring it back, or a start fresh that moved it.
    Restart {
        by: OpId,
        mode: RestartMode,
        /// Only a named restart must keep the original input. Changing
        /// seats or relocating a pane intentionally replaces the input.
        #[serde(default)]
        pinned: bool,
    },
    /// One retry of the same conversation after a silent exit.
    Recovery { previous: CommandId },
}

/// How far a pane's start has come — what its last step found or made.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Stage {
    /// Nothing found or made yet.
    #[default]
    Check,
    /// Its plan is another operation's to make — a fork's, a continued
    /// conversation's — kept under that operation's command `plan`.
    AwaitPlan { plan: CommandId, mode: PlanMode },
    /// Its folder was looked at.
    ProbeDone { result: ProbeResult },
    /// Build this specific plan, preserving the requested conversation.
    Build { mode: PlanMode },
    /// Its plan was asked for in `mode`, by the build `by`, and answered.
    Prepared {
        mode: PlanMode,
        result: PlanResult,
        #[serde(default)]
        by: Option<CommandId>,
    },
    /// Its plan is ready under `plan`, and the facts say so.
    Built { plan: CommandId, mode: PlanMode },
    /// Its first size is known as of its size inputs numbered `epoch`: it
    /// may be let in.
    Sized { plan: CommandId, mode: PlanMode, epoch: u32 },
    /// Its first size was not known as of its size inputs numbered `epoch`:
    /// not asked again before they move.
    WaitSize { plan: CommandId, mode: PlanMode, epoch: u32 },
    /// Let in under `permit`: measured again, for the size it opens at.
    Leased { plan: CommandId, mode: PlanMode, permit: PermitId },
    /// Measured again under `permit`: it opens at `cols` × `rows` while its
    /// size inputs stay at `epoch`.
    Measured { plan: CommandId, mode: PlanMode, permit: PermitId, cols: u16, rows: u16, epoch: u32 },
    /// Its launch is being handed to the terminal, to be admitted under
    /// `permit` — none once that is taken back; `handed` once the page has
    /// it.
    Opening { launch: Launch, permit: Option<PermitId>, handed: bool },
    /// Its launch is admitted, as `attempt`: the sessions follow it now.
    Started { launch: Launch, attempt: AttemptId },
    /// Its launch ended without a word of its own: the agent's registry is
    /// asked whether its conversation is in use elsewhere — for the pane as
    /// its inputs were then, `input`.
    Registry { launch: Launch, input: u32 },
    /// Its launch `previous`, back to the conversation `source`, is replaced
    /// by a plan made `next`'s way — for the pane as its inputs were then,
    /// `input`: the old plan retired, then its slot let go of, each once its
    /// owner took it.
    Releasing { previous: CommandId, source: Option<SessionKey>, input: u32, next: PlanMode, retired: bool, released: bool },
    /// Down until something moves it: a person's ask, a change of its inputs.
    Held { cause: Hold },
}

/// A launch handed to the terminal: by the command `open`, from the plan
/// `plan` made `mode`'s way, at the size measured for the pane's size
/// inputs numbered `epoch`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Launch {
    pub open: CommandId,
    pub plan: CommandId,
    pub mode: PlanMode,
    pub epoch: u32,
}

/// What failed of a wake asked for: what its card says.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub enum WakeFailure {
    /// Its resume plan could not be made. A hold kept before the failure
    /// was named reads as this — all it said then.
    #[default]
    Plan,
    /// Its folder could not be looked at.
    Folder,
    /// Its folder is gone.
    FolderGone,
}

/// What holds a pane down past its start.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Hold {
    /// The folder it wakes in is gone.
    MissingDir { dir: Dir },
    /// Its wake by request failed, as `failed` says: it is not brought up
    /// any other way.
    WakeFailed {
        #[serde(default)]
        failed: WakeFailure,
    },
    /// Its wake failed, as `failed` says, and it could not be put back down
    /// as it was.
    PutBackRefused {
        #[serde(default)]
        failed: WakeFailure,
    },
    /// Its plan could not be made by the build `by`; the person may ask
    /// again, naming that build.
    PlanFailed {
        mode: PlanMode,
        #[serde(default)]
        by: Option<CommandId>,
    },
    /// The plan it was given — its fork's, or a conversation chosen by name
    /// — is not the pane's any more, and nothing here makes it again: only
    /// a new choice of the person's brings it up.
    Choose { mode: PlanMode },
    /// Its launch ended, and its conversation may be in use elsewhere, as
    /// the registry says: the person chooses. `dismissed`: they closed the
    /// offer — the pane stays down, and its choice is no longer shown.
    Occupied {
        registry: RegistryResult,
        #[serde(default)]
        dismissed: bool,
    },
    /// Its launch was refused before the terminal had it: not opened again
    /// by itself.
    OpenFailed,
}

/// Why a pane is not starting now, first cause first. The same order for
/// what the machine does and for what the page is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub enum Cause {
    /// The handshake brought no facts.
    Disabled,
    Barrier,
    SessionsDown,
    /// The facts have not caught up: with the world, or with a write.
    Facts,
    Archived,
    Leaving,
    Stopping,
    Suspending,
    Suspended,
    Restarting,
    Restoring,
    Creating,
    ProvisionFailed,
    /// The workspace on screen is not the machine's yet.
    Active,
    Context,
    Catalog,
    Gone,
    /// Its team has no folder, or the page places it elsewhere — or a move
    /// asked for it is not answered yet.
    Placement,
    /// A fork still carries its conversation over.
    ForkPending,
    /// The fork it was made for is being taken back.
    ForkUndo,
    /// The plan another operation made for it is not in the facts yet.
    PreparedPlan,
    AgentUnavailable,
    Parked,
    MissingDir,
    WakeFailed,
    PutBackRefused,
    /// Off screen, owed nothing.
    Inactive,
    Starting,
    Running,
    Exited,
    Failed,
    /// A session of it is still alive, or a launch of it admitted.
    Busy,
    InFlight,
    /// Its plan could not be made: the person may ask for it again.
    PlanFailed,
    /// The plan it was given is not the pane's any more, and nothing here
    /// makes it again: the person chooses anew.
    Choose,
    /// Its conversation may be in use elsewhere: the person chooses.
    Occupied,
    /// Its first size is not known yet.
    Size,
    /// Its launch may not go to its target now.
    Lease,
    Ready,
}

/// The one thing to do for a pane now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NextStart {
    Wait,
    /// What was asked or made for the pane is for one that has changed since:
    /// taken back, the start begun again.
    Cancel,
    /// The fork that seated the pane is taken back: what its seat owed the
    /// pane, and anything begun for it, are dropped.
    Drop,
    SetWake(WakeEdit),
    /// Suspended again, as it was before the wake that failed.
    PutBack,
    /// A named Fresh restart after the team changed directories.
    BeginFresh,
    ProbeDir,
    Prepare(PlanMode),
    /// Its first size: before its permit, or under it.
    Measure(Pass),
    /// Let in: a permit for its launch, taken here — no command.
    Lease,
    /// Its launch handed to the terminal.
    Open,
    /// The agent's registry asked about the conversation its launch came
    /// back to.
    ReadRegistry,
    /// Its replaced launch's plan ended, then its slot let go of.
    Retire,
    Release,
    /// No command: what the last step found moves the start on, to `Stage`.
    Move(Stage),
}

impl NextStart {
    /// It is a command to send.
    fn sends(&self) -> bool {
        matches!(
            self,
            NextStart::SetWake(_)
                | NextStart::ProbeDir
                | NextStart::Prepare(_)
                | NextStart::Measure(_)
                | NextStart::Open
                | NextStart::ReadRegistry
                | NextStart::Retire
                | NextStart::Release
        )
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Decision {
    pub cause: Cause,
    pub next: NextStart,
}

fn wait(cause: Cause) -> Decision {
    Decision { cause, next: NextStart::Wait }
}

fn then(cause: Cause, next: NextStart) -> Decision {
    Decision { cause, next }
}

impl StartRow {
    fn new(run: RunId, debt: Option<Debt>) -> StartRow {
        StartRow { run, debt, target: None, step: None, asked_at: 0, pending_edit: None, need_rev: None, wait_seq: None, stage: Stage::Check, exits: Vec::new() }
    }

    /// The facts are behind this row: a write it made, or a refusal it met.
    fn ahead_of(&self, facts: &StartFacts, pane: PaneId) -> bool {
        !self.written(facts, pane) || self.wait_seq.is_some_and(|seq| facts.seq < seq)
    }

    /// The facts have caught up with its last write: read at or past the
    /// revision that has it, and — a change of the marker the deck named no
    /// revision for — showing it. Past that revision, a marker that reads
    /// otherwise was changed again since: the facts stand.
    fn written(&self, facts: &StartFacts, pane: PaneId) -> bool {
        match (self.need_rev, self.pending_edit) {
            (Some(revision), _) => facts.deck_rev >= revision,
            (None, Some(edit)) => facts.panes.get(&pane).is_some_and(|fact| shows(fact, edit)),
            (None, None) => true,
        }
    }

    /// Nothing left: owed nothing, nothing out, nothing to see, nothing found.
    fn spent(&self) -> bool {
        self.debt.is_none() && self.step.is_none() && self.pending_edit.is_none() && self.wait_seq.is_none() && self.stage == Stage::Check
    }

    /// The step out, or else the attempt: what an ask joining it is told.
    fn joined(&self) -> OpId {
        self.step.unwrap_or(self.run.0)
    }
}

/// The pane reads as `edit` left it.
fn shows(fact: &StartPane, edit: WakeEdit) -> bool {
    match edit {
        WakeEdit::BeginManual => matches!(fact.idle, StartIdle::Waking { origin: WakeOrigin::Manual, .. }),
        WakeEdit::Park | WakeEdit::FailWake => fact.idle == StartIdle::Parked,
        WakeEdit::ClearIdle => fact.idle == StartIdle::Ready,
        WakeEdit::ClearConversation => !bound(fact),
    }
}

/// The deck still binds the pane to a conversation, which a fresh start
/// lets go of first.
fn bound(fact: &StartPane) -> bool {
    fact.conversation.is_some() || fact.bound
}

/// Where a pane stands on its way up, and the one thing to do for it now —
/// read from the facts, the world and its row alone, so the same state
/// always says the same.
pub fn decide(state: &State, pane: PaneId) -> Decision {
    judge(&Reading::live(state), pane, state.starts.rows.get(&pane))
}

/// [`decide`] for the pane as `row` would leave it.
fn judge(read: &Reading, pane: PaneId, row: Option<&StartRow>) -> Decision {
    let state = read.state;
    let Some(facts) = &state.starts.facts else { return wait(Cause::Disabled) };
    if !state.open() {
        return wait(Cause::Barrier);
    }
    if state.usage.holds_pane(&pane) {
        return wait(Cause::Placement);
    }
    // A replacement may already show up on the page before its save.
    // Keep Missing until that one write settles, including a same-cwd wake.
    if state.ops.values().any(|op| matches!(&op.kind, Kind::Fresh(change) if change.target.pane == pane)) {
        return wait(Cause::InFlight);
    }
    // Nothing is let in while the sessions are gone: a launch not handed
    // over yet gives its permit back, its open left out as it was.
    if state.sessions_down || super::launch::unconfirmed(state, pane) {
        return match row.map(|row| &row.stage) {
            Some(Stage::Opening { launch, permit: Some(_), handed: false }) => {
                then(Cause::SessionsDown, NextStart::Move(Stage::Opening { launch: launch.clone(), permit: None, handed: false }))
            }
            _ => wait(Cause::SessionsDown),
        };
    }
    let world = state.world.panes.get(&pane);
    let fact = facts.panes.get(&pane);
    // One side has the pane and the other not yet, and it is not gone: an
    // insertion the facts have not shown, or one the world has not taken.
    let unseen = world.is_some() != fact.is_some() && !gone(state, facts, pane);
    if unseen || row.is_some_and(|row| row.ahead_of(facts, pane)) {
        if let Some(Stage::Opening { launch, permit: Some(_), handed }) = row.map(|row| &row.stage) {
            return then(Cause::Facts, NextStart::Move(Stage::Opening { launch: launch.clone(), permit: None, handed: *handed }));
        }
        return wait(Cause::Facts);
    }
    if let Some(decision) = row.and_then(|row| launching(read, pane, row, fact).or_else(|| unheld(state, pane, row, fact))) {
        return decision;
    }
    if let (Some(row), Some(fact)) = (row, fact) {
        if matches!(row.debt, Some(Debt::StartAgain | Debt::Restart { pinned: true, .. })) && !matches!(row.stage, Stage::Held { .. })
            && mode_of(&row.stage).is_some_and(|mode| !fits(mode, fact) || matches!(mode, PlanMode::Fresh { .. }) && bound(fact)
                    || matches!(row.debt, Some(Debt::Restart { mode: RestartMode::Resume, .. })) && !fact.supports_resume) {
            return then(Cause::Facts, NextStart::Cancel);
        }
    }
    // Whatever else holds it, what was asked or made for a pane that is not
    // that pane any more counts no more. A hold stands for the same instance
    // until the person acts, whatever its inputs do.
    if let (Some(row), Some(fact)) = (row, fact) {
        if let Some(target) = &row.target {
            let held = matches!(row.stage, Stage::Held { .. });
            if target.workspace != fact.workspace || target.instance != fact.instance || (!held && target.input != fact.input) {
                return then(Cause::Facts, NextStart::Cancel);
            }
        }
    }
    // What the lifecycle does to it comes first, whatever else it waits on.
    if let Some(cause) = held_down(read, pane) {
        return wait(cause);
    }
    if !facts.active.as_ref().is_some_and(|active| state.world.workspaces.contains_key(active)) {
        return wait(Cause::Active);
    }
    if !facts.context_ready {
        return wait(Cause::Context);
    }
    if !facts.catalog_ready {
        return wait(Cause::Catalog);
    }
    let (Some(_), Some(fact)) = (world, fact) else { return wait(Cause::Gone) };
    let Some(cwd) = placed_in(state, pane, fact) else { return wait(Cause::Placement) };
    if let Some(decision) = continued(state, pane, row, fact) {
        return decision;
    }
    if !fact.available {
        return wait(Cause::AgentUnavailable);
    }
    let debt = row.and_then(|row| row.debt);
    let person = matches!(debt, Some(Debt::Manual | Debt::StartAgain | Debt::Restart { .. }));
    // An old page can still report an automatic restore. Without a launch
    // owed by an operation, turn that marker into an ordinary stopped pane.
    // An explicit wake or restart takes precedence.
    let edit = match &fact.idle {
        StartIdle::Parked if person => Some((Cause::Parked, WakeEdit::BeginManual)),
        StartIdle::Waking { origin: WakeOrigin::Restore, .. } if person => Some((Cause::Ready, WakeEdit::BeginManual)),
        StartIdle::Parked => return wait(Cause::Parked),
        StartIdle::Suspended { .. } => return wait(Cause::Suspended),
        StartIdle::Waking { origin: WakeOrigin::Restore, .. }
            if fact.slot == Slot::Empty && debt.is_none() && row.is_none_or(|r| r.stage == Stage::Check) =>
        {
            Some((Cause::Parked, WakeEdit::Park))
        }
        StartIdle::Ready | StartIdle::Waking { .. } => None,
    };
    let in_flight = row.is_some_and(|row| row.step.is_some());
    if let Some((cause, edit)) = edit {
        return if in_flight { wait(Cause::InFlight) } else { then(cause, NextStart::SetWake(edit)) };
    }
    if inactive(facts, row, fact) {
        return wait(Cause::Inactive);
    }
    if let Some(cause) = row.and_then(|row| for_the_person(row, fact)) {
        return wait(cause);
    }
    if let Some(cause) = shown(state, pane, fact) {
        return wait(cause);
    }
    if launch::pane_busy(state, &LaunchOwner::Pane { pane }) {
        return wait(Cause::Busy);
    }
    if in_flight {
        return wait(Cause::InFlight);
    }
    prepare(read, pane, row, fact, cwd)
}

/// What the page is shown of bringing its panes up, as of the set of facts
/// `seq`: an entry for each pane the machine knows of, none for one gone.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub struct StartProjection {
    /// The page that supplied the acknowledged set of facts.
    #[serde(default)]
    #[ts(type = "number")]
    pub page: u64,
    pub seq: u32,
    pub teams: BTreeMap<TeamId, super::teams::TeamControls>,
    /// Teams with a member confirmed running in this snapshot, including
    /// workspaces off screen. Activity and previous turns have no say.
    pub running_teams: BTreeMap<TeamId, Vec<PaneId>>,
    pub panes: BTreeMap<PaneId, StartView>,
}

/// One pane's start, read from the decision that moves it — the words for
/// it are presentation's.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub struct StartView {
    /// Its attempt: what a retry of its plan names.
    pub run: Option<RunId>,
    pub status: AgentLifecycle,
    /// Why it is not starting now.
    pub cause: Cause,
    pub actions: PaneActions,
    /// The folder it would wake in, gone.
    pub missing_dir: Option<Dir>,
    /// The build whose failure a retry of its plan names, while that retry
    /// is offered.
    pub failed_build: Option<CommandId>,
    /// What failed of its wake by request — the attempt `run` names. Said
    /// until it is asked for again, whatever holds it down now: put back
    /// down, it reads as down as it was.
    pub wake_failed: Option<WakeFailure>,
    /// What the registry said of the conversation it is held down for.
    pub occupied: Option<RegistryResult>,
    /// The permit its launch is let in under, before the page has it.
    pub permit: Option<PermitId>,
}

/// Identity seen by a restart caller. Capture compares this with the latest
/// slot and start inputs before relinquishing the old process.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub struct RestartTarget {
    pub instance: String,
    pub run: RunId,
    pub input: u32,
    pub slot: Slot,
    pub conversation: Option<SessionKey>,
    pub can_resume: bool,
}

/// Process intents the machine would take now. Each is checked again
/// against current facts when it arrives.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub struct PaneActions {
    pub can_wake: bool,
    pub restart: Option<RestartTarget>,
    pub can_stop: bool,
    pub suspend_block: Option<SuspendBlock>,
}

/// The reason a pane cannot take Suspend, shared by single and team actions.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "kebab-case")]
#[ts(export, export_to = "lifecycle/")]
pub enum SuspendBlock {
    Stopped,
    Remote,
    Provisioning,
    InFlight,
    Busy,
}

/// The one current status of a pane. Derived from the operation, start
/// and host evidence on each read. A removed pane has no entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "kebab-case")]
#[ts(export, export_to = "lifecycle/")]
pub enum AgentLifecycle {
    Running,
    Starting,
    Restarting,
    /// Stopped until explicitly requested.
    Stopped,
    Suspended,
    /// Its team's folder could not be made.
    ProvisioningFailed,
    /// No installed plugin provides its agent.
    AgentUnavailable,
    /// The folder it runs in is gone.
    WorktreeMissing,
    /// Its workspace is not on screen, and nothing runs or is owed there.
    WorkspaceClosed,
    WorkspaceArchived,
    /// The session watcher is gone. There is no confirmed process status.
    Unconfirmed,
    /// Its process ended.
    Exited,
    /// Its launch, or the plan for it, failed.
    FailedToStart,
    /// The lifecycle is taking it down.
    Closing,
    Stopping,
    Suspending,
}

/// The page's view of every pane the machine knows of, read from the same
/// decision that moves each: none before the first set of facts.
pub(super) fn projection(read: &Reading) -> Option<StartProjection> {
    let state = read.state;
    let facts = state.starts.facts.as_ref()?;
    let known: BTreeSet<PaneId> = state.world.panes.keys().chain(facts.panes.keys()).copied().collect();
    let mut running_teams = BTreeMap::<TeamId, Vec<PaneId>>::new();
    let panes = known.into_iter().filter_map(|pane| {
        let view = pane_view(read, facts, pane)?;
        if view.status == AgentLifecycle::Running {
            if let Some(owner) = state.world.panes.get(&pane) {
                running_teams.entry(owner.team.clone()).or_default().push(pane);
            }
        }
        Some((pane, view))
    }).collect();
    let teams = super::teams::controls(read, facts, &panes);
    Some(StartProjection { page: state.facts_page, seq: facts.seq, teams, running_teams, panes })
}

pub(super) fn pane_view(read: &Reading, facts: &StartFacts, pane: PaneId) -> Option<StartView> {
    let state = read.state;
    if gone(state, facts, pane) {
        return None;
    }
    let cause = judge(read, pane, state.starts.rows.get(&pane)).cause;
    let status = status(read, pane, cause)?;
    let row = state.starts.rows.get(&pane);
    let held = row.and_then(|row| match &row.stage {
        Stage::Held { cause } => Some(cause),
        _ => None,
    });
    Some(StartView {
        run: row.map(|row| row.run),
        status,
        cause,
        actions: super::capture::pane_actions(read, pane, status),
        missing_dir: match held {
            Some(Hold::MissingDir { dir }) => Some(dir.clone()),
            _ => None,
        },
        failed_build: match held {
            Some(Hold::PlanFailed { by, .. }) if cause == Cause::PlanFailed => *by,
            _ => None,
        },
        wake_failed: match held {
            Some(Hold::WakeFailed { failed } | Hold::PutBackRefused { failed }) => Some(*failed),
            _ => None,
        },
        occupied: match held {
            Some(Hold::Occupied { registry, dismissed: false }) => Some(*registry),
            _ => None,
        },
        permit: row.and_then(|row| permit_of(&row.stage)),
    })
}

pub(super) fn current_status(read: &Reading, pane: PaneId) -> Option<AgentLifecycle> {
    status(read, pane, judge(read, pane, read.state.starts.rows.get(&pane)).cause)
}

/// Whether the pane's agent can be reached: what the lifecycle does to it
/// first — an archive known shows even over a process still running — then
/// what holds its agent itself down — gone from the catalog, its folder
/// gone, put down or suspended — then what its slot holds, then why it is
/// not starting. None once it is gone.
fn status(read: &Reading, pane: PaneId, cause: Cause) -> Option<AgentLifecycle> {
    let state = read.state;
    if cause == Cause::Gone {
        return None;
    }
    // The operation retains its goal, but an unknown exit takes
    // precedence over its progress until the host supplies evidence.
    if super::launch::unconfirmed(state, pane) {
        return Some(AgentLifecycle::Unconfirmed);
    }
    // A Wake is in progress from acceptance, even before the deck
    // clears its previous idle marker. A second Wake joins that operation.
    let waking = || super::capture::joined(state, pane).is_some();
    if state.sessions_down && waking() {
        return Some(AgentLifecycle::Unconfirmed);
    }
    if let Some(held) = held_down(read, pane) {
        // Explicit Fresh on an exit card releases only a finished slot.
        if held == Cause::Restarting && state.ops.values().filter_map(|op| op.teardown()).any(|op| {
            op.panes.contains(&pane) && op.restart_target.as_ref().is_some_and(|target| !matches!(target.slot, Slot::Live { .. }))
        }) {
            return Some(AgentLifecycle::Starting);
        }
        if held == Cause::Suspended && waking() {
            return Some(AgentLifecycle::Starting);
        }
        return status_for(held);
    }
    if state.starts.rows.get(&pane).is_some_and(|row| matches!(row.stage, Stage::Releasing { .. })) {
        return Some(AgentLifecycle::Starting);
    }
    let facts = state.starts.facts.as_ref()?;
    let fact = facts.panes.get(&pane);
    let missing = state.starts.rows.get(&pane).is_some_and(|row| matches!(row.stage, Stage::Held { cause: Hold::MissingDir { .. } }));
    if let Some(fact) = fact {
        if facts.catalog_ready && !fact.available {
            return Some(AgentLifecycle::AgentUnavailable);
        }
        if missing {
            return Some(AgentLifecycle::WorktreeMissing);
        }
        match fact.idle {
            StartIdle::Parked | StartIdle::Suspended { .. } if waking() => return Some(AgentLifecycle::Starting),
            StartIdle::Parked => return Some(AgentLifecycle::Stopped),
            StartIdle::Suspended { .. } => return Some(AgentLifecycle::Suspended),
            StartIdle::Ready | StartIdle::Waking { .. } => {}
        }
    }
    // A cold-read hold cannot make progress in this launch. Advertising a
    // start in flight would also keep the rest of the team waiting for it.
    if state.usage.holds_pane(&pane) && fact.is_some_and(|fact| fact.slot == Slot::Empty) {
        return Some(AgentLifecycle::Stopped);
    }
    status_for(fact.and_then(|fact| shown(state, pane, fact)).unwrap_or(cause))
}

/// A live terminal can be replaced. On the exit card only an explicit
/// new conversation needs this path. Ordinary Start uses Wake.
pub(super) fn restart_target(state: &State, pane: PaneId, status: AgentLifecycle) -> Option<RestartTarget> {
    let facts = state.starts.facts.as_ref()?;
    let fact = facts.panes.get(&pane)?;
    let row = state.starts.rows.get(&pane)?;
    if state.sessions_down || launch::unconfirmed(state, pane) || !facts.catalog_ready || !facts.context_ready || !fact.available || fact.remote
        || fact.idle != StartIdle::Ready || placed_in(state, pane, fact).is_none() || row.step.is_some()
        || row.target.as_ref().is_none_or(|t| t.instance != fact.instance || t.workspace != fact.workspace)
        || state.attempts.values().any(|a| a.owner.pane() == Some(pane)) {
        return None;
    }
    let live = match (&row.stage, &fact.slot, status) {
        (Stage::Started { launch, .. }, Slot::Live { open, .. }, AgentLifecycle::Running) if launch.open == *open => true,
        (Stage::Started { launch, .. }, Slot::Exited { open, .. } | Slot::Failed { open }, AgentLifecycle::Exited | AgentLifecycle::FailedToStart)
            if launch.open == *open => false,
        (Stage::Held { cause: Hold::Occupied { dismissed: true, .. } | Hold::OpenFailed | Hold::Choose { .. } | Hold::PlanFailed { .. } },
            Slot::Empty | Slot::Exited { .. } | Slot::Failed { .. }, AgentLifecycle::Exited | AgentLifecycle::FailedToStart) => false,
        _ => return None,
    };
    if let Slot::Live { session, .. } = fact.slot {
        if shown(state, pane, fact) != Some(Cause::Running) || !launch::sessions_match(state, pane, Some(session)) {
            return None;
        }
    } else if launch::pane_busy(state, &launch_owner(pane, fact)) {
        return None;
    }
    Some(RestartTarget {
        instance: fact.instance.clone(),
        run: row.run,
        input: fact.input,
        slot: fact.slot.clone(),
        conversation: fact.conversation.clone(),
        can_resume: live && fact.supports_resume && fact.conversation.as_ref().is_some_and(|key| key.agent == fact.agent && !key.session.is_empty()),
    })
}

/// The teardown itself now owns the pane, so the public status already
/// says Restarting. Recheck the underlying launch before touching it.
pub(super) fn restart_stands(state: &State, pane: PaneId, expected: &RestartTarget) -> bool {
    let status = match expected.slot {
        Slot::Live { .. } => AgentLifecycle::Running,
        Slot::Exited { .. } => AgentLifecycle::Exited,
        _ => AgentLifecycle::FailedToStart,
    };
    restart_target(state, pane, status).as_ref() == Some(expected)
}

/// The status implied by the decision in the absence of stronger evidence.
fn status_for(cause: Cause) -> Option<AgentLifecycle> {
    match cause {
        Cause::Gone => None,
        Cause::Archived => Some(AgentLifecycle::WorkspaceArchived),
        Cause::Leaving => Some(AgentLifecycle::Closing),
        Cause::Stopping => Some(AgentLifecycle::Stopping),
        Cause::Suspending => Some(AgentLifecycle::Suspending),
        Cause::Suspended => Some(AgentLifecycle::Suspended),
        Cause::ProvisionFailed => Some(AgentLifecycle::ProvisioningFailed),
        Cause::AgentUnavailable => Some(AgentLifecycle::AgentUnavailable),
        Cause::Parked => Some(AgentLifecycle::Stopped),
        Cause::MissingDir => Some(AgentLifecycle::WorktreeMissing),
        // Owed nothing off screen: see `inactive`.
        Cause::Inactive => Some(AgentLifecycle::WorkspaceClosed),
        Cause::Exited | Cause::Occupied => Some(AgentLifecycle::Exited),
        Cause::Failed | Cause::WakeFailed | Cause::PutBackRefused | Cause::PlanFailed | Cause::Choose => Some(AgentLifecycle::FailedToStart),
        Cause::Running => Some(AgentLifecycle::Running),
        Cause::Restarting => Some(AgentLifecycle::Restarting),
        Cause::SessionsDown => Some(AgentLifecycle::Unconfirmed),
        // Not known yet, or on its way up by itself.
        Cause::Disabled
        | Cause::Barrier
        | Cause::Facts
        | Cause::Active
        | Cause::Context
        | Cause::Catalog
        | Cause::Restoring
        | Cause::Creating
        | Cause::Placement
        | Cause::ForkPending
        | Cause::ForkUndo
        | Cause::PreparedPlan
        | Cause::Starting
        | Cause::Busy
        | Cause::InFlight
        | Cause::Size
        | Cause::Lease
        | Cause::Ready => Some(AgentLifecycle::Starting),
    }
}

/// What the lifecycle is doing to the pane, its team or its workspace that
/// holds any start of it, first cause first.
fn held_down(read: &Reading, pane: PaneId) -> Option<Cause> {
    let state = read.state;
    let world = state.world.panes.get(&pane)?;
    let workspace = read.workspace_phase(&world.workspace);
    match workspace {
        Some(WorkspacePhase::Archiving | WorkspacePhase::Archived) => return Some(Cause::Archived),
        Some(WorkspacePhase::Closing) => return Some(Cause::Leaving),
        Some(WorkspacePhase::Live | WorkspacePhase::Restoring) | None => {}
    }
    match read.pane_phase(&pane) {
        Some(PanePhase::Leaving) => return Some(Cause::Leaving),
        Some(PanePhase::Stopping) => return Some(Cause::Stopping),
        Some(PanePhase::Suspending) => return Some(Cause::Suspending),
        Some(PanePhase::Suspended) => return Some(Cause::Suspended),
        Some(PanePhase::Restarting) => return Some(Cause::Restarting),
        Some(PanePhase::Live) | None => {}
    }
    if workspace == Some(WorkspacePhase::Restoring) {
        return Some(Cause::Restoring);
    }
    match read.team_phase(&world.team) {
        Some(TeamPhase::Creating) => Some(Cause::Creating),
        Some(TeamPhase::Failed) => Some(Cause::ProvisionFailed),
        Some(TeamPhase::Leaving | TeamPhase::TearingDown | TeamPhase::Owed) => Some(Cause::Leaving),
        Some(TeamPhase::Live) | None => None,
    }
}

/// A launch being handed to the page, or admitted, goes on as the launch it
/// is, whatever would hold a new start back. Its own slot shows the page
/// has it, whatever its answer says yet. Before the page has it, a launch
/// whose pane is no longer the one it was opened for has its permit taken
/// back — a permit given back otherwise is let go of by [`reconcile`]; the
/// link to its open stays until the open's outcome, so no second launch
/// goes out before it. Once the page has it, another instance of the pane
/// is another pane: its start begins anew. An exit taken up goes on as its
/// launch's too: its registry asked, its slot let go of — see
/// [`releasing`].
fn launching(read: &Reading, pane: PaneId, row: &StartRow, fact: Option<&StartPane>) -> Option<Decision> {
    let state = read.state;
    let cause = fact.and_then(|fact| shown(state, pane, fact)).unwrap_or(Cause::Starting);
    let another = fact.is_some_and(|fact| row.target.as_ref().is_some_and(|target| target.workspace != fact.workspace || target.instance != fact.instance));
    match &row.stage {
        Stage::Opening { handed: true, .. } | Stage::Started { .. } | Stage::Registry { .. } | Stage::Releasing { .. } if another => {
            Some(then(cause, NextStart::Cancel))
        }
        Stage::Registry { .. } | Stage::Releasing { .. } => {
            let fact = fact?;
            // The pane moved, or its slot is another launch's: given up, a
            // step out taken back with it.
            if !stands(row, fact) {
                return Some(then(cause, NextStart::Cancel));
            }
            // Nothing more is asked for a pane being taken down; if that is
            // undone, it goes on.
            if let Some(held) = held_down(read, pane) {
                return Some(wait(held));
            }
            if row.step.is_some() {
                return Some(wait(Cause::InFlight));
            }
            Some(match &row.stage {
                Stage::Releasing { .. } => releasing(state, pane, fact, row),
                _ => then(cause, NextStart::ReadRegistry),
            })
        }
        Stage::Opening { launch, permit, handed } => {
            if !handed && fact.and_then(|fact| fact.slot.open()) == Some(launch.open) {
                return Some(then(cause, NextStart::Move(Stage::Opening { launch: launch.clone(), permit: *permit, handed: true })));
            }
            // The host can fail before asking for admission. Once this
            // exact open fails with no process or attempt, give back any
            // unused permit immediately. A different slot cannot settle it.
            if *handed
                && row.step.is_none()
                && fact.is_some_and(|fact| fact.slot == Slot::Failed { open: launch.open } && !launch::pane_busy(state, &launch_owner(pane, fact)))
            {
                return Some(then(Cause::Failed, NextStart::Move(Stage::Held { cause: Hold::OpenFailed })));
            }
            let lapsed = permit.is_some_and(|permit| {
                if *handed {
                    !fact.is_some_and(|fact| owns_launch(state, pane, row, fact, launch, permit))
                } else {
                    !admissible(read, pane, row, fact, launch, permit)
                }
            });
            Some(if lapsed { then(cause, NextStart::Move(Stage::Opening { launch: launch.clone(), permit: None, handed: *handed })) } else { wait(held_down(read, pane).unwrap_or(cause)) })
        }
        // What the lifecycle does to it shows over its process.
        Stage::Started { .. } => Some(wait(held_down(read, pane).unwrap_or(cause))),
        _ => None,
    }
}

/// A recovery still stands for the pane as it was decided for: the same
/// inputs, the same conversation and a slot no other launch holds.
/// Check these even when a step is outstanding.
fn stands(row: &StartRow, fact: &StartPane) -> bool {
    let (launch, input, source) = match &row.stage {
        Stage::Registry { launch, input } => {
            let Some(source) = source_of(launch) else { return false };
            (launch.open, *input, Some(source))
        }
        Stage::Releasing { previous, source, input, .. } => (*previous, *input, source.as_ref()),
        _ => return true,
    };
    let own = fact.slot.open().is_none_or(|open| open == launch);
    own && fact.input == input && fact.conversation.as_ref() == source
}

/// A launch replaced: its old plan retired, then its slot let go of — each
/// named by the old launch, and asked for whatever the facts show of the
/// slot yet: its owner refuses one the slot is not that launch's. Once both
/// are taken, the facts show the slot empty and its process is gone, the
/// new plan requests the same conversation once more. See [`stands`].
fn releasing(state: &State, pane: PaneId, fact: &StartPane, row: &StartRow) -> Decision {
    let Stage::Releasing { next, retired, released, .. } = &row.stage else { unreachable!("read for a launch replaced") };
    let cause = shown(state, pane, fact).unwrap_or(Cause::Starting);
    if !retired {
        return then(cause, NextStart::Retire);
    }
    if !released {
        return then(cause, NextStart::Release);
    }
    if fact.slot != Slot::Empty {
        return wait(cause);
    }
    if launch::pane_busy(state, &LaunchOwner::Pane { pane }) {
        return wait(Cause::Busy);
    }
    then(Cause::Ready, NextStart::Move(Stage::Build { mode: next.clone() }))
}

/// The conversation a launch came back to, if it came back to one.
fn source_of(launch: &Launch) -> Option<&SessionKey> {
    match &launch.mode {
        PlanMode::Resume { source, .. } => Some(source),
        PlanMode::Fresh { .. } | PlanMode::Fork => None,
    }
}

/// The opening command of the exact host process observed by the caller.
pub(super) fn running_open(state: &State, pane: PaneId, terminal: SessionId) -> Option<CommandId> {
    let fact = state.starts.facts.as_ref()?.panes.get(&pane)?;
    let Slot::Live { session, open } = fact.slot else { return None };
    (session == terminal && shown(state, pane, fact) == Some(Cause::Running)).then_some(open)
}

/// What the pane's slot shows of a launch, if it holds one. While a role
/// change replaces the process, the page may still report the previous one's
/// end: only an end of the replacement's own open can end the new attempt.
fn shown(state: &State, pane: PaneId, fact: &StartPane) -> Option<Cause> {
    let cause = match &fact.slot {
        Slot::Empty => None,
        Slot::Starting { .. } => Some(Cause::Starting),
        Slot::Live { open, session } => {
            if state.sessions_down {
                return Some(Cause::SessionsDown);
            }
            // The page can see the open result before the host's session
            // watcher. Neither half alone establishes a running agent.
            let Some(process) = state.sessions.get(session) else { return Some(Cause::Starting) };
            if process.owner != launch_owner(pane, fact) || process.workspace.as_ref() != Some(&fact.workspace) {
                return Some(Cause::SessionsDown);
            }
            match state.starts.rows.get(&pane) {
                Some(StartRow { stage: Stage::Started { launch, attempt }, target, .. }) => {
                    let same = target.as_ref().is_some_and(|t| t.workspace == fact.workspace && t.instance == fact.instance);
                    if !same || launch.open != *open || process.attempt != Some(*attempt) {
                        return Some(Cause::SessionsDown);
                    }
                }
                // A stale slot after Release cannot revive a process.
                // Its confirmed exit remains known until the slot clears.
                _ if process.attempt.is_some() && !process.ended() => return Some(Cause::SessionsDown),
                _ => {}
            }
            Some(match process.state {
                super::SessionState::Live => Cause::Running,
                super::SessionState::Unconfirmed => Cause::SessionsDown,
                super::SessionState::Ended => Cause::Exited,
            })
        }
        Slot::Exited { .. } => Some(Cause::Exited),
        Slot::Failed { .. } => Some(Cause::Failed),
    };
    match cause {
        Some(Cause::Exited | Cause::Failed)
            if state
                .starts
                .rows
                .get(&pane)
                .is_some_and(|row| replaces(row, &fact.slot)) =>
        {
            Some(Cause::Starting)
        }
        cause => cause,
    }
}

/// The row is owed a restart not pinned to the launch a caller saw — a role
/// change's, a start fresh's — and `slot` does not hold its own.
fn replaces(row: &StartRow, slot: &Slot) -> bool {
    matches!(row.debt, Some(Debt::Restart { pinned: false, .. }))
        && !matches!(&row.stage, Stage::Opening { launch, .. } if Some(launch.open) == slot.open())
}

/// Nothing asked for the pane, its slot empty, and its workspace not the
/// one on screen: it waits to be.
fn inactive(facts: &StartFacts, row: Option<&StartRow>, fact: &StartPane) -> bool {
    let asked = row.is_some_and(|row| row.debt.is_some()) || matches!(fact.idle, StartIdle::Waking { origin: WakeOrigin::Manual, .. });
    facts.active.as_ref() != Some(&fact.workspace) && !asked && fact.slot == Slot::Empty
}

/// The slot is free for the launch: empty — facts that do not show the
/// hand-off yet read it so — or its own, starting.
fn free_for(slot: &Slot, launch: &Launch) -> bool {
    *slot == Slot::Empty || *slot == Slot::Starting { open: launch.open }
}

/// The page must name the same member and the saved local start, even
/// when its team now seats new members in a different folder.
pub(super) fn placed_in<'a>(state: &'a State, pane: PaneId, fact: &StartPane) -> Option<&'a Dir> {
    let owner = state.world.panes.get(&pane)?;
    let team = state.world.teams.get(&owner.team)?;
    if owner.workspace != fact.workspace || owner.team != fact.team || owner.remote != fact.remote
        || team.workspace != fact.workspace || !matches!(team.at, TeamAt::Attached { .. }) {
        return None;
    }
    owner.start.as_ref().filter(|cwd| Some(*cwd) == fact.cwd.as_ref())
}

/// A command still names this attempt and the same placement in both
/// the page's facts and the machine's deck. Shared by writing and opening.
pub(super) fn owns_target(state: &State, target: &StartTarget, row: &StartRow, fact: &StartPane) -> bool {
    row.run == target.run
        && target.workspace == fact.workspace
        && target.instance == fact.instance
        && target.input == fact.input
        && placed_in(state, target.pane, fact).is_some()
}

fn owns_launch(state: &State, pane: PaneId, row: &StartRow, fact: &StartPane, launch: &Launch, permit: PermitId) -> bool {
    row.target.as_ref().is_some_and(|target| target.pane == pane && owns_target(state, target, row, fact))
        && holds(state, permit, pane, fact)
        && fact.plan == Some(launch.plan)
}

/// The pane is still the one the launch was opened for, and would still be
/// brought up now: live, as its start named it, on screen or asked for,
/// holding its plan, at the size its open was measured at, its slot free
/// for it — and let in by `permit` where it runs now.
fn admissible(read: &Reading, pane: PaneId, row: &StartRow, fact: Option<&StartPane>, launch: &Launch, permit: PermitId) -> bool {
    let state = read.state;
    let (Some(facts), Some(fact)) = (state.starts.facts.as_ref(), fact) else { return false };
    owns_launch(state, pane, row, fact, launch, permit)
        && free_for(&fact.slot, launch)
        && fact.size_epoch == launch.epoch
        && !inactive(facts, Some(row), fact)
        && read.pane_phase(&pane) == Some(PanePhase::Live)
}

/// A permit is held only for the launch it was taken for, at the size that
/// launch is measured at: once it lapsed, or the pane's plan or owner moved
/// under it, or its size inputs moved since it was measured — or since its
/// second measure was asked — it goes back, the measure asked under it with
/// it, and the start is measured anew from the first. Its own measure out
/// does not keep it.
fn unheld(state: &State, pane: PaneId, row: &StartRow, fact: Option<&StartPane>) -> Option<Decision> {
    let (Stage::Leased { plan, mode, permit } | Stage::Measured { plan, mode, permit, .. }) = &row.stage else { return None };
    let fact = fact?;
    let sized = match (&row.stage, step_cmd(state, row)) {
        (Stage::Measured { epoch, .. }, _) | (_, Some(Cmd::Measure { epoch, .. })) => Some(*epoch),
        _ => None,
    };
    let stands = holds(state, *permit, pane, fact) && fact.plan == Some(*plan) && fits(mode, fact) && sized.is_none_or(|epoch| epoch == fact.size_epoch);
    (!stands).then(|| then(Cause::Ready, NextStart::Move(Stage::Built { plan: *plan, mode: mode.clone() })))
}

/// The command the row's step has out.
fn step_cmd<'a>(state: &'a State, row: &StartRow) -> Option<&'a Cmd> {
    row.step.and_then(|step| state.ops.get(&step)).and_then(|op| op.sent.first()).map(|sent| &sent.cmd)
}

fn launch_owner(pane: PaneId, fact: &StartPane) -> LaunchOwner {
    if fact.remote { LaunchOwner::Remote { pane } } else { LaunchOwner::Pane { pane } }
}

/// Who the pane's launch is for, and the folder it is let into: its own
/// here, none on a server.
fn launch_target(pane: PaneId, fact: &StartPane) -> (LaunchOwner, Option<Dir>) {
    (launch_owner(pane, fact), if fact.remote { None } else { fact.cwd.clone() })
}

/// The permit `permit` is still out, for the launch the pane would have now.
fn holds(state: &State, permit: PermitId, pane: PaneId, fact: &StartPane) -> bool {
    let (owner, dir) = launch_target(pane, fact);
    state.permits.get(&permit).is_some_and(|given| given.workspace == fact.workspace && given.owner.as_ref() == Some(&owner) && given.dir == dir)
}

/// A launch of a pane brought up here is admitted only as the launch its
/// start hands over: under the permit the start holds for it, its slot
/// free for it, the pane live — and, before the page is known to have it,
/// the pane still one it would bring up, as it was opened for, where the
/// permit lets it in. Once handed off, visibility and size may change,
/// but the launch still needs its own plan, assignment and folder.
pub fn can_admit(state: &State, permit: PermitId, owner: &LaunchOwner) -> bool {
    let Some(pane) = owner.pane() else { return true };
    let Some(row) = state.starts.rows.get(&pane) else { return false };
    let Stage::Opening { launch, permit: Some(held), handed } = &row.stage else { return false };
    let fact = state.starts.facts.as_ref().and_then(|facts| facts.panes.get(&pane));
    // An unanswered move may still leave the placement unchanged. Keep
    // the permit while waiting, but never spend it during the move.
    if *held != permit || moving(state, pane) {
        return false;
    }
    if *handed {
        return fact.is_some_and(|fact| owns_launch(state, pane, row, fact, launch, permit) && free_for(&fact.slot, launch))
            && Reading::live(state).pane_phase(&pane) == Some(PanePhase::Live);
    }
    admissible(&Reading::live(state), pane, row, fact, launch, permit)
}

/// The launch its start handed over was turned away at its door: it is let
/// in at once or never, so its permit is spent — a knock later finds none.
/// A permit no start holds for its launch is not spent here.
pub fn turned_away(state: &mut State, permit: PermitId) {
    let holds = |row: &StartRow| matches!(row.stage, Stage::Opening { permit: Some(held), .. } if held == permit);
    if state.starts.rows.values().any(holds) {
        launch::release(state, permit);
    }
}

/// The launch its start handed over is admitted, as `attempt`: the pane is
/// owed nothing more, and its row follows the launch.
pub fn admitted(state: &mut State, permit: PermitId, attempt: AttemptId) {
    let opening = |row: &&mut StartRow| matches!(row.stage, Stage::Opening { permit: Some(held), .. } if held == permit);
    let Some(row) = state.starts.rows.values_mut().find(opening) else { return };
    let Stage::Opening { launch, .. } = &row.stage else { return };
    row.stage = Stage::Started { launch: launch.clone(), attempt };
    row.debt = None;
}

/// The start of a pane free to go on, by how far it has come: what to find
/// or make next for it.
fn prepare(read: &Reading, pane: PaneId, row: Option<&StartRow>, fact: &StartPane, cwd: &Dir) -> Decision {
    let state = read.state;
    let debt = row.and_then(|row| row.debt);
    let restart = matches!(debt, Some(Debt::Restart { .. }));
    let chosen = chose(row);
    let person = matches!(debt, Some(Debt::Manual | Debt::StartAgain | Debt::Restart { .. })) || matches!(fact.idle, StartIdle::Waking { origin: WakeOrigin::Manual, .. });
    let waking = matches!(fact.idle, StartIdle::Waking { .. });
    let stage = row.map_or(&Stage::Check, |row| &row.stage);
    // A plan the page let go of, or one that no longer fits the pane, is
    // made again the same way, whatever its launch had come to.
    if planned(stage).is_some_and(|(plan, mode)| fact.plan != Some(plan) || !fits(mode, fact)) {
        return then(Cause::Ready, NextStart::Move(again(stage, Some(fact), chosen)));
    }
    match stage {
        Stage::Check => {
            // A fresh restart lets go of its conversation first; a pane on a
            // server, which only ever starts anew, of a binding it was left
            // with.
            let fresh = matches!(debt, Some(Debt::Restart { mode: RestartMode::Fresh, .. }));
            // It begins where the team runs, which a move has yet to settle.
            if fresh && create::moving_team(state, &fact.team) {
                return wait(Cause::Busy);
            }
            let away = state.world.team_cwd(&fact.team).as_ref() != Some(cwd);
            if away && matches!(debt, Some(Debt::Restart { mode: RestartMode::Fresh, pinned: true, .. })) {
                // Check the new directory before releasing the old conversation.
                return then(Cause::Ready, NextStart::BeginFresh);
            }
            if fresh && bound(fact) || fact.remote && fact.bound {
                return then(Cause::Ready, NextStart::SetWake(WakeEdit::ClearConversation));
            }
            // A saved start away from the team must still exist, even
            // for a local client connecting to a remote agent.
            if (waking && !fact.remote) || away {
                return then(Cause::Ready, NextStart::ProbeDir);
            }
            then(Cause::Ready, NextStart::Prepare(mode_for(debt, fact)))
        }
        // Read before anything else of the pane: see `continued`.
        Stage::AwaitPlan { .. } => wait(Cause::PreparedPlan),
        Stage::ProbeDone { result } => match result {
            ProbeResult::Present => then(Cause::Ready, NextStart::Prepare(mode_for(debt, fact))),
            ProbeResult::Missing => then(Cause::MissingDir, NextStart::Move(Stage::Held { cause: Hold::MissingDir { dir: cwd.clone() } })),
            // A failed probe is never permission to discard the requested session.
            ProbeResult::Fault => then(Cause::WakeFailed, NextStart::Move(Stage::Held { cause: Hold::WakeFailed { failed: WakeFailure::Folder } })),
        },
        Stage::Build { mode: PlanMode::Fresh { .. } } if waking => then(Cause::Ready, NextStart::SetWake(WakeEdit::ClearIdle)),
        // A conversation the pane no longer has is not carried on.
        Stage::Build { mode } if !fits(mode, fact) => then(Cause::Ready, NextStart::Move(again(stage, Some(fact), chosen))),
        Stage::Build { mode } => then(Cause::Ready, NextStart::Prepare(mode.clone())),
        Stage::Prepared { mode, result: PlanResult::Ready { plan }, .. } => {
            if waking {
                then(Cause::Ready, NextStart::SetWake(WakeEdit::ClearIdle))
            } else if fact.plan == Some(*plan) {
                then(Cause::Ready, NextStart::Move(Stage::Built { plan: *plan, mode: asked_by(mode, person) }))
            } else {
                wait(Cause::Facts)
            }
        }
        // A failed resume stays with its conversation until an explicit choice.
        Stage::Prepared { mode: PlanMode::Resume { .. }, .. } if waking && !restart => then(Cause::WakeFailed, NextStart::Move(Stage::Held { cause: Hold::WakeFailed { failed: WakeFailure::Plan } })),
        Stage::Prepared { mode, by, .. } => then(Cause::PlanFailed, NextStart::Move(Stage::Held { cause: Hold::PlanFailed { mode: mode.clone(), by: *by } })),
        // Built: its first size next.
        Stage::Built { .. } => then(Cause::Ready, NextStart::Measure(Pass::Before)),
        // Not known as of the size inputs it was asked at: asked again once
        // they move.
        Stage::WaitSize { epoch, .. } if fact.size_epoch == *epoch => wait(Cause::Size),
        Stage::WaitSize { .. } => then(Cause::Ready, NextStart::Measure(Pass::Before)),
        // Known for size inputs that moved since: measured again.
        Stage::Sized { epoch, .. } if fact.size_epoch != *epoch => then(Cause::Ready, NextStart::Measure(Pass::Before)),
        // Nothing let in while a move that may begin it anew is unanswered.
        Stage::Sized { .. } | Stage::Measured { .. } if moving(state, pane) => wait(Cause::Placement),
        // Let in once nothing stands in its launch's way: a lease that would
        // be refused is not asked for.
        Stage::Sized { .. } => {
            let (owner, dir) = launch_target(pane, fact);
            match launch::lease_refusal(read, &fact.workspace, Some(&owner), dir.as_ref()) {
                Some(_) => wait(Cause::Lease),
                None => then(Cause::Ready, NextStart::Lease),
            }
        }
        // Under a permit that stands — see `unheld`: measured again, then
        // opened.
        Stage::Leased { permit, .. } => then(Cause::Ready, NextStart::Measure(Pass::After { permit: *permit })),
        Stage::Measured { .. } => then(Cause::Ready, NextStart::Open),
        // Read before anything else of the pane: see `launching`.
        Stage::Opening { .. } | Stage::Started { .. } | Stage::Registry { .. } | Stage::Releasing { .. } => wait(Cause::Starting),
        Stage::Held { cause } => {
            let held = match cause {
                Hold::MissingDir { .. } => Cause::MissingDir,
                Hold::WakeFailed { .. } => Cause::WakeFailed,
                Hold::PutBackRefused { .. } => Cause::PutBackRefused,
                Hold::PlanFailed { .. } => Cause::PlanFailed,
                Hold::Choose { .. } => Cause::Choose,
                Hold::Occupied { dismissed: false, .. } => Cause::Occupied,
                Hold::Occupied { dismissed: true, .. } => Cause::Exited,
                Hold::OpenFailed => Cause::Failed,
            };
            // A wake by request that failed puts the pane back down where
            // it rose from.
            match (cause, &fact.idle) {
                (Hold::MissingDir { .. } | Hold::WakeFailed { .. }, StartIdle::Waking { origin: WakeOrigin::Manual, from: Some(WakeFrom::Suspended { .. }) }) => then(held, NextStart::PutBack),
                (Hold::MissingDir { .. } | Hold::WakeFailed { .. }, StartIdle::Waking { origin: WakeOrigin::Manual, .. }) => then(held, NextStart::SetWake(WakeEdit::FailWake)),
                _ => wait(held),
            }
        }
    }
}

/// The plan a pane is brought up with: a restart's way, else what its
/// marker says — a conversation it comes back to is carried on, by whoever
/// asked; anything else starts fresh.
fn mode_for(debt: Option<Debt>, fact: &StartPane) -> PlanMode {
    // A pane on a server starts there anew: its conversation is its
    // endpoint's, not one this machine carries on.
    if fact.remote {
        return fresh(fact);
    }
    let resume = |origin| fact.conversation.clone().map(|source| PlanMode::Resume { source, origin, retry: false });
    let mode = match (debt, &fact.idle) {
        (Some(Debt::Restart { mode: RestartMode::Fresh, .. }), _) => None,
        (Some(Debt::Restart { mode: RestartMode::Resume, .. }), _) => resume(WakeOrigin::Manual),
        (_, StartIdle::Waking { origin, .. }) => resume(*origin),
        _ => None,
    };
    mode.unwrap_or_else(|| fresh(fact))
}

/// A new conversation for the pane, with the model it was made with. One on
/// a server is begun there, by that server's own choice.
fn fresh(fact: &StartPane) -> PlanMode {
    PlanMode::Fresh { choice: if fact.remote { None } else { fact.choice.clone() } }
}

/// A plan made for a restore that the person asked for while it was made:
/// carried on as theirs.
fn asked_by(mode: &PlanMode, person: bool) -> PlanMode {
    match mode {
        PlanMode::Resume { source, retry, .. } if person => PlanMode::Resume { source: source.clone(), origin: WakeOrigin::Manual, retry: *retry },
        mode => mode.clone(),
    }
}

/// Where a start goes back to when what it found or made counts no more,
/// the pane as `fact` has it now — none: another instance of it. A plan of
/// its own is made again the same way while it still fits the pane: a
/// conversation it carries on is not traded for a fresh one. A plan nothing
/// here decides again — a fork's, a conversation the person `chosen` to
/// continue — holds the pane until the person chooses anew. Anything else
/// is looked at anew.
fn again(stage: &Stage, fact: Option<&StartPane>, chosen: bool) -> Stage {
    match mode_of(stage) {
        Some(PlanMode::Fork) => Stage::Held { cause: Hold::Choose { mode: PlanMode::Fork } },
        Some(mode) if fact.is_some_and(|fact| fits(mode, fact)) => Stage::Build { mode: mode.clone() },
        Some(mode @ PlanMode::Resume { .. }) if chosen => Stage::Held { cause: Hold::Choose { mode: mode.clone() } },
        _ => Stage::Check,
    }
}

/// The conversation the row's plan carries on was chosen by name — by the
/// operation that seated the pane with it — or is the one a recovery brings
/// back: not read from the pane's facts.
fn chose(row: Option<&StartRow>) -> bool {
    row.is_some_and(|row| matches!(row.debt, Some(Debt::Seated | Debt::StartAgain | Debt::Restart { pinned: true, .. } | Debt::Recovery { .. })))
}

/// A recovery that can no longer bring its conversation back is the
/// person's to choose: owed nothing more.
fn given_up(stage: &Stage, debt: Option<Debt>) -> bool {
    matches!(stage, Stage::Held { cause: Hold::Choose { .. } }) && matches!(debt, Some(Debt::Recovery { .. }))
}

/// A recovery that cannot go on — its pane moved, its slot another
/// launch's, a step of it refused — leaves the pane to the person, the way
/// it was being brought back: held until they choose, its step out taken
/// back, owed nothing more. Whatever the facts show of the pane meanwhile.
fn give_up(state: &mut State, pane: PaneId) {
    let Some(row) = state.starts.rows.get_mut(&pane) else { return };
    let Some(mode) = mode_of(&row.stage).cloned() else { return };
    row.debt = None;
    hold(state, pane, Hold::Choose { mode });
}

/// The pane held, its step out taken back — still named by the target its
/// last step named: another instance of it is another start, whatever the
/// facts showed of it meanwhile.
fn hold(state: &mut State, pane: PaneId, cause: Hold) {
    let target = state.starts.rows.get(&pane).and_then(|row| row.target.clone());
    reset(state, pane, |_| Stage::Held { cause });
    if let Some(row) = state.starts.rows.get_mut(&pane) {
        row.target = target;
    }
}

/// The way the stage's plan is made, once it has one.
fn mode_of(stage: &Stage) -> Option<&PlanMode> {
    match stage {
        Stage::AwaitPlan { mode, .. }
        | Stage::Build { mode }
        | Stage::Prepared { mode, .. }
        | Stage::Built { mode, .. }
        | Stage::Sized { mode, .. }
        | Stage::WaitSize { mode, .. }
        | Stage::Leased { mode, .. }
        | Stage::Measured { mode, .. } => Some(mode),
        Stage::Opening { launch, .. } | Stage::Started { launch, .. } | Stage::Registry { launch, .. } => Some(&launch.mode),
        Stage::Releasing { next, .. } => Some(next),
        Stage::Check | Stage::ProbeDone { .. } | Stage::Held { .. } => None,
    }
}

/// The plan the stage holds ready, and its way: built, not opened yet.
fn planned(stage: &Stage) -> Option<(CommandId, &PlanMode)> {
    match stage {
        Stage::Built { plan, mode } | Stage::Sized { plan, mode, .. } | Stage::WaitSize { plan, mode, .. } | Stage::Leased { plan, mode, .. } | Stage::Measured { plan, mode, .. } => {
            Some((*plan, mode))
        }
        _ => None,
    }
}

/// The permit a stage holds, unspent.
fn permit_of(stage: &Stage) -> Option<PermitId> {
    match stage {
        Stage::Leased { permit, .. } | Stage::Measured { permit, .. } => Some(*permit),
        Stage::Opening { permit, .. } => *permit,
        _ => None,
    }
}

/// A plan made `mode`'s way is still the pane's: one carrying a
/// conversation on, only for a pane of this machine that still has it.
fn fits(mode: &PlanMode, fact: &StartPane) -> bool {
    match mode {
        PlanMode::Resume { source, .. } => !fact.remote && fact.conversation.as_ref() == Some(source),
        PlanMode::Fresh { .. } | PlanMode::Fork => true,
    }
}

/// A pane another operation brings in with a plan of its own — a fork's, a
/// continued conversation's — starts from that plan alone, once the page
/// holds it; a fork's, once the fork has bound it. While its fork is taken
/// back it is not brought up, and what the fork's seat owed it is dropped;
/// a restart the fork handed its launch to goes its own way, once the fork
/// is bound: the plan it let go of is not waited for.
fn continued(state: &State, pane: PaneId, row: Option<&StartRow>, fact: &StartPane) -> Option<Decision> {
    let restarting = row.is_some_and(|row| matches!(row.debt, Some(Debt::Restart { .. })));
    let stage = row.map(|row| &row.stage);
    let fork_plan = |plan, cause| match stage {
        Some(Stage::Check) => then(cause, NextStart::Move(Stage::AwaitPlan { plan, mode: PlanMode::Fork })),
        _ => wait(cause),
    };
    match forked(state, pane) {
        Some(Forked::Undoing) if restarting => return Some(wait(Cause::ForkUndo)),
        Some(Forked::Undoing) => {
            let owed = row.is_some_and(|row| row.debt == Some(Debt::Seated) || row.step.is_some() || row.stage != Stage::Check);
            return Some(if owed { then(Cause::ForkUndo, NextStart::Drop) } else { wait(Cause::ForkUndo) });
        }
        Some(Forked::Pending) => return Some(wait(Cause::ForkPending)),
        Some(Forked::Made { .. }) if restarting => return Some(wait(Cause::ForkPending)),
        Some(Forked::Made { plan }) => return Some(fork_plan(plan, Cause::ForkPending)),
        Some(Forked::Bound { plan }) if !restarting && matches!(stage, None | Some(Stage::Check)) => return Some(fork_plan(plan, Cause::PreparedPlan)),
        Some(Forked::Bound { .. }) | None => {}
    }
    match stage {
        // Made for a conversation the pane no longer has: not taken.
        Some(stage @ Stage::AwaitPlan { mode, .. }) if !fits(mode, fact) => Some(then(Cause::PreparedPlan, NextStart::Move(again(stage, Some(fact), chose(row))))),
        Some(Stage::AwaitPlan { plan, mode }) if fact.plan == Some(*plan) => Some(then(Cause::Ready, NextStart::Move(Stage::Built { plan: *plan, mode: mode.clone() }))),
        Some(Stage::AwaitPlan { .. }) => Some(wait(Cause::PreparedPlan)),
        _ => None,
    }
}

/// Where the fork a pane was made for stands.
enum Forked {
    /// Still carrying the conversation over, its command not out.
    Pending,
    /// Its command is out, `plan`; the pane not added yet.
    Made { plan: CommandId },
    /// Added: its plan, `plan`, is the pane's to start with.
    Bound { plan: CommandId },
    Undoing,
}

fn forked(state: &State, pane: PaneId) -> Option<Forked> {
    state.ops.iter().find_map(|(&id, op)| match &op.kind {
        Kind::Fork(fork) if fork.pane == pane => {
            let plan = plan_of(id, op, |cmd| matches!(cmd, Cmd::Fork { .. }));
            match (fork.stage, plan) {
                (ForkStage::Undoing | ForkStage::RollingBack, _) => Some(Forked::Undoing),
                (ForkStage::Binding | ForkStage::Finishing, Some(plan)) => Some(Forked::Bound { plan }),
                // Bound with no hook of its own to name: no plan of the fork's.
                (ForkStage::Binding | ForkStage::Finishing, None) => None,
                (_, Some(plan)) => Some(Forked::Made { plan }),
                (_, None) => Some(Forked::Pending),
            }
        }
        _ => None,
    })
}

/// The command of `op` that makes a plan, by its id: the key it is kept under.
fn plan_of(op: OpId, row: &Op, makes: impl Fn(&Cmd) -> bool) -> Option<CommandId> {
    let index = row.sent.iter().position(|sent| makes(&sent.cmd))?;
    Some(CommandId { op, index: u32::try_from(index).ok()? })
}

/// The plan the operation `op` makes for the pane it seats, if it makes one:
/// a fork's, a continued conversation's — the key known once its command is
/// out.
fn prepared_by(state: &State, op: OpId, pane: PaneId) -> Option<Stage> {
    let row = state.ops.get(&op)?;
    let resumes = |source: &Option<SessionKey>| {
        let plan = plan_of(op, row, |cmd| matches!(cmd, Cmd::PrepareResume { .. }))?;
        let mode = PlanMode::Resume { source: source.clone()?, origin: WakeOrigin::Manual, retry: false };
        Some(Stage::AwaitPlan { plan, mode })
    };
    match &row.kind {
        Kind::Seat(seat) if seat.pane == pane => resumes(&seat.resume),
        Kind::Create(create) if create.members.first().is_some_and(|member| member.pane == pane) => resumes(&create.resume),
        Kind::Fork(fork) if fork.pane == pane => {
            plan_of(op, row, |cmd| matches!(cmd, Cmd::Fork { .. })).map(|plan| Stage::AwaitPlan { plan, mode: PlanMode::Fork })
        }
        _ => None,
    }
}

/// The pane is gone for good: the world has let it go, and the facts no
/// longer show it — or show it, lagging, as something forgotten.
fn gone(state: &State, facts: &StartFacts, pane: PaneId) -> bool {
    !state.world.panes.contains_key(&pane)
        && facts.panes.get(&pane).is_none_or(|fact| state.forgotten.source(&fact.workspace, Some(&fact.team), Some(&pane)))
}

/// A newer whole set replaces the last one; none is taken when the handshake
/// brought none.
pub fn observe(state: &mut State, facts: StartFacts) {
    if state.starts.facts.as_ref().is_some_and(|known| facts.seq > known.seq) {
        if state.facts_page != state.page {
            // A wait for a later publication on the old page cannot outlive
            // the first complete view of the newly loaded deck.
            for row in state.starts.rows.values_mut() {
                row.wait_seq = None;
            }
            state.facts_page = state.page;
        }
        state.starts.facts = Some(facts);
    }
}

/// One pass once the operations have moved: rows let go of a wait that is
/// over, rows with nothing left — or whose pane is gone — go, and each pane
/// whose next thing is a step gets it; one moved on by what it found moves
/// on, the next pass taking it further. Asked again of the same state, it
/// does nothing.
pub fn reconcile(state: &mut State) {
    if state.facts_page != state.page {
        return;
    }
    let Some(facts) = &state.starts.facts else { return };
    let left: Vec<PaneId> = state.starts.rows.keys().copied().filter(|&pane| gone(state, facts, pane)).collect();
    let live: BTreeSet<OpId> = state.ops.keys().copied().collect();
    let out: BTreeSet<PermitId> = state.permits.keys().copied().collect();
    let Starts { facts: Some(facts), rows } = &mut state.starts else { return };
    let mut freed = Vec::new();
    rows.retain(|&pane, row| {
        if row.written(facts, pane) {
            row.pending_edit = None;
            row.need_rev = None;
        }
        if row.wait_seq.is_some_and(|seq| facts.seq >= seq) {
            row.wait_seq = None;
        }
        // A step kept past its answer ends with its operation.
        if row.step.is_some_and(|step| !live.contains(&step)) {
            row.step = None;
        }
        // A permit given back — lapsed, let go of by its holder, taken with
        // its pane's team — lets the launch in no more, whatever holds the
        // pane: its open stays out as it was.
        if let Stage::Opening { permit, .. } = &mut row.stage {
            if permit.is_some_and(|held| !out.contains(&held)) {
                *permit = None;
            }
        }
        // Named from the first facts that agree with it: a pane seated with
        // a plan of another operation's has no step of its own to name it.
        if row.target.is_none() && !row.ahead_of(facts, pane) {
            if let Some(fact) = facts.panes.get(&pane) {
                row.target = Some(target_of(fact, pane, row.run));
            }
        }
        let keep = !left.contains(&pane) && !row.spent();
        // A row of a pane gone gives back the permit it held.
        if !keep {
            freed.extend(permit_of(&row.stage));
        }
        keep
    });
    let panes: BTreeSet<PaneId> = facts.panes.keys().chain(rows.keys()).copied().collect();
    for permit in freed {
        launch::release(state, permit);
    }
    for pane in panes {
        let decision = decide(state, pane);
        match decision.next {
            NextStart::Wait => give_back(state, pane, decision.cause),
            NextStart::Lease => lease(state, pane),
            NextStart::Cancel => cancel(state, pane),
            NextStart::Drop => forsake(state, pane),
            NextStart::Move(stage) => moved(state, pane, stage),
            NextStart::PutBack => put_back(state, pane),
            NextStart::BeginFresh => fresh::restart(state, pane),
            next => {
                let id = state.mint_op();
                issue(state, pane, id, &next);
            }
        }
    }
}

/// Take back a row's step: its command leaves the snapshot before its owner
/// acts on it, and an answer that comes anyway finds no step.
fn withdraw(state: &mut State, row: Option<StartRow>) {
    let Some(row) = row else { return };
    if let Some(step) = row.step {
        super::finish(state, step);
    }
    if let Some(permit) = permit_of(&row.stage) {
        launch::release(state, permit);
    }
}

/// A start that waits — for anything but its own step — lets go of a
/// permit it holds: a permit is held only while its launch goes on, and is
/// asked for again from the first measure.
fn give_back(state: &mut State, pane: PaneId, cause: Cause) {
    if cause == Cause::InFlight {
        return;
    }
    let Some(row) = state.starts.rows.get(&pane) else { return };
    if let Stage::Leased { plan, mode, .. } | Stage::Measured { plan, mode, .. } = &row.stage {
        let built = Stage::Built { plan: *plan, mode: mode.clone() };
        moved(state, pane, built);
    }
}

/// The pane is let in: a permit for its launch, as its facts name it. Its
/// start decided on the lease's own checks: one refused here was refused
/// in between, and is waited out.
fn lease(state: &mut State, pane: PaneId) {
    let Some(fact) = state.starts.facts.as_ref().and_then(|facts| facts.panes.get(&pane)) else { return };
    let (owner, dir) = launch_target(pane, fact);
    let workspace = fact.workspace.clone();
    let Some(Stage::Sized { plan, mode, .. }) = state.starts.rows.get(&pane).map(|row| row.stage.clone()) else { return };
    let Ok(permit) = launch::try_lease(state, LeaseAsk::Launch { workspace, owner, dir }) else { return };
    if let Some(row) = state.starts.rows.get_mut(&pane) {
        row.stage = Stage::Leased { plan, mode, permit };
    }
}

/// The pane changed under its start: its step is taken back, and what was
/// found or made for it — or what held it — counts no more.
fn cancel(state: &mut State, pane: PaneId) {
    let (Some(fact), Some(row)) = (state.starts.facts.as_ref().and_then(|facts| facts.panes.get(&pane)), state.starts.rows.get(&pane)) else { return };
    // Another instance is another pane: what the last one was owed goes, and
    // nothing made for it carries over.
    let same = row.target.as_ref().is_some_and(|target| target.workspace == fact.workspace && target.instance == fact.instance);
    // A recovery is decided for the pane as it was: for the same pane, moved
    // since, it is the person's to bring back.
    let recovering = matches!(row.stage, Stage::Registry { .. } | Stage::Releasing { .. }) || matches!(row.debt, Some(Debt::StartAgain | Debt::Recovery { .. }));
    if same && matches!(row.debt, Some(Debt::Restart { pinned: true, .. })) {
        return restart_failed(state, pane);
    }
    if same && recovering && mode_of(&row.stage).is_some() {
        return give_up(state, pane);
    }
    // A fork's plan out for it, not taken yet — the pane short of it, not
    // placed — was made for it as it was: as one taken, the person chooses.
    let forked_plan = row.stage == Stage::Check
        && !matches!(row.debt, Some(Debt::Restart { .. }))
        && matches!(forked(state, pane), Some(Forked::Made { .. } | Forked::Bound { .. }));
    // A launch the page has is spent: the pane is decided anew.
    let stage = match &row.stage {
        _ if forked_plan => Stage::Held { cause: Hold::Choose { mode: PlanMode::Fork } },
        Stage::Held { .. } | Stage::Opening { .. } | Stage::Started { .. } | Stage::Registry { .. } | Stage::Releasing { .. } => Stage::Check,
        stage => again(stage, same.then_some(fact), chose(Some(row))),
    };
    // A new attempt, too: an ask about the last instance's finds nothing.
    if !same {
        let run = RunId(state.mint_op());
        if let Some(row) = state.starts.rows.get_mut(&pane) {
            row.debt = None;
            row.run = run;
        }
    }
    match stage {
        Stage::Held { cause } if same => hold(state, pane, cause),
        stage => reset(state, pane, |_| stage),
    }
}

/// The fork that seated the pane is taken back: what its seat owed is
/// dropped with what was begun.
fn forsake(state: &mut State, pane: PaneId) {
    if let Some(row) = state.starts.rows.get_mut(&pane).filter(|row| row.debt == Some(Debt::Seated)) {
        row.debt = None;
    }
    reset(state, pane, |_| Stage::Check);
}

/// The row's step is taken back and its start goes back to `to` its stage.
/// A step answered already, its operation still out — a conversation
/// cleared, waiting for the deck's save — stays: what it wrote is written.
fn reset(state: &mut State, pane: PaneId, to: impl FnOnce(&Stage) -> Stage) {
    let answered = |step: &OpId| state.ops.get(step).and_then(|op| op.sent.first()).is_some_and(|sent| sent.outcome.is_some());
    let keep = state.starts.rows.get(&pane).and_then(|row| row.step).filter(answered);
    let Some(row) = state.starts.rows.get_mut(&pane) else { return };
    let step = row.step.take().filter(|_| keep.is_none());
    row.step = keep;
    row.target = None;
    row.wait_seq = None;
    let held = permit_of(&row.stage);
    row.stage = to(&row.stage);
    if let Some(step) = step {
        super::finish(state, step);
    }
    if let Some(permit) = held {
        launch::release(state, permit);
    }
}

/// The start moves on by what its last step found. A hold that only a new
/// ask lifts, or a launch the page has, ends what the pane was owed; a
/// permit the start no longer holds goes back, and the measure asked under
/// it with it: an answer that comes anyway finds no step.
fn moved(state: &mut State, pane: PaneId, stage: Stage) {
    let Some(row) = state.starts.rows.get(&pane) else { return };
    let freed = permit_of(&row.stage).filter(|&permit| permit_of(&stage) != Some(permit));
    let under = |permit: PermitId| matches!(step_cmd(state, row), Some(Cmd::Measure { pass: Pass::After { permit: of }, .. }) if *of == permit);
    let measure = freed.filter(|&permit| under(permit)).and(row.step);
    let Some(row) = state.starts.rows.get_mut(&pane) else { return };
    if matches!(stage, Stage::Held { cause: Hold::MissingDir { .. } | Hold::WakeFailed { .. } | Hold::PutBackRefused { .. } } | Stage::Opening { handed: true, .. }) || given_up(&stage, row.debt) {
        row.debt = None;
    }
    row.stage = stage;
    if measure.is_some() {
        row.step = None;
    }
    if let Some(permit) = freed {
        launch::release(state, permit);
    }
    if let Some(step) = measure {
        super::finish(state, step);
    }
}

/// A pane whose wake from a suspension failed is suspended again, by the
/// machine: no one asked, so a refusal is the start's to hold.
fn put_back(state: &mut State, pane: PaneId) {
    let Some(workspace) = state.world.panes.get(&pane).map(|row| row.workspace.clone()) else { return };
    if super::capture::put_back(state, workspace, pane).is_some() {
        put_back_refused(state, pane);
    }
}

/// The pane could not be put back down: it stays as it is until it is
/// asked for again. Only the hold that asked for the put-back takes it — a
/// pane asked for since has moved on.
pub fn put_back_refused(state: &mut State, pane: PaneId) {
    let Some(row) = state.starts.rows.get_mut(&pane) else { return };
    // What failed stays said: the card of a pane left as it was tells why.
    let failed = match &row.stage {
        Stage::Held { cause: Hold::MissingDir { .. } } => WakeFailure::FolderGone,
        Stage::Held { cause: Hold::WakeFailed { failed } } => *failed,
        _ => return,
    };
    row.debt = None;
    row.stage = Stage::Held { cause: Hold::PutBackRefused { failed } };
}

/// The pane as `fact` has it, for the attempt `run`.
fn target_of(fact: &StartPane, pane: PaneId, run: RunId) -> StartTarget {
    StartTarget { workspace: fact.workspace.clone(), instance: fact.instance.clone(), pane, run, input: fact.input }
}

/// Send the pane's step as `id`, addressed to the pane as the facts have it
/// now: its marker and conversation expected, its folder where it runs.
fn issue(state: &mut State, pane: PaneId, id: OpId, next: &NextStart) {
    let Starts { facts, rows } = &mut state.starts;
    let facts = facts.as_ref().expect("decided on facts");
    let fact = &facts.panes[&pane];
    let row = rows.entry(pane).or_insert_with(|| StartRow::new(RunId(id), None));
    row.step = Some(id);
    row.asked_at = facts.seq;
    let target = target_of(fact, pane, row.run);
    row.target = Some(target.clone());
    let dir = || fact.cwd.clone().expect("placed in its folder");
    let cmd = match next {
        NextStart::SetWake(edit) => Cmd::SetWake { target, edit: *edit, expected: fact.idle.clone(), conversation: fact.conversation.clone() },
        NextStart::ProbeDir => Cmd::ProbeDir { target, dir: dir() },
        NextStart::Prepare(mode) => Cmd::PreparePlan { target, mode: mode.clone(), cwd: dir() },
        NextStart::Measure(pass) => {
            let (plan, _) = planned(&row.stage).expect("measured for a plan it holds");
            Cmd::Measure { target, plan, pass: *pass, epoch: fact.size_epoch }
        }
        // Handed over under its own id: the link to it is kept until the
        // launch is admitted or its open's outcome comes.
        NextStart::Open => {
            let Stage::Measured { plan, mode, permit, cols, rows: lines, epoch } = row.stage.clone() else { unreachable!("opened once measured") };
            let (owner, dir) = launch_target(pane, fact);
            row.stage = Stage::Opening { launch: Launch { open: CommandId { op: id, index: 0 }, plan, mode: mode.clone(), epoch }, permit: Some(permit), handed: false };
            // The PTY table can only reserve this launch's id after the
            // page receives OpenPane. Every id already observed (including
            // ended sessions) is therefore too old for this launch.
            let after_terminal = state.sessions.latest();
            Cmd::OpenPane { target, after_terminal, plan, mode, permit, owner, dir, cols, rows: lines, epoch }
        }
        NextStart::ReadRegistry => {
            let Stage::Registry { launch, .. } = &row.stage else { unreachable!("asked once its launch ended") };
            let PlanMode::Resume { source, .. } = &launch.mode else { unreachable!("asked of a conversation carried on") };
            Cmd::ReadRegistry { target, open: launch.open, source: source.clone() }
        }
        // Only while the slot is still the replaced launch's.
        NextStart::Retire | NextStart::Release => {
            let Stage::Releasing { previous, .. } = &row.stage else { unreachable!("let go of once replaced") };
            let (workspace, expected_open) = (fact.workspace.clone(), Some(*previous));
            match next {
                NextStart::Retire => Cmd::Retire { workspace, pane, expected_open },
                _ => Cmd::Release { workspace, pane, in_place: true, expected_open },
            }
        }
        NextStart::Wait | NextStart::Cancel | NextStart::Drop | NextStart::PutBack | NextStart::BeginFresh | NextStart::Lease | NextStart::Move(_) => unreachable!("not a command: {next:?}"),
    };
    let op = Op { workspace: fact.workspace.clone(), ask: None, book: None, sent: vec![Sent::new(cmd)], kind: Kind::Start { pane, run: row.run }, owed: false };
    state.ops.insert(id, op);
}

/// A step's answer, taken once: the row it is still the step of moves on.
/// A write taken waits to be seen in the facts; what was found or made is
/// kept for the next pass to read; a step not carried out, its target
/// changed since, waits for the facts that show the change; one refused —
/// or answered as no such step answers — is not asked again on the facts it
/// was decided on, a wake it refused is dropped, and a pane that could not
/// be put back down is held. A step no longer its row's moves nothing.
pub fn step_answered(state: &mut State, id: OpId) {
    let Some(op) = state.ops.get(&id) else { return };
    let (Kind::Start { pane, .. }, Some(sent)) = (&op.kind, op.sent.first()) else { return };
    let Some(outcome) = sent.outcome.clone() else { return };
    let cmd = sent.cmd.clone();
    let pane = *pane;
    let fact = state.starts.facts.as_ref().and_then(|facts| facts.panes.get(&pane)).cloned();
    let held = held_down(&Reading::live(state), pane).is_some();
    let taken = state.starts.facts.as_ref().map_or(0, |facts| facts.seq);
    let Some(row) = state.starts.rows.get_mut(&pane).filter(|row| row.step == Some(id)) else { return };
    let mut after = Registered::Kept;
    row.step = None;
    match (&cmd, outcome) {
        (Cmd::Measure { plan, pass, epoch, .. }, outcome) => {
            if let Some(permit) = measured(row, *plan, *pass, *epoch, outcome, &state.permits) {
                launch::release(state, permit);
            }
        }
        (Cmd::OpenPane { .. }, outcome) => {
            if let Some(permit) = opened(row, CommandId { op: id, index: 0 }, outcome) {
                launch::release(state, permit);
            }
        }
        // A recovery's step told the pane moved, with no newer facts to show
        // it: whatever moved is not in them, and asking again would meet the
        // same.
        (_, Outcome::Start { result: StartResult::Stale { seq } }) if seq <= taken && matches!(row.stage, Stage::Registry { .. } | Stage::Releasing { .. }) => after = Registered::GiveUp,
        (_, Outcome::Start { result: StartResult::Stale { seq } }) => row.wait_seq = Some(seq),
        (Cmd::SetWake { edit, .. }, Outcome::Applied { revision } | Outcome::Unchanged { revision }) => {
            row.pending_edit = Some(*edit);
            row.need_rev = revision;
            // A conversation cleared holds the start until the deck is saved:
            // carried on from disk, the old one would come back.
            if *edit == WakeEdit::ClearConversation {
                row.step = Some(id);
            }
        }
        (Cmd::ProbeDir { .. }, Outcome::Start { result: StartResult::Probed { result } }) => row.stage = Stage::ProbeDone { result },
        // Refused, or answered as no look answers: a look that failed.
        (Cmd::ProbeDir { .. }, _) => row.stage = Stage::ProbeDone { result: ProbeResult::Fault },
        (Cmd::PreparePlan { mode, .. }, Outcome::Start { result: StartResult::Prepared { result } }) => {
            // A plan kept under another command's name is none of this one's.
            let by = CommandId { op: id, index: 0 };
            let result = match result {
                PlanResult::Ready { plan } if plan != by => PlanResult::Failed,
                result => result,
            };
            row.stage = Stage::Prepared { mode: mode.clone(), result, by: Some(by) };
        }
        // Refused, or answered as no build answers: a build that failed.
        (Cmd::PreparePlan { mode, .. }, _) => row.stage = Stage::Prepared { mode: mode.clone(), result: PlanResult::Failed, by: Some(CommandId { op: id, index: 0 }) },
        (Cmd::SetWake { edit: WakeEdit::FailWake, .. }, Outcome::Rejected { .. }) => put_back_refused(state, pane),
        // Not read is not known: the conversation is kept.
        (Cmd::ReadRegistry { .. }, outcome) => {
            let result = match outcome {
                Outcome::Start { result: StartResult::Registry { result } } => result,
                _ => RegistryResult::Unknown,
            };
            after = registered(row, fact.as_ref(), held, result);
        }
        (Cmd::Retire { .. }, Outcome::Applied { .. } | Outcome::Unchanged { .. }) => {
            if let Stage::Releasing { retired, .. } = &mut row.stage {
                *retired = true;
            }
        }
        // Let go of: an empty slot shown — now, or once the facts follow —
        // is the replacement's.
        (Cmd::Release { .. }, Outcome::Applied { .. } | Outcome::Unchanged { .. }) => {
            if let Stage::Releasing { released, .. } = &mut row.stage {
                *released = true;
            }
        }
        // Refused by its owner: the slot is not the old launch's any more.
        (Cmd::Retire { .. } | Cmd::Release { .. }, _) => after = Registered::GiveUp,
        (cmd, _) => {
            row.wait_seq = Some(row.asked_at.saturating_add(1));
            if matches!(cmd, Cmd::SetWake { edit: WakeEdit::BeginManual, .. }) && row.debt == Some(Debt::Manual) {
                row.debt = None;
            }
        }
    }
    match after {
        Registered::Kept => {}
        Registered::Replace(replacement) => replace(state, pane, replacement),
        Registered::GiveUp => give_up(state, pane),
    }
}

/// What a recovery's step leaves to do once it is taken.
enum Registered {
    Kept,
    Replace(Replacement),
    /// The attempt cannot go on: see [`give_up`].
    GiveUp,
}

/// A launch to replace: `previous`, back to `source`, for the pane as its
/// inputs were, `input` — by a plan made `next`'s way.
struct Replacement {
    previous: CommandId,
    source: SessionKey,
    input: u32,
    next: PlanMode,
}

/// The registry's word on the conversation the pane's ended launch came
/// back to, taken for the pane as it was asked about. A conversation that
/// may be in use elsewhere, or one not known, keeps the pane down for the
/// person. A free conversation, or one without a registry, can be tried
/// once more. Read while the pane is being taken down, it is asked again if
/// that is undone; the pane moved since, or its slot another launch's —
/// see [`stands`] — the attempt is given up, whatever the registry says.
fn registered(row: &mut StartRow, fact: Option<&StartPane>, held: bool, result: RegistryResult) -> Registered {
    let Stage::Registry { launch, input } = &row.stage else { return Registered::Kept };
    let PlanMode::Resume { source, origin, retry: false } = launch.mode.clone() else { return Registered::Kept };
    if held {
        return Registered::Kept;
    }
    let same = |fact: &&StartPane| row.target.as_ref().is_some_and(|target| target.workspace == fact.workspace && target.instance == fact.instance);
    if !fact.filter(same).is_some_and(|fact| stands(row, fact)) {
        return Registered::GiveUp;
    }
    let (previous, input) = (launch.open, *input);
    let next = match result {
        RegistryResult::Live | RegistryResult::Unknown => {
            row.stage = Stage::Held { cause: Hold::Occupied { registry: result, dismissed: false } };
            return Registered::Kept;
        }
        RegistryResult::Free | RegistryResult::NoRegistry => PlanMode::Resume { source: source.clone(), origin, retry: true },
    };
    Registered::Replace(Replacement { previous, source, input, next })
}

/// The pane's launch is replaced: a new attempt, owed by its recovery — off
/// screen too — lets go of the old launch's slot, then is made its way.
fn replace(state: &mut State, pane: PaneId, replacement: Replacement) {
    let run = RunId(state.mint_op());
    let Replacement { previous, source, input, next } = replacement;
    if let Some(row) = state.starts.rows.get_mut(&pane) {
        row.run = run;
        row.debt = Some(Debt::Recovery { previous });
        row.stage = Stage::Releasing { previous, source: Some(source), input, next, retired: false, released: false };
    }
}

/// The page saw a pane's process end, and is told what the machine makes
/// of it: see [`taken_up`].
pub fn exit_observed(state: &mut State, ask: AskId, report: ExitReport, fx: &mut Fx) {
    let action = taken_up(state, &report);
    fx.answer(ask, Answer::ExitObserved { action });
}

/// An exit of the launch the pane has now — its attempt, its open — that
/// came back to the pane's conversation and ended without a word of its own
/// is taken up: one the person asked for, failed — a code or a signal — is
/// asked for once more; one a restore brought back has the registry asked
/// first. Anything else is left to the page: no conversation carried on, a
/// fork's, a word said since it opened, a clean exit or a second failure of
/// one the person asked for, an older launch, one stopped. The same exit
/// said again is answered as it was; a report of another is neither taken
/// nor kept.
fn taken_up(state: &mut State, report: &ExitReport) -> ExitAction {
    let pane = report.pane;
    let Some(row) = state.starts.rows.get(&pane) else { return ExitAction::Leave };
    if let Some(exit) = row.exits.iter().find(|exit| exit.workspace == report.workspace && exit.run == report.run && exit.open == report.open) {
        return exit.action;
    }
    let Some(fact) = state.starts.facts.as_ref().and_then(|facts| facts.panes.get(&pane)).filter(|fact| fact.workspace == report.workspace) else {
        return ExitAction::Leave;
    };
    let named = row.target.as_ref().is_some_and(|target| target.workspace == fact.workspace && target.instance == fact.instance);
    let Stage::Started { launch, .. } = &row.stage else { return ExitAction::Leave };
    if !named || row.run != report.run || launch.open != report.open {
        return ExitAction::Leave;
    }
    let way = recovery(launch, report, fact);
    let (launch, input) = (launch.clone(), fact.input);
    let action = if way.is_some() { ExitAction::Handled } else { ExitAction::Leave };
    match (way, source_of(&launch)) {
        (Some(TakeUp::Again(next)), Some(source)) => {
            let replacement = Replacement { previous: launch.open, source: source.clone(), input, next };
            replace(state, pane, replacement);
        }
        (Some(TakeUp::Ask), _) => {
            if let Some(row) = state.starts.rows.get_mut(&pane) {
                row.stage = Stage::Registry { launch, input };
            }
        }
        _ => {}
    }
    if let Some(row) = state.starts.rows.get_mut(&pane) {
        row.exits.push(Exit { workspace: report.workspace.clone(), run: report.run, open: report.open, action });
    }
    action
}

/// How an exit is taken up.
enum TakeUp {
    /// The registry is asked first.
    Ask,
    /// Asked for once more, the plan made this way.
    Again(PlanMode),
}

/// Whether an exit of `launch` is taken up, and how.
fn recovery(launch: &Launch, report: &ExitReport, fact: &StartPane) -> Option<TakeUp> {
    let PlanMode::Resume { source, origin, retry } = &launch.mode else { return None };
    // A word of its own said since it opened: it ran.
    if *retry || report.postbacks > report.postback_mark || fact.conversation.as_ref() != Some(source) {
        return None;
    }
    match origin {
        WakeOrigin::Restore => Some(TakeUp::Ask),
        WakeOrigin::Manual if report.code == Some(0) => None,
        WakeOrigin::Manual => Some(TakeUp::Again(PlanMode::Resume { source: source.clone(), origin: WakeOrigin::Manual, retry: true })),
    }
}

/// The answer to a measure of the pane's first size, as of its size inputs
/// numbered `epoch`. Before its permit, a size known for that epoch lets it
/// be let in; under its permit — still out — a size known for that epoch is
/// the one it opens at, and one lapsed starts it over from the first. Not
/// carried out, it waits for the facts that show why — under its permit,
/// the permit going back and the start over from the first. Anything else —
/// not known yet, not read, for another epoch, refused — waits for its size
/// inputs to move, its permit going back. A measure of a plan or a permit
/// the start has left moves nothing. The permit it frees.
fn measured(row: &mut StartRow, plan: CommandId, pass: Pass, epoch: u32, outcome: Outcome, permits: &BTreeMap<PermitId, Permit>) -> Option<PermitId> {
    let (at, mode) = planned(&row.stage)?;
    let mode = mode.clone();
    let held = permit_of(&row.stage);
    let ours = at == plan
        && match pass {
            Pass::Before => held.is_none(),
            Pass::After { permit } => matches!(row.stage, Stage::Leased { .. }) && held == Some(permit),
        };
    if !ours {
        return None;
    }
    let grid = match outcome {
        Outcome::Start { result: StartResult::Stale { seq } } => {
            row.wait_seq = Some(seq);
            held?;
            row.stage = Stage::Built { plan, mode };
            return held;
        }
        Outcome::Start { result: StartResult::Measured { result: MeasureResult::Grid { cols, rows, epoch: measured } } } if measured == epoch => Some((cols, rows)),
        _ => None,
    };
    row.stage = match (pass, grid) {
        (Pass::Before, Some(_)) => Stage::Sized { plan, mode, epoch },
        (Pass::After { permit }, Some((cols, rows))) if permits.contains_key(&permit) => Stage::Measured { plan, mode, permit, cols, rows, epoch },
        (Pass::After { .. }, Some(_)) => Stage::Built { plan, mode },
        (_, None) => Stage::WaitSize { plan, mode, epoch },
    };
    held.filter(|_| permit_of(&row.stage).is_none())
}

/// The answer to the open of the launch `open`: the page has it — the pane
/// is owed nothing more; it was not carried out — a refusal proven before
/// the page had it: measured anew from the first; or it was refused — not
/// opened again by itself. Admitted, or shown by its slot, its answer only
/// confirms what is known. The permit it frees.
fn opened(row: &mut StartRow, open: CommandId, outcome: Outcome) -> Option<PermitId> {
    let Stage::Opening { launch, permit, handed: false } = &row.stage else { return None };
    if launch.open != open {
        return None;
    }
    let freed = *permit;
    let (next, freed) = match outcome {
        Outcome::Start { result: StartResult::HandedOff { open: handed } } if handed == open => {
            (Stage::Opening { launch: launch.clone(), permit: *permit, handed: true }, None)
        }
        Outcome::Start { result: StartResult::Stale { seq } } => {
            row.wait_seq = Some(seq);
            // Not carried out: owed a fresh start, it begins anew — its
            // conversation let go of first, were it still held.
            let fresh = matches!(row.debt, Some(Debt::Restart { mode: RestartMode::Fresh, .. }));
            (if fresh { Stage::Check } else { Stage::Built { plan: launch.plan, mode: launch.mode.clone() } }, freed)
        }
        _ => (Stage::Held { cause: Hold::OpenFailed }, freed),
    };
    if matches!(next, Stage::Opening { .. } | Stage::Held { .. }) {
        row.debt = None;
    }
    row.stage = next;
    freed
}

/// The panes a seat's answer names, when it is a seat's: some of the ones
/// its command adds, each once (`Err`: the names that are not).
pub fn seat(cmd: &Cmd, outcome: &Outcome) -> Option<Result<Vec<PaneId>, Vec<PaneId>>> {
    let Outcome::Seated { panes, .. } = outcome else { return None };
    let added: BTreeSet<PaneId> = match cmd {
        Cmd::AddPane { pane, .. } => BTreeSet::from([*pane]),
        Cmd::AddTeam { members, .. } => members.iter().map(|member| member.pane).collect(),
        // A command that seats nobody: no seat's answer fits it.
        _ => return Some(Err(panes.clone())),
    };
    let mut named = BTreeSet::new();
    let stray: Vec<PaneId> = panes.iter().copied().filter(|pane| !added.contains(pane) || !named.insert(*pane)).collect();
    Some(if stray.is_empty() { Ok(panes.clone()) } else { Err(stray) })
}

/// Each pane the seat of operation `op` wrote, at `revision`, is owed its
/// start, once — with the plan the operation makes for it, when it makes
/// one: a pane already on its way keeps its own attempt.
pub fn seated(state: &mut State, op: OpId, panes: Vec<PaneId>, revision: Option<Revision>) {
    if state.starts.facts.is_none() {
        return;
    }
    for pane in panes {
        let stage = prepared_by(state, op, pane).unwrap_or_default();
        state.starts.rows.entry(pane).or_insert_with(|| StartRow { need_rev: revision, stage, ..StartRow::new(RunId(op), Some(Debt::Seated)) });
    }
}

/// Panes a teardown takes down — closed, archived, suspended — are owed
/// nothing more, and their steps are taken back.
pub fn stopping(state: &mut State, panes: &[PaneId]) {
    for pane in panes {
        let row = state.starts.rows.remove(pane);
        withdraw(state, row);
    }
}

/// A wake asked for already — by name, or anew by a restart or a start
/// fresh, its way kept — by the id an ask joining it is told; not one held
/// by a refusal: asking again is asking anew.
pub fn asked(state: &State, pane: PaneId) -> Option<OpId> {
    state.starts.rows.get(&pane).filter(|row| asked_by_the_person(row)).map(StartRow::joined)
}

/// A suspended pane asked for by name: its resume is the attempt.
pub fn resuming(state: &mut State, pane: PaneId, run: RunId) {
    if state.starts.facts.is_some() {
        let row = state.starts.rows.insert(pane, StartRow::new(run, Some(Debt::Manual)));
        withdraw(state, row);
    }
}

/// Whether a pane a start fresh moved may still rise by it: taken down by
/// nothing — a suspended one is resumed. Its hold for the folder it left
/// goes either way.
pub fn rises_moved(state: &mut State, pane: PaneId) -> bool {
    if state.starts.rows.get(&pane).is_some_and(|row| matches!(row.stage, Stage::Held { cause: Hold::MissingDir { .. } })) {
        let row = state.starts.rows.remove(&pane);
        withdraw(state, row);
    }
    matches!(held_down(&Reading::live(state), pane), None | Some(Cause::Suspended))
}

/// A pane the start fresh `by` moved, asked up by that same ask: owed its
/// start anew by the person — its conversation let go of first if the move
/// kept it — and read only from the facts that show the move, at
/// `revision`. A suspended one comes up by `resume`, its attempt. One coming
/// up already — by the person's ask, or on its own short of a hold; by that
/// resume, for a suspended one — goes on as it is if fresh, else keeps that
/// attempt, begun again fresh, on facts as new as it waited for, were it
/// held by a refusal; any other is a new attempt, the resume's or the
/// move's. A launch asked before the
/// move — none is while it is unanswered — goes on as it is, owed the start
/// fresh until the page has it: refused before, it begins anew fresh. A
/// pane neither down nor coming up so is owed nothing: a live one is not
/// started twice.
pub fn relocated(state: &mut State, pane: PaneId, resume: Option<RunId>, by: OpId, revision: Option<Revision>) {
    if let Some(row) = state.starts.rows.get_mut(&pane).filter(|row| matches!(row.stage, Stage::Opening { .. } | Stage::Started { .. })) {
        if matches!(row.stage, Stage::Opening { handed: false, .. }) {
            row.debt = Some(Debt::Restart { pinned: false, by, mode: RestartMode::Fresh });
            row.need_rev = row.need_rev.max(revision);
        }
        return;
    }
    let down = state.starts.facts.as_ref().and_then(|facts| facts.panes.get(&pane)).is_some_and(|fact| fact.idle != StartIdle::Ready);
    let fresh = |row: &StartRow| matches!(row.debt, Some(Debt::Restart { mode: RestartMode::Fresh, .. }));
    let under_way = |row: &StartRow| by_the_person(row) || !matches!(row.stage, Stage::Held { .. } | Stage::Registry { .. } | Stage::Releasing { .. });
    let asked = state.starts.rows.get_mut(&pane).filter(|row| under_way(row) && resume.is_none_or(|run| row.run == run));
    let (run, need_rev, wait_seq) = match asked {
        Some(row) if fresh(row) => {
            row.need_rev = row.need_rev.max(revision);
            return;
        }
        Some(row) => (row.run, row.need_rev.max(revision), row.wait_seq),
        None if down => (resume.unwrap_or(RunId(by)), revision, None),
        None => return,
    };
    let debt = Debt::Restart { pinned: false, by, mode: RestartMode::Fresh };
    let row = state.starts.rows.insert(pane, StartRow { need_rev, wait_seq, ..StartRow::new(run, Some(debt)) });
    withdraw(state, row);
}

/// A move the person asked for the pane is not answered yet, nor outrun: it
/// may begin the pane anew.
pub(super) fn moving(state: &State, pane: PaneId) -> bool {
    state.ops.values().any(|op| op.ask.is_some() && matches!(&op.kind, Kind::Relocate(relocate) if relocate.pane == pane && !relocate.outrun))
}

/// Asked up by the person — by name, or anew — and not held by a refusal.
fn asked_by_the_person(row: &StartRow) -> bool {
    by_the_person(row) && row.wait_seq.is_none() && !matches!(row.stage, Stage::Held { .. })
}

/// Asked up by the person — by name, or anew.
fn by_the_person(row: &StartRow) -> bool {
    matches!(row.debt, Some(Debt::Manual | Debt::StartAgain | Debt::Restart { .. }))
}

/// A resume over: refused, the wake it was is dropped.
pub fn resumed(state: &mut State, run: RunId, refused: bool) {
    if refused {
        state.starts.rows.retain(|_, row| row.run != run);
    }
}

/// Only replace the debt created for the live process we just stopped.
/// An assignment made while down leaves the pane down.
pub fn reassigned(state: &mut State, pane: PaneId, by: OpId, revision: Option<Revision>) {
    if let Some(row) = state.starts.rows.get_mut(&pane).filter(|row| row.run == RunId(by)) {
        row.debt = Some(Debt::Restart { pinned: false, by, mode: RestartMode::Fresh });
        row.need_rev = row.need_rev.max(revision);
    }
}

/// A restart accepted: the pane is owed its start back, a new attempt — the
/// one it replaces moves nothing more.
pub fn restarted(state: &mut State, pane: PaneId, by: OpId, mode: RestartMode, target: Option<&RestartTarget>) {
    if state.starts.facts.is_some() {
        let mut next = StartRow::new(RunId(by), Some(Debt::Restart { pinned: target.is_some(), by, mode }));
        if let Some(target) = target {
            let fact = &state.starts.facts.as_ref().expect("checked facts").panes[&pane];
            next.target = Some(target_of(fact, pane, next.run));
            if mode == RestartMode::Resume {
                let source = target.conversation.clone().expect("validated resume");
                next.stage = Stage::Build { mode: PlanMode::Resume { source, origin: WakeOrigin::Manual, retry: false } };
            }
        }
        let row = state.starts.rows.insert(pane, next);
        withdraw(state, row);
    }
}

pub(super) fn restart_failed(state: &mut State, pane: PaneId) {
    let Some(row) = state.starts.rows.get_mut(&pane) else { return };
    if !matches!(row.debt, Some(Debt::Restart { pinned: true, .. })) {
        return;
    }
    let fact = state.starts.facts.as_ref().and_then(|facts| facts.panes.get(&pane));
    let mode = mode_of(&row.stage).cloned().unwrap_or_else(|| fact.map_or(PlanMode::Fresh { choice: None }, fresh));
    row.debt = None;
    hold(state, pane, Hold::Choose { mode });
}

/// The step a new ask sends for the pane as `row` leaves it, if it sends one
/// now: the ask is told its id.
fn ask_step(state: &mut State, pane: PaneId, row: StartRow, decision: &Decision) -> Option<OpId> {
    if !decision.next.sends() {
        return None;
    }
    let id = state.mint_op();
    state.starts.rows.insert(pane, row);
    issue(state, pane, id, &decision.next);
    Some(id)
}

/// A hold only the person lifts, by a choice: it keeps its pane down for
/// them whatever its slot shows — a conversation that may be in use
/// elsewhere, a plan to choose anew, a failed plan nothing here makes again.
/// One that can be made again is offered only where the retry would be
/// taken: read after the slot and the sessions, see [`prepare`].
fn for_the_person(row: &StartRow, fact: &StartPane) -> Option<Cause> {
    match &row.stage {
        Stage::Held { cause: Hold::PlanFailed { mode, .. } } if retried(row, mode, Some(fact)).is_none() => Some(Cause::Choose),
        Stage::Held { cause: Hold::Choose { .. } } => Some(Cause::Choose),
        Stage::Held { cause: Hold::Occupied { dismissed: false, .. } } => Some(Cause::Occupied),
        Stage::Held { cause: Hold::Occupied { dismissed: true, .. } } => Some(Cause::Exited),
        _ => None,
    }
}

/// Where a plan that failed, made `mode`'s way, starts from when the person
/// asks for it again — none when nothing here makes it again. Built for the
/// pane as it is now, its way only while it still fits; a conversation
/// chosen by name and gone waits for a new choice, and so does a
/// recovery's whose pane moved since its plan failed.
fn retried(row: &StartRow, mode: &PlanMode, fact: Option<&StartPane>) -> Option<Stage> {
    let failed_for = |fact: &StartPane| row.target.as_ref().is_some_and(|target| target.input == fact.input);
    if matches!(row.debt, Some(Debt::StartAgain | Debt::Restart { pinned: true, .. } | Debt::Recovery { .. })) && !fact.is_some_and(failed_for) {
        return None;
    }
    match (fact.is_some_and(|fact| fits(mode, fact)), chose(Some(row))) {
        (true, _) => Some(Stage::Build { mode: mode.clone() }),
        (false, true) => None,
        (false, false) => Some(Stage::Check),
    }
}

/// A wait no ask is told an id for: why, as the ask is refused.
fn refusal_of(cause: Cause) -> Refusal {
    match cause {
        Cause::SessionsDown => Refusal::SessionsDown,
        Cause::Gone => Refusal::NotFound,
        Cause::AgentUnavailable => Refusal::AgentUnavailable,
        Cause::Creating | Cause::ProvisionFailed => Refusal::Provisioning,
        _ => Refusal::Busy,
    }
}

/// The person asks for a pane that is not suspended by name: it is owed a
/// start by request, and marked asked for when its marker does not say so
/// yet. Taken only with a real id to tell: the step it sends — or the one
/// out already — or, the marker reading asked for already, the operation the
/// pane's attempt began with. A wake with neither — one that could only
/// wait, or a pane whose attempt this run never saw begin — is refused: no
/// id is handed out that no work stands behind. What held the pane after a
/// wake that failed holds it no more.
pub(super) fn wake(state: &mut State, pane: PaneId) -> Result<OpId, Refusal> {
    let Woken { row, decision, joined } = woken(&Reading::live(state), pane, None)?;
    let op = match ask_step(state, pane, row.clone(), &decision) {
        Some(op) => op,
        None => {
            let Some(op) = joined else { unreachable!("a wake that would only wait is refused") };
            state.starts.rows.insert(pane, row);
            op
        }
    };
    Ok(op)
}

/// What a wake by name would leave the pane's start with: its row, the one
/// thing to do for it, and — when that sends nothing — the id the ask is
/// told; or why it is refused. Read, nothing changed.
pub(super) struct Woken {
    row: StartRow,
    decision: Decision,
    joined: Option<OpId>,
}

/// A finished launch owns a slot until both owners release that exact
/// open. An explicit Start joins this new run while the old slot retires.
fn start_again(read: &Reading, pane: PaneId, fact: &StartPane) -> Result<Woken, Refusal> {
    let state = read.state;
    let facts = state.starts.facts.as_ref().ok_or(Refusal::Busy)?;
    if !facts.context_ready || !facts.catalog_ready || launch::pane_busy(state, &launch_owner(pane, fact)) {
        return Err(Refusal::Busy);
    }
    if !fact.available {
        return Err(Refusal::AgentUnavailable);
    }
    let known = state.starts.rows.get(&pane);
    if known.is_some_and(|row| row.step.is_some() || row.target.as_ref().is_some_and(|target| {
        target.workspace != fact.workspace || target.instance != fact.instance
    }) || for_the_person(row, fact).is_some() || !matches!(row.stage,
        Stage::Started { .. } | Stage::Held { cause: Hold::OpenFailed | Hold::PlanFailed { .. } })) {
        return Err(Refusal::Busy);
    }
    let next = match &fact.conversation {
        Some(source) if !fact.remote && fact.supports_resume && source.agent == fact.agent && !source.session.is_empty() => PlanMode::Resume {
            source: source.clone(), origin: WakeOrigin::Manual, retry: false,
        },
        None if !fact.bound => fresh(fact),
        _ => return Err(Refusal::Busy),
    };
    let run = RunId(OpId(state.next.op.upcoming()));
    let mut row = StartRow::new(run, Some(Debt::StartAgain));
    row.target = Some(target_of(fact, pane, run));
    row.stage = match fact.slot {
        Slot::Exited { open, .. } | Slot::Failed { open } => {
            if known.is_some_and(|row| matches!(&row.stage, Stage::Started { launch, .. } if launch.open != open)) {
                return Err(Refusal::Busy);
            }
            Stage::Releasing { previous: open, source: fact.conversation.clone(), input: fact.input, next, retired: false, released: false }
        }
        Slot::Empty if known.is_some_and(|row| matches!(row.stage, Stage::Held { cause: Hold::OpenFailed | Hold::PlanFailed { .. } })) => Stage::Build { mode: next },
        _ => return Err(Refusal::Busy),
    };
    let decision = judge(read, pane, Some(&row));
    if !decision.next.sends() {
        return Err(refusal_of(decision.cause));
    }
    Ok(Woken { row, decision, joined: None })
}

/// See [`wake`]: what it would do, or why it is refused.
pub(super) fn woken(read: &Reading, pane: PaneId, known_status: Option<AgentLifecycle>) -> Result<Woken, Refusal> {
    let state = read.state;
    let Some(fact) = state.starts.facts.as_ref().and_then(|facts| facts.panes.get(&pane)) else { return Err(Refusal::Busy) };
    if fact.idle == StartIdle::Ready {
        if let Some(held) = held_down(read, pane) {
            return Err(refusal_of(held));
        }
        return match known_status.or_else(|| current_status(read, pane)) {
            Some(AgentLifecycle::Exited | AgentLifecycle::FailedToStart) => start_again(read, pane, fact),
            _ => Err(Refusal::AlreadyUp),
        };
    }
    let written = matches!(fact.idle, StartIdle::Waking { origin: WakeOrigin::Manual, .. });
    // A new explicit ask: a refusal it met before no longer holds it. A
    // pane on its way keeps its attempt, and the way the person asked it up
    // anew — a restart's, a start fresh's; a new one is numbered by its
    // first step.
    let next = RunId(OpId(state.next.op.upcoming()));
    let known = state.starts.rows.get(&pane).cloned();
    let attempt = known.as_ref().map(|row| row.run);
    let debt = known.as_ref().and_then(|row| row.debt).filter(|debt| matches!(debt, Debt::Restart { .. })).unwrap_or(Debt::Manual);
    let mut row = StartRow { debt: Some(debt), wait_seq: None, ..known.unwrap_or_else(|| StartRow::new(next, None)) };
    if matches!(row.stage, Stage::Held { .. }) {
        row.stage = Stage::Check;
        row.target = None;
    }
    let decision = judge(read, pane, Some(&row));
    let joined = match (row.step, attempt) {
        (Some(step), _) => Some(step),
        (None, Some(run)) if written => Some(run.0),
        (None, _) => None,
    };
    if !decision.next.sends() && joined.is_none() {
        return Err(refusal_of(decision.cause));
    }
    Ok(Woken { row, decision, joined })
}

/// The person asks again for the plan of the attempt `run` whose build
/// `failed_build` failed: built again, as before — for the pane as it is
/// now, and its way only while that way still fits it. Asked while a step
/// of that attempt is out, the ask joins it; any other attempt — the last
/// instance's among them — one not held by its failed plan, one whose plan a
/// later build failed, one held for a new choice, or a conversation chosen
/// by name that the pane no longer has, is not found.
pub fn retry_plan(state: &mut State, ask: AskId, pane: PaneId, run: RunId, failed_build: Option<CommandId>, fx: &mut Fx) {
    let Some(known) = state.starts.rows.get(&pane).filter(|row| row.run == run).cloned() else {
        return fx.answer(ask, Answer::refused(Refusal::NotFound));
    };
    if let Some(step) = known.step {
        return fx.answer(ask, Answer::Accepted { op: step, minted: Minted::default() });
    }
    // Only the failure its card showed: a click on a card a later build of
    // the same attempt failed since asks for nothing.
    let Stage::Held { cause: Hold::PlanFailed { mode, by } } = &known.stage else {
        return fx.answer(ask, Answer::refused(Refusal::NotFound));
    };
    if *by != failed_build {
        return fx.answer(ask, Answer::refused(Refusal::NotFound));
    }
    let fact = state.starts.facts.as_ref().and_then(|facts| facts.panes.get(&pane));
    let Some(stage) = retried(&known, mode, fact) else {
        return fx.answer(ask, Answer::refused(Refusal::NotFound));
    };
    let row = StartRow { stage, target: None, wait_seq: None, ..known.clone() };
    let decision = judge(&Reading::live(state), pane, Some(&row));
    match ask_step(state, pane, row, &decision) {
        Some(op) => fx.answer(ask, Answer::Accepted { op, minted: Minted::default() }),
        None => fx.answer(ask, Answer::refused(refusal_of(decision.cause))),
    }
}

/// The person closes the offer the attempt `run` shows for a conversation
/// that may be in use elsewhere: the pane stays held down — nothing starts
/// it but a new choice of theirs — and the offer is no longer shown. Closed
/// again, it is as it was; any other attempt, or one with no such offer, is
/// not found.
pub fn dismiss_occupied(state: &mut State, ask: AskId, pane: PaneId, run: RunId, fx: &mut Fx) {
    let Some(row) = state.starts.rows.get_mut(&pane).filter(|row| row.run == run) else {
        return fx.answer(ask, Answer::refused(Refusal::NotFound));
    };
    let Stage::Held { cause: Hold::Occupied { dismissed, .. } } = &mut row.stage else {
        return fx.answer(ask, Answer::refused(Refusal::NotFound));
    };
    *dismissed = true;
    let op = state.mint_op();
    fx.answer(ask, Answer::Accepted { op, minted: Minted::default() });
}
