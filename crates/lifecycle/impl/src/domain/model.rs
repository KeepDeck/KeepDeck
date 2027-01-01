//! What the lifecycle is asked to do, what it answers, the consent a
//! destructive operation carries, and what each teardown does.

use crate::domain::command::{Revision, Why};
use crate::domain::machine::start::RestartTarget;
use crate::domain::dir::Dir;
use crate::domain::ids::{AttemptId, CommandId, OpId, PaneId, PermitId, TeamId, WorkspaceId};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// A row the deck owns — a workspace, a team or a pane as the deck spells it —
/// carried verbatim. The lifecycle never reads it: the deck's applicator
/// builds its row from it, with the ids the machine gave.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "lifecycle/", type = "unknown")]
pub struct Draft(pub serde_json::Value);

/// Observation for a single role change. Never used as the pane's lifecycle.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub enum SeatActivity { Started, Ready, Working, Waiting, Done, Failed }

/// A role change is authorized by the catalog before stopping and checked
/// again at the deck write. Only the exact process seen idle may be stopped.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub struct Assignment {
    pub caller: PaneId,
    pub from: String,
    pub from_role_id: Option<String>,
    pub role: String,
    pub terminal: Option<keepdeck_lifecycle_api::SessionId>,
    pub activity: Option<SeatActivity>,
}

/// A new worktree's folder and branch.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "lifecycle/")]
pub struct Place {
    pub path: Dir,
    pub branch: String,
}

/// Where a team starts new sessions.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub enum Site {
    /// The workspace's own folder.
    Root,
    /// A folder that is there: a worktree, or a plain directory to attach to.
    Existing { cwd: Dir },
    Checked {
        checked: Box<super::machine::queries::CheckedTeamTarget>,
        users: Vec<super::machine::queries::LocationUser>,
        share: bool,
    },
    /// A new worktree. The machine gives the place; a place typed by hand is
    /// checked by the same rule. `base` absent: the repository's HEAD.
    /// `source` absent: the project's only folder.
    New {
        place: Option<Place>,
        base: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        source: Option<TreeSource>,
    },
}

/// The project folder whose repository a new worktree is made from, as the
/// place hint showed it. The caller hands it back unchanged.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub struct TreeSource {
    pub instance: String,
    pub folder_id: String,
    /// Opaque: the folder's path and the repository found there.
    pub checkout: String,
}

/// A recorded conversation: which agent, and its id in that agent's store.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, TS)]
#[ts(export, export_to = "lifecycle/")]
pub struct SessionKey {
    pub agent: String,
    pub session: String,
}

/// How a recorded conversation continues in a new pane.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub enum Continuation {
    /// The same conversation, in the folder it was recorded in.
    Resume,
    /// A copy, carried into the target team's folder by the plugin's hook.
    Fork,
}

/// How a restarted pane comes back: on the conversation it holds, or fresh,
/// its conversation let go. A fresh start must be explicit.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub enum RestartMode {
    Fresh,
    #[default]
    Resume,
}

/// One attempt to bring a pane up: the number of the operation that began
/// it — a seat, a resume, a restart — or of its first step of its own. A
/// new attempt is a new number: an answer for an older one moves nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, TS)]
#[ts(export, export_to = "lifecycle/", type = "number")]
pub struct RunId(pub OpId);

/// What the machine makes of a pane's process that ended: taken up — the
/// machine brings the pane back — or left to the page to say.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub enum ExitAction {
    Handled,
    Leave,
}

/// A pane's process ended, as the page saw it: the launch `open` of the
/// attempt `run`, its exit code — none for a signal — and the pane's own
/// messages counted when the launch opened and now.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub struct ExitReport {
    pub workspace: WorkspaceId,
    pub pane: PaneId,
    pub run: RunId,
    pub open: CommandId,
    pub code: Option<i32>,
    pub postback_mark: u32,
    pub postbacks: u32,
}

/// Who asked a pane back up: a launch bringing back what it held, or the
/// person, by name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub enum WakeOrigin {
    Restore,
    Manual,
}

