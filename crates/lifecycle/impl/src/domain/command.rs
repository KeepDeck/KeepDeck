//! What the machine asks of the data owners that stay in TS, and what they
//! answer. A command stands in the snapshot under its exact id until its
//! owner answers; it is never withdrawn.

use crate::domain::dir::Dir;
use crate::domain::ids::{CommandId, OpId, PaneId, PermitId, TeamId, WorkspaceId};
use crate::domain::machine::history::ResumeStart;
use crate::domain::machine::LaunchOwner;
use crate::domain::journal::Discard;
use crate::domain::model::{Draft, RunId, SessionKey, StartIdle, WakeOrigin};
use keepdeck_lifecycle_api::ModelChoice;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// Who carries a command out, with its own existing actions.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub enum Owner {
    /// The deck's reducer — the one writer of deck.json.
    Deck,
    /// The task boards.
    Boards,
    Mail,
    /// A pane's launch state: its plan, with the secrets in it, fork
    /// scaffolding, telemetry.
    RunState,
    Notices,
    /// The fork step: the plugin's hook that carries a conversation over.
    ForkStep,
    /// The terminals the plugins keep for their own processes.
    Plugins,
}

/// Native command owners. All other owners answer from the active page.
pub const CARRIED: &[Owner] = &[Owner::Boards];

/// Which project folder a team's directory was verified through: the folder
/// itself, or a checkout registered in its repository. Evidence for later
/// checks, not a choice of place: without it the team keeps its directory,
/// and nothing may be granted on its account.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub struct TeamSource {
    pub folder_id: String,
    /// Absent: the directory is the folder itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub registration: Option<super::doors::LinkedKey>,
}

/// The shape entries had while a team's target was one of several modes.
#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
enum EarlierTarget {
    Main { folder_id: String },
    Linked { folder_id: String, registration: super::doors::LinkedKey },
    Legacy,
}

fn read_source<'de, D: serde::Deserializer<'de>>(from: D) -> Result<Option<TeamSource>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Kept {
        Earlier(EarlierTarget),
        Source(TeamSource),
    }
    Ok(match Option::<Kept>::deserialize(from)? {
        None | Some(Kept::Earlier(EarlierTarget::Legacy)) => None,
        Some(Kept::Earlier(EarlierTarget::Main { folder_id })) => Some(TeamSource { folder_id, registration: None }),
        Some(Kept::Earlier(EarlierTarget::Linked { folder_id, registration })) => {
            Some(TeamSource { folder_id, registration: Some(registration) })
        }
        Some(Kept::Source(source)) => Some(source),
    })
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "lifecycle/")]
pub struct TeamDestination {
    pub cwd: Dir,
    pub branch: Option<String>,
    #[serde(alias = "target", deserialize_with = "read_source")]
    pub source: Option<TeamSource>,
}

/// Where a team row says it runs.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub enum TeamPlace {
    Checking {
        #[serde(rename = "folderId")]
        folder_id: String,
        instance: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        attach: Option<Box<super::world::ProjectFolder>>,
        replay: Option<Box<TeamDestination>>,
    },
    Attached {
        cwd: Dir,
        branch: Option<String>,
        /// The project folder it was chosen by. Older entries name none.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        source: Option<TeamSource>,
    },
    /// Its worktree is being created by the ticket of `op`.
    Provisioning {
        op: OpId,
        /// The folder its repository was chosen by. Older entries name none.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        repo: Option<Dir>,
        path: Dir,
        branch: String,
        base: Option<String>,
    },
}

/// A pane added with its team.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "lifecycle/")]
pub struct Member {
    pub pane: PaneId,
    pub draft: Draft,
    #[serde(default, rename = "assignmentUuid", skip_serializing_if = "Option::is_none")]
    #[ts(optional, rename = "assignmentUuid")]
    pub assignment_uuid: Option<String>,
}

/// The pane a start's step is for, as the facts it was read from name it.
/// The owner acts only on that pane: of that instance of its workspace,
/// with its inputs as they were — what moved since is not this step's.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub struct StartTarget {
    pub workspace: WorkspaceId,
    pub instance: String,
    pub pane: PaneId,
    pub run: RunId,
    pub input: u32,
}

/// Compare the stopped pane and its team to the ones whose new directory
/// was probed. The old conversation must already be saved at its own start.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub struct FreshStart {
    pub target: StartTarget,
    pub team: TeamId,
    pub assignment_uuid: Option<String>,
    pub expected: StartIdle,
    pub conversation: Option<SessionKey>,
    pub from: Dir,
    pub cwd: Dir,
    pub branch: Option<String>,
}

