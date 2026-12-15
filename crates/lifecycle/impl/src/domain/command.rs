//! What the machine asks of the data owners that stay in TS, and what they
//! answer. A command stands in the snapshot under its exact id until its
//! owner answers; it is never withdrawn.

use crate::domain::dir::Dir;
use crate::domain::ids::{CommandId, OpId, PaneId, TeamId, WorkspaceId};
use crate::domain::journal::Discard;
use crate::domain::model::{Draft, RunId, SessionKey, StartIdle};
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

/// Where a team row says it runs.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub enum TeamPlace {
    Attached { cwd: Dir, branch: Option<String> },
    /// Its worktree is being created by the ticket of `op`.
    Provisioning { op: OpId, path: Dir, branch: String, base: Option<String> },
}

/// A pane added with its team.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "lifecycle/")]
pub struct Member {
    pub pane: PaneId,
    pub draft: Draft,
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

/// A change of a pane's idle marker a start asks of the deck.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub enum WakeEdit {
    /// Asked for by the person: on its way up by request, what it rose from
    /// kept.
    BeginManual,
    /// Held down by the launch policy: parked.
    Park,
}

/// One command, by its owner.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub enum Cmd {
    // ------------------------------------------------------------ the deck
    AddWorkspace { workspace: WorkspaceId, draft: Draft },
    /// A new team with its first members — applied whole or not at all.
    AddTeam { workspace: WorkspaceId, team: TeamId, draft: Draft, place: TeamPlace, members: Vec<Member> },
    /// A failed creation is tried again: the card shows it creating.
    RetryTeam { workspace: WorkspaceId, team: TeamId },
    /// The team's worktree is there: it runs from now on.
    SettleTeam { workspace: WorkspaceId, team: TeamId, cwd: Dir, branch: Option<String> },
    /// The team's creation failed; its card offers Retry.
    FailTeam { workspace: WorkspaceId, team: TeamId, reason: String },
    /// A new pane. The applicator asks the role rule and the session check
    /// in the same step, and answers «rejected» with their kind.
    AddPane { workspace: WorkspaceId, team: TeamId, pane: PaneId, draft: Draft },
    /// A member moves to the workspace's root team — made by the deck under
    /// the id `to` when `new_root` — and its old session is reset in the
    /// same step. `role` is the person's pick on that team; none carries the
    /// member's own.
    MovePane {
        workspace: WorkspaceId,
        pane: PaneId,
        to: TeamId,
        new_root: bool,
        #[serde(default)]
        role: Option<String>,
    },
    RemovePane { workspace: WorkspaceId, pane: PaneId },
    RemoveTeam { workspace: WorkspaceId, team: TeamId },
    RemoveWorkspace { workspace: WorkspaceId },
    /// The workspace is being put away, and `panes` — the agents the archive
    /// stops — are marked suspended in the same change.
    MarkArchived { workspace: WorkspaceId, panes: Vec<PaneId> },
    /// The archive is over: the workspace is put away, no longer being put
    /// away — and whether taking KeepDeck's files out of its folders is still
    /// owed, which a next launch tries again and settles again.
    SettleArchive { workspace: WorkspaceId, disarm_owed: bool },
    ClearArchived { workspace: WorkspaceId },
    MarkSuspended { workspace: WorkspaceId, pane: PaneId },
    ClearSuspended { workspace: WorkspaceId, pane: PaneId },
    /// A start's change of the target's idle marker — made only while the
    /// marker is still `expected`: one changed since answers rejected.
    SetWake { target: StartTarget, edit: WakeEdit, expected: StartIdle },
    // ------------------------------------------------------------ the boards
    DeleteTeamTasks { workspace: WorkspaceId, team: TeamId },
    ForgetBoards { workspace: WorkspaceId },
    /// Boot's reconciliation: the tasks of teams no longer on the deck go.
    RetainTeams { teams: Vec<TeamId> },
    // ------------------------------------------------------------ mail
    /// A closed pane's mail goes — every pane of a closed team or workspace
    /// is named, as its teardown captured them.
    ForgetPaneMail { workspace: WorkspaceId, pane: PaneId },
    /// Boot's reconciliation: the mail of panes no longer on the deck goes.
    RetainPanes { panes: Vec<PaneId> },
    // ------------------------------------------------------------ launch state
    /// End what this launch keeps for the pane — its plan and the secrets in
    /// it — before its process goes.
    Retire { workspace: WorkspaceId, pane: PaneId },
    /// The pane's process is over: let go of what the launch holds for it —
    /// the slot a next launch of the pane would otherwise find taken.
    /// `in_place`: the pane stays and its process is replaced (a restart).
    Release { workspace: WorkspaceId, pane: PaneId, in_place: bool },
    /// Build the plan that resumes `source` in the pane about to be added,
    /// as its own ask's `draft` says — two continuations of one conversation
    /// are each built from their own. An entry journaled before the draft
    /// rode here reads with none.
    PrepareResume {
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
    /// Its owner removes data with it — a team's tasks, a workspace's
    /// boards, a pane's mail. Such a command is a cleanup, and waits with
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
            | Cmd::AddTeam { .. }
            | Cmd::RetryTeam { .. }
            | Cmd::SettleTeam { .. }
            | Cmd::FailTeam { .. }
            | Cmd::AddPane { .. }
            | Cmd::MovePane { .. }
            | Cmd::RemovePane { .. }
            | Cmd::RemoveTeam { .. }
            | Cmd::RemoveWorkspace { .. }
            | Cmd::MarkArchived { .. }
            | Cmd::SettleArchive { .. }
            | Cmd::ClearArchived { .. }
            | Cmd::MarkSuspended { .. }
            | Cmd::ClearSuspended { .. }
            | Cmd::SetWake { .. } => Owner::Deck,
            Cmd::DeleteTeamTasks { .. } | Cmd::ForgetBoards { .. } | Cmd::RetainTeams { .. } => Owner::Boards,
            Cmd::ForgetPaneMail { .. } | Cmd::RetainPanes { .. } => Owner::Mail,
            Cmd::Retire { .. } | Cmd::Release { .. } | Cmd::PrepareResume { .. } | Cmd::DropBuild { .. } | Cmd::ReportBinding { .. } => {
                Owner::RunState
            }
            Cmd::ReleasePlugins { .. } => Owner::Plugins,
            Cmd::WorktreeNotDeleted { .. } => Owner::Notices,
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
    Seated { revision: Option<Revision>, panes: Vec<PaneId> },
    /// What the command does was already there — a repeat after a restart.
    Unchanged { revision: Option<Revision> },
    Rejected { why: Why },
    /// The fork step carried the conversation; this is what to remove if the
    /// fork does not finish.
    Forked { discard: Discard },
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
            Outcome::Rejected { .. } | Outcome::Forked { .. } => None,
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
        assert_eq!(Cmd::SetWake { target, edit: WakeEdit::Park, expected: StartIdle::Ready }.owner(), Owner::Deck);
        assert_eq!(Cmd::DeleteTeamTasks { workspace: ws(), team }.owner(), Owner::Boards);
        assert_eq!(Cmd::ForgetPaneMail { workspace: ws(), pane }.owner(), Owner::Mail);
        assert_eq!(Cmd::Retire { workspace: ws(), pane }.owner(), Owner::RunState);
        assert_eq!(Cmd::DropBuild { op: OpId(1) }.owner(), Owner::RunState);
        let path = Dir::new("/repo/wt");
        assert_eq!(Cmd::WorktreeNotDeleted { workspace: ws(), path: path.clone(), reason: "busy".into() }.owner(), Owner::Notices);
        let source = SessionKey { agent: "claude".into(), session: "s".into() };
        assert_eq!(Cmd::Fork { workspace: ws(), pane, source, cwd: path, draft: crate::domain::model::Draft::default() }.owner(), Owner::ForkStep);
    }

    #[test]
    fn a_seat_answers_who_it_wrote_and_an_older_pages_applied_still_reads() {
        let seated = Outcome::Seated { revision: Some(Revision(7)), panes: vec![PaneId(3)] };
        let wire = json!({ "kind": "seated", "revision": 7, "panes": ["pane-3"] });
        assert_eq!(serde_json::to_value(&seated).unwrap(), wire);
        assert_eq!(serde_json::from_value::<Outcome>(wire).unwrap(), seated);
        assert_eq!(seated.revision(), Some(Revision(7)), "durable once a deck at its revision is saved");
        let older = serde_json::from_value::<Outcome>(json!({ "kind": "applied", "revision": 7 })).unwrap();
        assert_eq!(older, Outcome::Applied { revision: Some(Revision(7)) });
    }

    #[test]
    fn a_starts_change_of_a_marker_names_its_target_and_the_marker_it_expects() {
        let target = StartTarget { workspace: ws(), instance: "i-1".into(), pane: PaneId(3), run: RunId(OpId(5)), input: 2 };
        let cmd = Cmd::SetWake { target, edit: WakeEdit::BeginManual, expected: StartIdle::Parked };
        let wire = json!({
            "kind": "setWake",
            "target": { "workspace": "ws-a1", "instance": "i-1", "pane": "pane-3", "run": 5, "input": 2 },
            "edit": "beginManual",
            "expected": { "kind": "parked" },
        });
        assert_eq!(serde_json::to_value(&cmd).unwrap(), wire);
        assert_eq!(serde_json::from_value::<Cmd>(wire).unwrap(), cmd);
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