/// Where a pane on its way up rose from: what a wake that fails puts it
/// back to.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub enum WakeFrom {
    Parked,
    Suspended { at: String },
}

/// A pane's idle marker, as the deck holds it: none, down by a decision, or
/// on its way up.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub enum StartIdle {
    Ready,
    /// Stopped at launch or put back after a failed wake.
    Parked,
    Suspended { at: String },
    Waking { origin: WakeOrigin, from: Option<WakeFrom> },
}

/// The team a continued conversation lands on.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub enum Landing {
    History { team: TeamId, read: Box<crate::domain::machine::history::ResumeRead> },
    Team { team: TeamId },
    NewTeam { team: TeamId, site: Site, draft: Draft },
}

/// What a confirmed Close may do: end the agents its dialog showed, and
/// delete exactly what it offered and the person agreed to. No folders —
/// keep every folder.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "lifecycle/")]
pub struct Consent {
    /// The agents the dialog showed it ends. A disband or a workspace close
    /// that would now end one more is asked again.
    #[serde(default)]
    pub stops: Vec<PaneId>,
    /// The folders, as the preview found them.
    pub folders: Vec<Folder>,
    /// Creations still out when the dialog opened: what their tickets make is
    /// deleted too, since no folder could be named for them yet.
    pub tickets: Vec<OpId>,
}

/// A worktree a Close may delete.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "lifecycle/")]
pub struct Folder {
    pub repo: Dir,
    pub path: Dir,
    pub branch: Option<String>,
    /// Git's word at the preview: this is no linked worktree, so nobody is
    /// offered it and no Close deletes it. It is named all the same, or the
    /// confirm would find a folder its dialog did not know.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[ts(as = "Option<bool>", optional)]
    pub stays: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub enum TeamAction {
    Suspend,
    Resume,
}

/// The exact settings on the deck. Preserve the spelling of untouched
/// paths, even when two spellings have the same directory key.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub struct WorkspaceSettings {
    pub name: String,
    pub mark: Option<String>,
    pub cwd: String,
    pub worktree_base_dir: Option<String>,
}

/// Missing fields stay put. Blank letters and base clear those settings.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub struct WorkspacePatch {
    #[ts(optional)]
    pub name: Option<String>,
    #[ts(optional)]
    pub mark: Option<String>,
    #[ts(optional)]
    pub cwd: Option<String>,
    #[ts(optional)]
    pub worktree_base_dir: Option<String>,
}