/// A change of a pane's idle marker a start asks of the deck.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub enum WakeEdit {
    /// Asked for by the person: on its way up by request, what it rose from
    /// kept.
    BeginManual,
    /// Retire an automatic restore marker from an older page.
    Park,
    /// Brought up: its plan is ready, the marker of its way up goes.
    ClearIdle,
    /// Its wake by request failed: back down, parked.
    FailWake,
    /// Restarted fresh: the conversation it had is not carried on.
    ClearConversation,
}

/// What a pane's launch plan starts: a new conversation, a recorded one
/// carried on, or the one a fork made for it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub enum PlanMode {
    /// `choice`: the model it begins with; none leaves it to the agent.
    Fresh {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        choice: Option<ModelChoice>,
    },
    /// `retry`: the one quiet retry a refused restore earned.
    Resume { source: SessionKey, origin: WakeOrigin, retry: bool },
    Fork,
}

/// Which of a start's two measures of its pane's first size: the one before
/// its permit, or the one under `permit` that the launch opens at.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub enum Pass {
    Before,
    After { permit: PermitId },
}

fn is_false(value: &bool) -> bool {
    !value
}

/// One complete project.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub struct WorkspaceDraft {
    pub name: String,
    pub worktree_base_dir: Option<Dir>,
    pub folders: Vec<crate::domain::world::ProjectFolder>,
}