/// What a door asks the lifecycle to do — the closed set; an operation the
/// set does not name is a new variant here, never a flag from TS.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub enum Intent {
    CreateWorkspace {
        workspace: WorkspaceId,
        name: String,
        /// The original single-folder request. A list always takes precedence.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        cwd: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        folders: Option<Vec<String>>,
        worktree_base: Option<Dir>,
    },
    AddFolder {
        workspace: WorkspaceId,
        #[ts(type = "number")]
        page: u64,
        instance: String,
        path: String,
    },
    ChangeFolder { plan: Box<crate::domain::machine::queries::FolderChangePlan> },
    DetachFolder {
        workspace: WorkspaceId,
        #[ts(type = "number")]
        page: u64,
        instance: String,
        folder_id: String,
    },
    EditWorkspace {
        workspace: WorkspaceId,
        #[ts(type = "number")]
        page: u64,
        instance: String,
        expected: Box<WorkspaceSettings>,
        patch: Box<WorkspacePatch>,
    },
    CreateTeam { workspace: WorkspaceId, team: TeamId, site: Site, draft: Draft, members: Vec<Draft> },
    ChangeTeamTarget {
        workspace: WorkspaceId,
        team: TeamId,
        site: Site,
        /// The target shown to the person. A new worktree requires it. A
        /// checked place carries its own.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        previous: Option<Box<super::machine::queries::PreviousTeamTarget>>,
    },
    Retry { workspace: WorkspaceId, team: TeamId },
    Seat { workspace: WorkspaceId, team: TeamId, member: Draft },
    Continue {
        workspace: WorkspaceId,
        landing: Landing,
        source: SessionKey,
        how: Continuation,
        member: Draft,
    },
    /// A member whose team's folder is gone moves to the workspace's root
    /// team and rises there anew, by this one ask; `root` names that team if
    /// the workspace has none yet. `role` is
    /// the role the person picked for it there, when its own cannot come
    /// along; none keeps its own.
    Relocate {
        workspace: WorkspaceId,
        pane: PaneId,
        root: TeamId,
        #[serde(default)]
        role: Option<String>,
    },
    CloseAgent { workspace: WorkspaceId, pane: PaneId, consent: Consent },
    Disband { workspace: WorkspaceId, team: TeamId, consent: Consent },
    CloseWorkspace { workspace: WorkspaceId, consent: Consent },
    Archive { workspace: WorkspaceId },
    Restore { workspace: WorkspaceId },
    Reassign { workspace: WorkspaceId, pane: PaneId, assignment: Assignment },
    Restart {
        workspace: WorkspaceId,
        pane: PaneId,
        target: RestartTarget,
        mode: RestartMode,
    },
    /// A checkout nobody holds goes. `discard`: the person agreed to lose its
    /// uncommitted work — without it, a checkout found dirty is not removed.
    RemoveUnheld {
        /// Older callers may omit this only for a single folder.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        folder_id: Option<String>,
        #[serde(default)]
        selection: Option<String>,
        workspace: WorkspaceId,
        path: Dir,
        tag: Option<String>,
        #[serde(default)]
        discard: bool,
    },
    Stop { workspace: WorkspaceId, instance: String, pane: PaneId },
    Suspend { workspace: WorkspaceId, pane: PaneId },
    Resume { workspace: WorkspaceId, pane: PaneId },
    /// The person asks a stopped pane back by name — a single one, or each
    /// of a team's: a suspended one is resumed, one parked or waiting is
    /// marked asked for, and either is owed a start.
    Wake { workspace: WorkspaceId, pane: PaneId },
    /// Begin a new conversation on the same team from a missing-folder card.
    StartFresh { workspace: WorkspaceId, pane: PaneId, run: Option<RunId> },
    /// A single decision for the members the caller saw, never later arrivals.
    ControlTeam { workspace: WorkspaceId, instance: String, team: TeamId, action: TeamAction, named: Vec<PaneId> },
    /// The person asks again for the plan of the pane's attempt `run` whose
    /// build `failed_build` failed — the one its card showed. None from a
    /// page that named no build.
    RetryPlan {
        workspace: WorkspaceId,
        pane: PaneId,
        run: RunId,
        #[serde(default)]
        failed_build: Option<CommandId>,
    },
    /// The person closes the offer the pane's attempt `run` shows for a
    /// conversation that may be in use elsewhere: the pane stays down, and
    /// nothing starts it but a new choice of theirs.
    DismissOccupied { workspace: WorkspaceId, pane: PaneId, run: RunId },
}

/// How an operation meets another over the same objects.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    /// One at a time over a workspace, team, pane or folder; the next gets
    /// `Busy`. Close may take over a creation and an archive.
    Exclusive,
    /// Seat, continue, relocate: one after another through the queue, never
    /// cancelling each other; refused only when their target is leaving,
    /// archiving or archived.
    Additive,
    /// Suspend and resume: no capture of their own — they are refused while
    /// their pane is taken.
    Gated,
}

impl Intent {
    /// A caller-supplied location that can acquire a new workspace or team.
    pub fn placement(&self) -> Option<Dir> {
        match self {
            Self::ChangeFolder { plan } => Some(plan.selected.path.clone()),
            Self::AddFolder { path, .. } => Some(Dir::new(path)),
            Self::Continue { landing: Landing::History { read, .. }, .. } => Some(Dir::new(&read.cwd)),
            Self::CreateWorkspace { cwd, folders, .. } => folders.as_ref().map_or(cwd.as_deref(), |paths| paths.first().map(String::as_str)).map(Dir::new),
            Self::ChangeTeamTarget { site, .. } | Self::CreateTeam { site, .. } | Self::Continue { landing: Landing::NewTeam { site, .. }, .. } => match site {
                Site::Existing { cwd } => Some(cwd.clone()),
                Site::Checked { checked, .. } => Some(checked.cwd.clone()),
                Site::New { place: Some(place), .. } => Some(place.path.clone()),
                _ => None,
            },
            _ => None,
        }
    }

    /// Host randomness needed by this request, even when execution waits.
    pub fn assignment_count(&self) -> usize {
        match self {
            Self::CreateTeam { members, .. } => members.len(),
            Self::ChangeFolder { .. } => 1,
            Self::Seat { .. } | Self::Continue { .. } | Self::Relocate { .. } | Self::Reassign { .. } => 1,
            _ => 0,
        }
    }

    pub fn workspace(&self) -> &WorkspaceId {
        match self {
            Intent::ChangeFolder { plan } => &plan.workspace,
            Intent::CreateWorkspace { workspace, .. }
            | Intent::AddFolder { workspace, .. }
            | Intent::DetachFolder { workspace, .. }
            | Intent::EditWorkspace { workspace, .. }
            | Intent::ChangeTeamTarget { workspace, .. }
            | Intent::CreateTeam { workspace, .. }
            | Intent::Retry { workspace, .. }
            | Intent::Seat { workspace, .. }
            | Intent::Continue { workspace, .. }
            | Intent::Relocate { workspace, .. }
            | Intent::CloseAgent { workspace, .. }
            | Intent::Disband { workspace, .. }
            | Intent::CloseWorkspace { workspace, .. }
            | Intent::Archive { workspace }
            | Intent::Restore { workspace }
            | Intent::Reassign { workspace, .. }
            | Intent::Restart { workspace, .. }
            | Intent::RemoveUnheld { workspace, .. }
            | Intent::Stop { workspace, .. }
            | Intent::Suspend { workspace, .. }
            | Intent::Resume { workspace, .. }
            | Intent::StartFresh { workspace, .. }
            | Intent::Wake { workspace, .. }
            | Intent::ControlTeam { workspace, .. }
            | Intent::RetryPlan { workspace, .. }
            | Intent::DismissOccupied { workspace, .. } => workspace,
        }
    }

    pub fn class(&self) -> Class {
        match self {
            Intent::Seat { .. } | Intent::Continue { .. } | Intent::Relocate { .. } => Class::Additive,
            Intent::Stop { .. }
            | Intent::Suspend { .. }
            | Intent::Resume { .. }
            | Intent::Wake { .. }
            | Intent::ControlTeam { .. }
            | Intent::RetryPlan { .. }
            | Intent::DismissOccupied { .. } => Class::Gated,
            Intent::AddFolder { .. }
            | Intent::ChangeFolder { .. }
            | Intent::DetachFolder { .. }
            | Intent::EditWorkspace { .. }
            | Intent::ChangeTeamTarget { .. }
            | Intent::StartFresh { .. }
            | Intent::CreateWorkspace { .. }
            | Intent::CreateTeam { .. }
            | Intent::Retry { .. }
            | Intent::CloseAgent { .. }
            | Intent::Disband { .. }
            | Intent::CloseWorkspace { .. }
            | Intent::Archive { .. }
            | Intent::Restore { .. }
            | Intent::Reassign { .. }
            | Intent::Restart { .. }
            | Intent::RemoveUnheld { .. } => Class::Exclusive,
        }
    }