/// One command, by its owner.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub enum Cmd {
    // ------------------------------------------------------------ the deck
    AddWorkspace { workspace: WorkspaceId, draft: WorkspaceDraft },
    AddFolder {
        workspace: WorkspaceId,
        instance: Option<String>,
        expected: Vec<crate::domain::world::ProjectFolder>,
        folder: Box<crate::domain::world::ProjectFolder>,
    },
    /// The deck must obtain a fresh check for this command before writing.
    ChangeFolder {
        workspace: WorkspaceId,
        instance: Option<String>,
        expected: Vec<crate::domain::world::ProjectFolder>,
        folder_id: String,
        target: Vec<crate::domain::world::ProjectFolder>,
        /// Every team that runs in the folder itself, to follow it when it
        /// was only moved. None: another folder takes its place.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        moved_teams: Option<Vec<TeamId>>,
    },
    DetachFolder {
        workspace: WorkspaceId,
        instance: Option<String>,
        expected: Vec<crate::domain::world::ProjectFolder>,
        folder_id: String,
    },
    ApplyWorkspaceEdit {
        workspace: WorkspaceId,
        /// Only a replay on a replacement page has no instance.
        instance: Option<String>,
        expected: Box<crate::domain::model::WorkspaceSettings>,
        target: Box<crate::domain::model::WorkspaceSettings>,
    },
    /// A new team with its first members — applied whole or not at all.
    AddTeam { workspace: WorkspaceId, team: TeamId, draft: Draft, place: TeamPlace, members: Vec<Member> },
    /// Only the team's destination changes. Its members retain their starts.
    ChangeTeamTarget {
        workspace: WorkspaceId, team: TeamId, place: TeamPlace,
        previous: Box<super::machine::queries::PreviousTeamTarget>,
    },
    /// The team's next target becomes the worktree made for it, if the deck
    /// still holds `from`. Members retain their starts.
    MoveTeam { workspace: WorkspaceId, team: TeamId, from: Box<TeamDestination>, to: Box<TeamDestination> },
    /// A failed creation is tried again: the card shows it creating.
    RetryTeam { workspace: WorkspaceId, team: TeamId },
    /// The team's worktree is there: it runs from now on.
    SettleTeam {
        workspace: WorkspaceId,
        team: TeamId,
        cwd: Dir,
        branch: Option<String>,
        /// The project folder the new worktree belongs to, once proven.
        #[serde(default, alias = "target", deserialize_with = "read_source", skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        source: Option<TeamSource>,
    },
    /// The team's creation failed; its card offers Retry.
    FailTeam { workspace: WorkspaceId, team: TeamId, reason: String },
    /// A new pane. The applicator asks the role rule and the session check
    /// in the same step, and answers «rejected» with their kind.
    AddPane {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        start: Option<Box<ResumeStart>>,
        workspace: WorkspaceId, team: TeamId, pane: PaneId, draft: Draft,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        assignment_uuid: Option<String>,
    },
    /// A member moves to the team `to`, and its old session is reset in the
    /// same step. `role` is the person's pick on that team; none carries the
    /// member's own.
    MovePane {
        workspace: WorkspaceId,
        pane: PaneId,
        to: TeamId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        assignment_uuid: Option<String>,
        #[serde(default)]
        role: Option<String>,
    },
    /// Change the seat and clear its previous conversation in one write.
    AssignSeat {
        workspace: WorkspaceId, pane: PaneId, assignment: crate::domain::model::Assignment,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        assignment_uuid: Option<String>,
    },
    /// Fill legacy memberships in one deck revision without replacing any existing identity.
    IdentifyAssignments { assignments: std::collections::BTreeMap<PaneId, String> },
    RemovePane { workspace: WorkspaceId, pane: PaneId },
    RemoveTeam { workspace: WorkspaceId, team: TeamId },
    RemoveWorkspace { workspace: WorkspaceId },
    /// Suspend the local agents in `panes` and park the remote clients in
    /// `park` with the workspace. The agents on their servers keep running.
    MarkArchived {
        workspace: WorkspaceId,
        panes: Vec<PaneId>,
        #[serde(default)]
        park: Vec<PaneId>,
    },
    /// The archive is over: the workspace is put away, no longer being put
    /// away — and whether taking KeepDeck's files out of its folders is still
    /// owed, which a next launch tries again and settles again.
    SettleArchive { workspace: WorkspaceId, disarm_owed: bool },
    ClearArchived { workspace: WorkspaceId },
    /// An explicit stop keeps the pane and its conversation in place.
    MarkStopped { workspace: WorkspaceId, instance: String, pane: PaneId },
    /// `put_back`: a pane whose wake failed, put back down as it was — the
    /// date it was suspended at kept, its place among the chips unmoved.
    MarkSuspended {
        workspace: WorkspaceId,
        pane: PaneId,
        #[serde(default, skip_serializing_if = "is_false")]
        #[ts(as = "Option<bool>", optional)]
        put_back: bool,
    },
    ClearSuspended { workspace: WorkspaceId, pane: PaneId },
    BeginFresh { change: Box<FreshStart> },
    /// A start's change of the target's idle marker — made only while the
    /// marker is still `expected`, and the conversation it clears still
    /// `conversation`: one changed since answers rejected.
    SetWake { target: StartTarget, edit: WakeEdit, expected: StartIdle, conversation: Option<SessionKey> },
    // ------------------------------------------------------------ the boards
    /// Legacy journal command. The board acknowledges it without deleting tasks.
    DeleteTeamTasks { workspace: WorkspaceId, team: TeamId },
    ForgetBoards { workspace: WorkspaceId },
    /// Legacy journal command. Membership facts now drive reconciliation.
    RetainTeams { teams: Vec<TeamId> },
    // ------------------------------------------------------------ mail
    /// A closed pane's mail goes — every pane of a closed team or workspace
    /// is named, as its teardown captured them.
    ForgetPaneMail { workspace: WorkspaceId, pane: PaneId },
    /// Boot's reconciliation: the mail of panes no longer on the deck goes.
    RetainPanes { panes: Vec<PaneId> },
    // ------------------------------------------------------------ launch state
    /// End what this launch keeps for the pane — its plan and the secrets in
    /// it — before its process goes. `expected_open`: only while the pane's
    /// slot still holds that launch — a recovery's, which a launch that took
    /// the slot since must not lose.
    Retire {
        workspace: WorkspaceId,
        pane: PaneId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        expected_open: Option<CommandId>,
    },
    /// Compare and retire in one synchronous operation on the page.
    /// A refusal must leave the plan and the reporting channel intact.
    RetireSeat {
        pane: PaneId,
        terminal: keepdeck_lifecycle_api::SessionId,
        expected_open: CommandId,
        activity: crate::domain::model::SeatActivity,
    },
    /// A start asks whether the folder the target wakes in is still there.
    ProbeDir { target: StartTarget, dir: Dir },
    /// A start asks for the target's launch plan, kept by the page under
    /// this command's id.
    PreparePlan { target: StartTarget, mode: PlanMode, cwd: Dir },
    /// A start asks the target's first size, as of its size inputs numbered
    /// `epoch`, for the plan `plan`.
    Measure { target: StartTarget, plan: CommandId, pass: Pass, epoch: u32 },
    /// Open the target's process from the plan `plan`, at the size measured
    /// under `permit`: the launch is handed to the terminal under this
    /// command's id, and admitted by that permit.
    OpenPane {
        target: StartTarget,
        /// Reports for terminals through this id predate this open, even
        /// when the page never received the previous spawn's reply.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        after_terminal: Option<keepdeck_lifecycle_api::SessionId>,
        plan: CommandId,
        mode: PlanMode,
        permit: PermitId,
        owner: LaunchOwner,
        dir: Option<Dir>,
        cols: u16,
        rows: u16,
        epoch: u32,
    },
    /// The pane's process is over: let go of what the launch holds for it —
    /// the slot a next launch of the pane would otherwise find taken.
    /// `in_place`: the pane stays and its process is replaced (a restart).
    /// `expected_open`: as for [`Cmd::Retire`].
    Release {
        workspace: WorkspaceId,
        pane: PaneId,
        in_place: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        expected_open: Option<CommandId>,
    },
    /// A launch `open` of the target that came back to the conversation
    /// `source` ended without a word of its own: is that conversation live
    /// elsewhere, as the agent's registry says?
    ReadRegistry { target: StartTarget, open: CommandId, source: SessionKey },
    /// Build the plan that resumes `source` in the pane about to be added,
    /// as its own ask's `draft` says — two continuations of one conversation
    /// are each built from their own. An entry journaled before the draft
    /// rode here reads with none.
    PrepareResume {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        start: Option<Box<ResumeStart>>,
        workspace: WorkspaceId,
        pane: PaneId,
        source: SessionKey,
        #[serde(default)]
        draft: Draft,
    },
    /// Drop what the fork attempt of `op` built; a late build of it is refused.
    DropBuild { op: OpId },
    /// Say whether the pane's launch is bound to its fork conversation — the
    /// binding the binding lane accepted.
    ReportBinding { workspace: WorkspaceId, pane: PaneId, op: OpId },
    // ------------------------------------------------------------ the plugins
    /// The workspace is forgotten and its plugins' sessions are over: let go
    /// of every terminal a plugin kept in it.
    ReleasePlugins { workspace: WorkspaceId },
    // ------------------------------------------------------------ notices
    WorktreeNotDeleted { workspace: WorkspaceId, path: Dir, reason: String },
    WorktreeRecovery { workspace: WorkspaceId, path: Dir, partial: bool },
    // ------------------------------------------------------------ the fork step
    /// Carry `source` into `cwd` for `pane`, by the agent plugin's hook, as
    /// its own ask's `draft` says. An entry journaled before the draft rode
    /// here reads with none.
    Fork {
        workspace: WorkspaceId,
        pane: PaneId,
        source: SessionKey,
        cwd: Dir,
        #[serde(default)]
        draft: Draft,
    },
}