    /// The operation has a step that cannot be taken back — a worktree
    /// created or removed, a conversation carried — so its journal entry is
    /// on disk before that step, and «accepted» waits for it.
    pub fn journaled(&self) -> bool {
        match self {
            Intent::CreateTeam { site, .. } | Intent::ChangeTeamTarget { site, .. } => matches!(site, Site::New { .. }),
            Intent::Continue { how, landing, .. } => {
                *how == Continuation::Fork || matches!(landing, Landing::NewTeam { site: Site::New { .. }, .. })
            }
            Intent::Retry { .. }
            | Intent::CloseAgent { .. }
            | Intent::Disband { .. }
            | Intent::CloseWorkspace { .. }
            | Intent::Archive { .. }
            | Intent::RemoveUnheld { .. } => true,
            Intent::CreateWorkspace { .. }
            | Intent::AddFolder { .. }
            | Intent::ChangeFolder { .. }
            | Intent::DetachFolder { .. }
            | Intent::EditWorkspace { .. }
            | Intent::StartFresh { .. }
            | Intent::Seat { .. }
            | Intent::Relocate { .. }
            | Intent::Restore { .. }
            | Intent::Reassign { .. }
            | Intent::Restart { .. }
            | Intent::Stop { .. }
            | Intent::Suspend { .. }
            | Intent::Resume { .. }
            | Intent::Wake { .. }
            | Intent::ControlTeam { .. }
            | Intent::RetryPlan { .. }
            | Intent::DismissOccupied { .. } => false,
        }
    }
}

/// Why an intent was refused. Kinds and data only: the words for each are
/// the presentation's, one set per kind.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub enum Refusal {
    /// Its target is already being closed.
    AlreadyClosing,
    /// Another exclusive operation holds its target.
    Busy,
    /// Its target is not there.
    NotFound,
    /// The boot barrier is still up: nothing launches or removes before boot
    /// is reconciled.
    BarrierUp,
    /// The journal entry could not be written; nothing was done.
    JournalUnavailable,
    /// The journal entry could not be written, nor taken back: the operation
    /// may finish at the next launch.
    JournalStuck,
    /// The place asked for is held — by a team, a creation, a cleanup not yet
    /// done, or something on disk.
    LocationHeld,
    /// Its target is leaving.
    TargetLeaving,
    /// Its workspace is archived, or being archived.
    Archived,
    ProjectNameRequired,
    FolderUnavailable { path: String },
    DuplicateFolder { path: String },
    LinkedFolder { path: String },
    WorkspaceChanged,
    BlankCwd,
    RelativeCwd,
    CwdNotEmpty { teams: usize, panes: usize },
    MarkTooLong,
    /// Git made no worktree. The team keeps its directory.
    WorktreeNotCreated { path: String, reason: String },
    /// The team keeps its directory, and a new worktree may be at `path`.
    TeamNotMoved { path: String },
    /// The pane is not down: there is nothing to bring back.
    AlreadyUp,
    /// The pane cannot be suspended in its current state.
    CannotSuspend,
    CannotStop,
    /// No installed plugin provides its agent.
    AgentUnavailable,
    /// Its team's folder is not there: being made, or its making failed and
    /// waits for a Retry.
    Provisioning,
    /// The sessions machine is gone: nothing launches until a restart.
    SessionsDown,
    /// The fork step did not answer within its deadline.
    ForkStepExpired,
    /// The agent's plan for a resume did not come within its deadline.
    PlanExpired,
    /// The fork did not finish: the step answered with no conversation
    /// carried, or the fork was taken back before its pane ran.
    ForkUnfinished,
    /// A Close would now do more than its dialog showed — an agent seated or
    /// moved into it since, or a worktree it would now offer: it is asked
    /// again on a new preview.
    Changed,
    /// A data owner refused its command, with the owner's own kind (a role
    /// already taken, a session another pane holds), carried back verbatim.
    Rejected { why: Why },
}

/// The ids an accepted intent was given.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "lifecycle/")]
pub struct Minted {
    pub workspace: Option<WorkspaceId>,
    pub team: Option<TeamId>,
    pub panes: Vec<PaneId>,
}

/// One verdict per distinct requested pane, in request order. No refusal
/// means the operation was accepted, not that its process has finished.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "lifecycle/")]
pub struct MemberDecision {
    pub pane: PaneId,
    pub refusal: Option<Refusal>,
}