impl Cmd {
    /// Includes old cleanup commands still present in journals. Wait with
    /// the rest of one for a launch whose deck loaded for work.
    pub fn forgets(&self) -> bool {
        matches!(
            self,
            Cmd::DeleteTeamTasks { .. } | Cmd::ForgetBoards { .. } | Cmd::RetainTeams { .. } | Cmd::ForgetPaneMail { .. } | Cmd::RetainPanes { .. }
        )
    }

    /// It asks the page to build a launch plan — a plan held by the page that
    /// asked, for that launch alone.
    pub fn builds_a_plan(&self) -> bool {
        matches!(self, Cmd::Fork { .. } | Cmd::PrepareResume { .. })
    }

    pub fn owner(&self) -> Owner {
        match self {
            Cmd::AddWorkspace { .. }
            | Cmd::AddFolder { .. }
            | Cmd::ChangeFolder { .. }
            | Cmd::DetachFolder { .. }
            | Cmd::ApplyWorkspaceEdit { .. }
            | Cmd::AddTeam { .. }
            | Cmd::ChangeTeamTarget { .. }
            | Cmd::MoveTeam { .. }
            | Cmd::RetryTeam { .. }
            | Cmd::SettleTeam { .. }
            | Cmd::FailTeam { .. }
            | Cmd::AddPane { .. }
            | Cmd::MovePane { .. }
            | Cmd::AssignSeat { .. }
            | Cmd::IdentifyAssignments { .. }
            | Cmd::RemovePane { .. }
            | Cmd::RemoveTeam { .. }
            | Cmd::RemoveWorkspace { .. }
            | Cmd::MarkArchived { .. }
            | Cmd::SettleArchive { .. }
            | Cmd::ClearArchived { .. }
            | Cmd::MarkStopped { .. }
            | Cmd::MarkSuspended { .. }
            | Cmd::BeginFresh { .. }
            | Cmd::ClearSuspended { .. }
            | Cmd::SetWake { .. } => Owner::Deck,
            Cmd::DeleteTeamTasks { .. } | Cmd::ForgetBoards { .. } | Cmd::RetainTeams { .. } => Owner::Boards,
            Cmd::ForgetPaneMail { .. } | Cmd::RetainPanes { .. } => Owner::Mail,
            Cmd::Retire { .. }
            | Cmd::RetireSeat { .. }
            | Cmd::ProbeDir { .. }
            | Cmd::PreparePlan { .. }
            | Cmd::Measure { .. }
            | Cmd::OpenPane { .. }
            | Cmd::Release { .. }
            | Cmd::ReadRegistry { .. }
            | Cmd::PrepareResume { .. }
            | Cmd::DropBuild { .. }
            | Cmd::ReportBinding { .. } => Owner::RunState,
            Cmd::ReleasePlugins { .. } => Owner::Plugins,
            Cmd::WorktreeNotDeleted { .. } | Cmd::WorktreeRecovery { .. } => Owner::Notices,
            Cmd::Fork { .. } => Owner::ForkStep,
        }
    }
}