/// The one answer each ask gets, once its work allows: an intent accepted —
/// a journaled one only once its entry is on disk — a launch permit given, a
/// launch admitted, or a refusal.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub enum Answer {
    /// Only the native writer can confirm that a new roster is durable.
    #[ts(skip)]
    MembershipsSaved,
    /// Only the private worktree door asks for this completion.
    #[ts(skip)]
    Worktree {
        op: OpId,
        result: keepdeck_lifecycle_api::worktree::StepResult,
    },
    /// Begin the new deck above every revision the preceding page reported.
    PageActivated { #[ts(type = "number")] page: u64, revision: Revision },
    Members { decisions: Vec<MemberDecision> },
    Accepted { op: OpId, minted: Minted },
    TeamTarget { op: OpId, destination: Box<super::command::TeamDestination> },
    Leased { permit: PermitId },
    /// Native writers resolve aliases of every protected path before publication.
    #[ts(skip)]
    NestedLease { permit: PermitId, protected: Vec<Dir> },
    Admitted { attempt: AttemptId },
    /// The boot handshake: the operations the journal left, now finishing.
    Booted { finishing: Vec<OpId> },
    /// What the machine makes of a pane's process that ended.
    ExitObserved { action: ExitAction },
    Refused { refusal: Refusal },
}

impl Answer {
    pub fn refused(refusal: Refusal) -> Answer {
        Answer::Refused { refusal }
    }
}

/// What a waiting door hands back: the machine's answer, or what the door
/// knows when there is none to give.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub enum Reply {
    Answered { answer: Answer },
    /// The machine was gone before the ask was sent: nothing was done.
    Unavailable,
    /// The machine went after the ask was sent, unanswered: the next launch
    /// settles it.
    Unknown,
}

/// What a teardown does to the deck's rows. Every teardown stops its
/// sessions by the one stop rule of the sessions machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rows {
    RemovePane,
    RemoveTeam,
    RemoveWorkspace,
    MarkArchived,
    MarkStopped,
    MarkSuspended,
    /// The row stays as it is.
    Keep,
}

/// What a teardown forgets of the data kept for its target.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Forget {
    /// Nothing: the data stays for when the target comes back.
    Nothing,
    /// The pane's mail queue.
    PaneMail,
    /// The team's tasks and its members' mail.
    Team,
    /// Everything kept for the workspace — boards, artifacts, its MCP
    /// records, plugin folders, staged skills, planting records and mail.
    /// The workspace's own authored skills stay, as today.
    Workspace,
}

/// What one teardown does — chosen by the operation itself, never passed in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Strategy {
    pub rows: Rows,
    /// Folders are deleted by consent, and only those nobody else holds.
    pub delete_by_consent: bool,
    pub forget: Forget,
    /// The plantings are taken out of the folders it leaves. A pane's close
    /// takes back only a folder nobody else is in.
    pub take_plantings: bool,
}

/// The teardowns, by the operation that runs them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Teardown {
    CloseAgent,
    Disband,
    CloseWorkspace,
    Archive,
    Restart,
    Stop,
    Suspend,
}