/// A command under its exact name.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "lifecycle/")]
pub struct Command {
    pub id: CommandId,
    pub cmd: Cmd,
}

/// The deck's revision a deck command's answer was taken at.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, TS)]
#[ts(export, export_to = "lifecycle/", type = "number")]
pub struct Revision(pub u64);

/// What an owner answers. A deck command is durable only once a saved deck
/// at or past its revision is reported; a rejected one is settled at once.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub enum Outcome {
    Applied { revision: Option<Revision> },
    /// A seat — `AddPane`, `AddTeam` — applied: `panes`, the members this
    /// answer wrote, the command's own; of a repeat, only those it found
    /// missing. A success as `Applied` is, the one that names who was seated:
    /// an `Applied` of an older page says it was written, never who.
    Seated {
        revision: Option<Revision>,
        panes: Vec<PaneId>,
        /// The remote members among these panes. Older pages reported only ids.
        #[serde(default)]
        remote: Vec<PaneId>,
    },
    /// What the command does was already there — a repeat after a restart.
    Unchanged { revision: Option<Revision> },
    Rejected { why: Why },
    /// The fork step carried the conversation; this is what to remove if the
    /// fork does not finish.
    Forked { discard: Discard },
    /// What a start's step found or made.
    Start { result: StartResult },
}

/// A start's step answered — or not carried out, its target changed since:
/// `Stale`, as of the set of facts numbered `seq` that shows the change.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub enum StartResult {
    Probed { result: ProbeResult },
    Prepared { result: PlanResult },
    Measured { result: MeasureResult },
    /// The launch is with the terminal, under the command `open`.
    HandedOff { open: CommandId },
    Registry { result: RegistryResult },
    Stale { seq: u32 },
}

/// What the agent's registry says of a conversation: in use elsewhere, not
/// known — the read failed — free, or no registry to ask.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub enum RegistryResult {
    Live,
    Unknown,
    Free,
    NoRegistry,
}

/// A pane's first size asked for, as of its size inputs numbered `epoch`:
/// known, not known yet without what is `missing`, or not read.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub enum MeasureResult {
    Grid { cols: u16, rows: u16, epoch: u32 },
    NotYet { missing: Missing, epoch: u32 },
    Fault { code: MeasureFault, epoch: u32 },
}

/// What a first size is not known without yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub enum Missing {
    Window,
    Area,
    Cell,
    Shapes,
    Chrome,
}

/// Why a first size was not read: the ask failed, or the terminals were not
/// ready to take it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub enum MeasureFault {
    Ask,
    Claimed,
}

/// The folder a pane wakes in: there, gone, or not known — the look failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub enum ProbeResult {
    Present,
    Missing,
    Fault,
}

/// A launch plan asked for: kept under `plan` — the asking command's own
/// id — or not made: no plugin gives the agent, its plugin cannot carry the
/// conversation on, or the build failed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub enum PlanResult {
    Ready { plan: CommandId },
    Unavailable,
    Unsupported,
    Failed,
}

/// Why an owner refused a command: a kind and its data, in the owners'
/// vocabulary. The machine carries it — into the refused intent's answer,
/// into the journal — and reads nothing in it, as with a draft; the words
/// are the page's, so no build's English is kept on disk for another.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "lifecycle/", type = "unknown")]
pub struct Why(pub serde_json::Value);

/// For the log.
impl std::fmt::Display for Why {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl Outcome {
    /// The deck revision this answer must reach on disk to count, if any.
    pub fn revision(&self) -> Option<Revision> {
        match self {
            Outcome::Applied { revision } | Outcome::Seated { revision, .. } | Outcome::Unchanged { revision } => *revision,
            Outcome::Rejected { .. } | Outcome::Forked { .. } | Outcome::Start { .. } => None,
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

    #[test]
    fn every_command_names_the_one_owner_that_carries_it_out() {
        let pane = PaneId(3);
        let team = TeamId("team-b2".into());
        assert_eq!(Cmd::RemoveTeam { workspace: ws(), team: team.clone() }.owner(), Owner::Deck);
        let target = StartTarget { workspace: ws(), instance: "i-1".into(), pane, run: RunId(OpId(5)), input: 1 };
        assert_eq!(Cmd::SetWake { target: target.clone(), edit: WakeEdit::Park, expected: StartIdle::Ready, conversation: None }.owner(), Owner::Deck);
        assert_eq!(Cmd::MarkSuspended { workspace: ws(), pane, put_back: true }.owner(), Owner::Deck);
        assert_eq!(Cmd::ProbeDir { target: target.clone(), dir: Dir::new("/wt") }.owner(), Owner::RunState);
        assert_eq!(Cmd::PreparePlan { target: target.clone(), mode: PlanMode::Fresh { choice: None }, cwd: Dir::new("/wt") }.owner(), Owner::RunState);
        let plan = CommandId { op: OpId(6), index: 0 };
        assert_eq!(Cmd::Measure { target: target.clone(), plan, pass: Pass::Before, epoch: 1 }.owner(), Owner::RunState);
        let open = Cmd::OpenPane { target, after_terminal: None, plan, mode: PlanMode::Fresh { choice: None }, permit: PermitId(1), owner: LaunchOwner::Pane { pane }, dir: Some(Dir::new("/wt")), cols: 80, rows: 24, epoch: 1 };
        assert_eq!(open.owner(), Owner::RunState);
        assert_eq!(Cmd::DeleteTeamTasks { workspace: ws(), team }.owner(), Owner::Boards);
        assert_eq!(Cmd::ForgetPaneMail { workspace: ws(), pane }.owner(), Owner::Mail);
        assert_eq!(Cmd::Retire { workspace: ws(), pane, expected_open: None }.owner(), Owner::RunState);
        assert_eq!(Cmd::DropBuild { op: OpId(1) }.owner(), Owner::RunState);
        let path = Dir::new("/repo/wt");
        assert_eq!(Cmd::WorktreeNotDeleted { workspace: ws(), path: path.clone(), reason: "busy".into() }.owner(), Owner::Notices);
        let source = SessionKey { agent: "claude".into(), session: "s".into() };
        assert_eq!(Cmd::Fork { workspace: ws(), pane, source, cwd: path, draft: crate::domain::model::Draft::default() }.owner(), Owner::ForkStep);
    }

    #[test]
    fn a_team_place_from_an_older_journal_keeps_its_directory_and_what_proved_it() {
        let registration = json!({ "checkout": "1:2", "admin": "1:3" });
        for (target, source) in [
            (json!({ "kind": "main", "folderId": "f-1" }), json!({ "folderId": "f-1" })),
            (json!({ "kind": "linked", "folderId": "f-1", "path": "/wt/a", "registration": registration }), json!({ "folderId": "f-1", "registration": registration })),
            (json!({ "kind": "legacy" }), json!(null)),
        ] {
            let old = json!({ "cwd": "/wt/a", "branch": "kd/a", "target": target });
            let read: TeamDestination = serde_json::from_value(old).unwrap();
            let now = json!({ "cwd": "/wt/a", "branch": "kd/a", "source": source });
            assert_eq!(serde_json::to_value(&read).unwrap(), now);
            assert_eq!(serde_json::from_value::<TeamDestination>(now).unwrap(), read);
        }
        assert!(serde_json::from_value::<TeamDestination>(json!({ "cwd": "/wt/a", "branch": null })).is_err(), "evidence lost is not evidence absent");
        let settle = json!({ "kind": "settleTeam", "workspace": "ws-a1", "team": "team-b2", "cwd": "/wt/a", "branch": null, "target": { "kind": "main", "folderId": "f-1" } });
        let Cmd::SettleTeam { source, .. } = serde_json::from_value(settle).unwrap() else { panic!() };
        assert_eq!(source, Some(TeamSource { folder_id: "f-1".into(), registration: None }));
    }

    #[test]
    fn an_archive_from_an_older_journal_names_no_clients_to_park() {
        let wire = json!({ "kind": "markArchived", "workspace": "ws-a1", "panes": ["pane-3"] });
        assert_eq!(serde_json::from_value::<Cmd>(wire).unwrap(), Cmd::MarkArchived { workspace: ws(), panes: vec![PaneId(3)], park: vec![] });
    }

    #[test]
    fn a_seat_answers_who_it_wrote_and_an_older_pages_applied_still_reads() {
        let seated = Outcome::Seated { revision: Some(Revision(7)), panes: vec![PaneId(3)], remote: vec![PaneId(3)] };
        let wire = json!({ "kind": "seated", "revision": 7, "panes": ["pane-3"], "remote": ["pane-3"] });
        assert_eq!(serde_json::to_value(&seated).unwrap(), wire);
        assert_eq!(serde_json::from_value::<Outcome>(wire).unwrap(), seated);
        assert_eq!(seated.revision(), Some(Revision(7)), "durable once a deck at its revision is saved");
        let local = serde_json::from_value::<Outcome>(json!({ "kind": "seated", "revision": 7, "panes": ["pane-3"] })).unwrap();
        assert_eq!(local, Outcome::Seated { revision: Some(Revision(7)), panes: vec![PaneId(3)], remote: vec![] });
        let older = serde_json::from_value::<Outcome>(json!({ "kind": "applied", "revision": 7 })).unwrap();
        assert_eq!(older, Outcome::Applied { revision: Some(Revision(7)) });
    }

    #[test]
    fn a_starts_change_of_a_marker_names_its_target_and_the_marker_it_expects() {
        let target = StartTarget { workspace: ws(), instance: "i-1".into(), pane: PaneId(3), run: RunId(OpId(5)), input: 2 };
        let cmd = Cmd::SetWake { target, edit: WakeEdit::BeginManual, expected: StartIdle::Parked, conversation: None };
        let wire = json!({
            "kind": "setWake",
            "target": { "workspace": "ws-a1", "instance": "i-1", "pane": "pane-3", "run": 5, "input": 2 },
            "edit": "beginManual",
            "expected": { "kind": "parked" },
            "conversation": null,
        });
        assert_eq!(serde_json::to_value(&cmd).unwrap(), wire);
        assert_eq!(serde_json::from_value::<Cmd>(wire).unwrap(), cmd);
    }

    #[test]
    fn a_plan_asked_for_and_its_answer_cross_the_wire_as_the_page_spells_them() {
        let target = StartTarget { workspace: ws(), instance: "i-1".into(), pane: PaneId(3), run: RunId(OpId(5)), input: 2 };
        let source = SessionKey { agent: "claude".into(), session: "s-1".into() };
        let cmd = Cmd::PreparePlan { target, mode: PlanMode::Resume { source, origin: WakeOrigin::Restore, retry: false }, cwd: Dir::new("/wt/a") };
        let wire = json!({
            "kind": "preparePlan",
            "target": { "workspace": "ws-a1", "instance": "i-1", "pane": "pane-3", "run": 5, "input": 2 },
            "mode": { "kind": "resume", "source": { "agent": "claude", "session": "s-1" }, "origin": "restore", "retry": false },
            "cwd": "/wt/a",
        });
        assert_eq!(serde_json::to_value(&cmd).unwrap(), wire);
        assert_eq!(serde_json::from_value::<Cmd>(wire).unwrap(), cmd);
        let ready = Outcome::Start { result: StartResult::Prepared { result: PlanResult::Ready { plan: CommandId { op: OpId(9), index: 0 } } } };
        let wire = json!({ "kind": "start", "result": { "kind": "prepared", "result": { "kind": "ready", "plan": { "op": 9, "index": 0 } } } });
        assert_eq!(serde_json::to_value(&ready).unwrap(), wire);
        assert_eq!(serde_json::from_value::<Outcome>(wire).unwrap(), ready);
        let stale = Outcome::Start { result: StartResult::Stale { seq: 4 } };
        assert_eq!(serde_json::to_value(&stale).unwrap(), json!({ "kind": "start", "result": { "kind": "stale", "seq": 4 } }));
        assert_eq!(ready.revision(), None);
    }

    #[test]
    fn a_size_asked_for_a_launch_opened_and_their_answers_cross_the_wire_as_the_page_spells_them() {
        let target = StartTarget { workspace: ws(), instance: "i-1".into(), pane: PaneId(3), run: RunId(OpId(5)), input: 2 };
        let wire_target = json!({ "workspace": "ws-a1", "instance": "i-1", "pane": "pane-3", "run": 5, "input": 2 });
        let plan = CommandId { op: OpId(9), index: 0 };
        let measure = Cmd::Measure { target: target.clone(), plan, pass: Pass::After { permit: PermitId(4) }, epoch: 3 };
        let wire = json!({ "kind": "measure", "target": wire_target, "plan": { "op": 9, "index": 0 }, "pass": { "kind": "after", "permit": 4 }, "epoch": 3 });
        assert_eq!(serde_json::to_value(&measure).unwrap(), wire);
        assert_eq!(serde_json::from_value::<Cmd>(wire).unwrap(), measure);
        let open = Cmd::OpenPane { target, after_terminal: None, plan, mode: PlanMode::Fresh { choice: None }, permit: PermitId(4), owner: LaunchOwner::Remote { pane: PaneId(3) }, dir: None, cols: 120, rows: 40, epoch: 3 };
        let wire = json!({
            "kind": "openPane",
            "target": wire_target,
            "plan": { "op": 9, "index": 0 },
            "mode": { "kind": "fresh" },
            "permit": 4,
            "owner": { "kind": "remote", "pane": "pane-3" },
            "dir": null,
            "cols": 120,
            "rows": 40,
            "epoch": 3,
        });
        assert_eq!(serde_json::to_value(&open).unwrap(), wire);
        let fresh = PlanMode::Fresh { choice: Some(ModelChoice { id: "alpha".into(), effort: None }) };
        let wire_fresh = json!({ "kind": "fresh", "choice": { "id": "alpha" } });
        assert_eq!(serde_json::to_value(&fresh).unwrap(), wire_fresh);
        assert_eq!(serde_json::from_value::<PlanMode>(wire_fresh).unwrap(), fresh);
        assert_eq!(serde_json::from_value::<Cmd>(wire).unwrap(), open);
        for (result, wire) in [
            (MeasureResult::Grid { cols: 120, rows: 40, epoch: 3 }, json!({ "kind": "grid", "cols": 120, "rows": 40, "epoch": 3 })),
            (MeasureResult::NotYet { missing: Missing::Chrome, epoch: 3 }, json!({ "kind": "notYet", "missing": "chrome", "epoch": 3 })),
            (MeasureResult::Fault { code: MeasureFault::Claimed, epoch: 3 }, json!({ "kind": "fault", "code": "claimed", "epoch": 3 })),
        ] {
            let measured = Outcome::Start { result: StartResult::Measured { result } };
            let wire = json!({ "kind": "start", "result": { "kind": "measured", "result": wire } });
            assert_eq!(serde_json::to_value(&measured).unwrap(), wire);
            assert_eq!(serde_json::from_value::<Outcome>(wire).unwrap(), measured);
        }
        let handed = Outcome::Start { result: StartResult::HandedOff { open: CommandId { op: OpId(11), index: 0 } } };
        let wire = json!({ "kind": "start", "result": { "kind": "handedOff", "open": { "op": 11, "index": 0 } } });
        assert_eq!(serde_json::to_value(&handed).unwrap(), wire);
        assert_eq!(serde_json::from_value::<Outcome>(wire).unwrap(), handed);
    }

    #[test]
    fn a_suspend_mark_written_before_a_put_back_existed_still_reads_and_one_that_is_none_is_written_as_before() {
        let old = json!({ "kind": "markSuspended", "workspace": "ws-a1", "pane": "pane-3" });
        let read: Cmd = serde_json::from_value(old.clone()).unwrap();
        assert_eq!(read, Cmd::MarkSuspended { workspace: ws(), pane: PaneId(3), put_back: false });
        assert_eq!(serde_json::to_value(&read).unwrap(), old);
        let back = Cmd::MarkSuspended { workspace: ws(), pane: PaneId(3), put_back: true };
        assert_eq!(serde_json::to_value(&back).unwrap()["putBack"], json!(true));
    }

    #[test]
    fn a_retire_or_a_release_written_before_a_launch_was_named_still_reads_and_one_that_names_none_is_written_as_before() {
        for (cmd, old) in [
            (Cmd::Retire { workspace: ws(), pane: PaneId(3), expected_open: None }, json!({ "kind": "retire", "workspace": "ws-a1", "pane": "pane-3" })),
            (
                Cmd::Release { workspace: ws(), pane: PaneId(3), in_place: true, expected_open: None },
                json!({ "kind": "release", "workspace": "ws-a1", "pane": "pane-3", "inPlace": true }),
            ),
        ] {
            assert_eq!(serde_json::from_value::<Cmd>(old.clone()).unwrap(), cmd);
            assert_eq!(serde_json::to_value(&cmd).unwrap(), old);
        }
        let named = Cmd::Release { workspace: ws(), pane: PaneId(3), in_place: true, expected_open: Some(CommandId { op: OpId(11), index: 0 }) };
        let wire = json!({ "kind": "release", "workspace": "ws-a1", "pane": "pane-3", "inPlace": true, "expectedOpen": { "op": 11, "index": 0 } });
        assert_eq!(serde_json::to_value(&named).unwrap(), wire);
        assert_eq!(serde_json::from_value::<Cmd>(wire).unwrap(), named);
    }

    #[test]
    fn a_command_crosses_the_wire_under_its_exact_id() {
        let command = Command { id: CommandId { op: OpId(4), index: 2 }, cmd: Cmd::RemovePane { workspace: ws(), pane: PaneId(9) } };
        let wire = serde_json::to_value(&command).unwrap();
        let expected = json!({ "id": { "op": 4, "index": 2 }, "cmd": { "kind": "removePane", "workspace": "ws-a1", "pane": "pane-9" } });
        assert_eq!(wire, expected);
        assert_eq!(serde_json::from_value::<Command>(wire).unwrap(), command);
    }
}