impl Teardown {
    pub fn strategy(self) -> Strategy {
        let strategy = |rows, delete_by_consent, forget, take_plantings| Strategy { rows, delete_by_consent, forget, take_plantings };
        match self {
            Teardown::CloseAgent => strategy(Rows::RemovePane, false, Forget::PaneMail, true),
            Teardown::Disband => strategy(Rows::RemoveTeam, true, Forget::Team, true),
            Teardown::CloseWorkspace => strategy(Rows::RemoveWorkspace, true, Forget::Workspace, true),
            Teardown::Archive => strategy(Rows::MarkArchived, false, Forget::Nothing, true),
            Teardown::Restart => strategy(Rows::Keep, false, Forget::Nothing, false),
            Teardown::Stop => strategy(Rows::MarkStopped, false, Forget::Nothing, false),
            Teardown::Suspend => strategy(Rows::MarkSuspended, false, Forget::Nothing, false),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn ws() -> WorkspaceId {
        WorkspaceId("ws-a1".into())
    }

    fn team() -> TeamId {
        TeamId("team-b2".into())
    }

    fn draft() -> Draft {
        Draft(json!({ "agentType": "claude", "role": "peer" }))
    }

    #[test]
    fn only_seat_continue_and_relocate_are_additive_and_only_suspend_and_resume_are_gated() {
        let additive = [
            Intent::Seat { workspace: ws(), team: team(), member: draft() },
            Intent::Relocate { workspace: ws(), pane: PaneId(1), root: team(), role: None },
            Intent::Continue {
                workspace: ws(),
                landing: Landing::Team { team: team() },
                source: SessionKey { agent: "claude".into(), session: "s".into() },
                how: Continuation::Resume,
                member: draft(),
            },
        ];
        assert!(additive.iter().all(|intent| intent.class() == Class::Additive));
        assert_eq!(Intent::Suspend { workspace: ws(), pane: PaneId(1) }.class(), Class::Gated);
        assert_eq!(Intent::Resume { workspace: ws(), pane: PaneId(1) }.class(), Class::Gated);
        assert_eq!(Intent::Wake { workspace: ws(), pane: PaneId(1) }.class(), Class::Gated);
        assert_eq!(Intent::RetryPlan { workspace: ws(), pane: PaneId(1), run: RunId(OpId(2)), failed_build: None }.class(), Class::Gated);
        assert_eq!(Intent::DismissOccupied { workspace: ws(), pane: PaneId(1), run: RunId(OpId(2)) }.class(), Class::Gated);
        assert_eq!(Intent::Archive { workspace: ws() }.class(), Class::Exclusive);
        assert_eq!(Intent::Disband { workspace: ws(), team: team(), consent: Consent::default() }.class(), Class::Exclusive);
    }

    #[test]
    fn a_journal_entry_is_kept_only_by_operations_with_a_step_that_cannot_be_taken_back() {
        let team_at = |site| Intent::CreateTeam { workspace: ws(), team: team(), site, draft: draft(), members: vec![] };
        assert!(team_at(Site::New { place: None, base: None, source: None }).journaled(), "git worktree add");
        assert!(!team_at(Site::Root).journaled(), "no folder is made");
        assert!(!team_at(Site::Existing { cwd: Dir::new("/repo/wt") }).journaled());

        let continued = |how, landing| Intent::Continue {
            workspace: ws(),
            landing,
            source: SessionKey { agent: "claude".into(), session: "s".into() },
            how,
            member: draft(),
        };
        assert!(continued(Continuation::Fork, Landing::Team { team: team() }).journaled(), "carrying a conversation cannot be undone");
        assert!(!continued(Continuation::Resume, Landing::Team { team: team() }).journaled());
        let new_worktree = Landing::NewTeam { team: team(), site: Site::New { place: None, base: None, source: None }, draft: draft() };
        assert!(continued(Continuation::Resume, new_worktree).journaled(), "a resume into a new worktree creates one");

        assert!(Intent::CloseAgent { workspace: ws(), pane: PaneId(1), consent: Consent::default() }.journaled());
        assert!(Intent::RemoveUnheld { folder_id: None, selection: None, workspace: ws(), path: Dir::new("/repo/wt"), tag: None, discard: false }.journaled());
        assert!(!Intent::Restart { workspace: ws(), pane: PaneId(1), target: restart_target(), mode: RestartMode::Fresh }.journaled(), "a restart keeps no entry");
        assert!(!Intent::Seat { workspace: ws(), team: team(), member: draft() }.journaled());
        assert!(!Intent::Wake { workspace: ws(), pane: PaneId(1) }.journaled(), "a wake keeps no entry");
        assert!(!Intent::RetryPlan { workspace: ws(), pane: PaneId(1), run: RunId(OpId(2)), failed_build: None }.journaled(), "nor a plan asked again");
        assert!(!Intent::DismissOccupied { workspace: ws(), pane: PaneId(1), run: RunId(OpId(2)) }.journaled(), "nor an offer closed");
    }

    fn restart_target() -> RestartTarget {
        RestartTarget { instance: "a".into(), run: RunId(OpId(1)), input: 1, slot: crate::domain::machine::start::Slot::Empty, conversation: None, can_resume: false }
    }

    #[test]
    fn a_restart_requires_both_the_observed_target_and_an_explicit_mode() {
        let target = restart_target();
        let fresh = Intent::Restart { workspace: ws(), pane: PaneId(1), target, mode: RestartMode::Fresh };
        let wire = serde_json::to_value(&fresh).unwrap();
        assert_eq!(serde_json::from_value::<Intent>(wire.clone()).unwrap(), fresh);
        for field in ["mode", "target"] {
            let mut missing = wire.clone();
            missing.as_object_mut().unwrap().remove(field);
            assert!(serde_json::from_value::<Intent>(missing).is_err());
        }
    }

    #[test]
    fn a_panes_idle_marker_and_its_run_cross_the_wire_as_the_page_spells_them() {
        let waking = StartIdle::Waking { origin: WakeOrigin::Manual, from: Some(WakeFrom::Suspended { at: "2026-12-01T10:00:00Z".into() }) };
        let wire = json!({ "kind": "waking", "origin": "manual", "from": { "kind": "suspended", "at": "2026-12-01T10:00:00Z" } });
        assert_eq!(serde_json::to_value(&waking).unwrap(), wire);
        assert_eq!(serde_json::from_value::<StartIdle>(wire).unwrap(), waking);
        assert_eq!(serde_json::to_value(RunId(OpId(7))).unwrap(), json!(7), "a run is its operation's number");
    }

    #[test]
    fn each_teardown_has_its_own_strategy() {
        let close_agent = Teardown::CloseAgent.strategy();
        assert_eq!((close_agent.rows, close_agent.forget), (Rows::RemovePane, Forget::PaneMail));
        assert!(!close_agent.delete_by_consent, "closing one agent never deletes a folder");

        let disband = Teardown::Disband.strategy();
        assert_eq!((disband.rows, disband.forget), (Rows::RemoveTeam, Forget::Team));
        assert!(disband.delete_by_consent);

        let workspace = Teardown::CloseWorkspace.strategy();
        assert_eq!((workspace.rows, workspace.forget), (Rows::RemoveWorkspace, Forget::Workspace));
        assert!(workspace.delete_by_consent && workspace.take_plantings);

        let archive = Teardown::Archive.strategy();
        assert_eq!((archive.rows, archive.forget), (Rows::MarkArchived, Forget::Nothing));
        assert!(!archive.delete_by_consent && archive.take_plantings, "archive keeps folders and takes plantings back");

        let restart = Teardown::Restart.strategy();
        assert_eq!((restart.rows, restart.forget), (Rows::Keep, Forget::Nothing));
        let suspend = Teardown::Suspend.strategy();
        assert_eq!(suspend.rows, Rows::MarkSuspended);
        assert!(!restart.take_plantings && !suspend.take_plantings);
    }

    #[test]
    fn an_intent_crosses_the_wire_as_a_tagged_object_with_the_decks_own_ids() {
        let intent = Intent::CloseAgent { workspace: ws(), pane: PaneId(7), consent: Consent::default() };
        let wire = serde_json::to_value(&intent).unwrap();
        assert_eq!(wire, json!({ "kind": "closeAgent", "workspace": "ws-a1", "pane": "pane-7", "consent": { "stops": [], "folders": [], "tickets": [] } }));
        assert_eq!(serde_json::from_value::<Intent>(wire).unwrap(), intent);
    }

    #[test]
    fn a_refusal_from_an_owner_carries_its_own_kind_back() {
        let why = Why(json!({ "kind": "role", "why": "taken", "role": "lead" }));
        let refused = Answer::Refused { refusal: Refusal::Rejected { why } };
        let wire = serde_json::to_value(&refused).unwrap();
        assert_eq!(wire, json!({ "kind": "refused", "refusal": { "kind": "rejected", "why": { "kind": "role", "why": "taken", "role": "lead" } } }));
        assert_eq!(serde_json::from_value::<Answer>(wire).unwrap(), refused);
    }
}
