//! The journal of unfinished work: one entry per operation with a step that
//! cannot be taken back, on disk before that step, removed once every step is
//! done and its last deck command is saved. Empty in normal running.
//!
//! An entry is self-sufficient: the tail of its operation needs nothing else —
//! not the deck, not the sessions of the launch that wrote it. This module
//! holds what an entry says; its file, its format and how boot reads it back
//! are the infrastructure's (`infrastructure::journal`).

use super::command::{Command, Why};
use super::dir::Dir;
use super::ids::{OpId, PaneId, TeamId, WorkspaceId};
use super::model::{Consent, SessionKey};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The step whose outcome prevents a new attempt or cleanup. Keep the
/// code with the ticket. Detailed diagnostics stay in the host log.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CreationIssue {
    Add,
    Metadata,
    Verification,
    Worker,
}

/// The exact Git and filesystem destinations of one attempt, established
/// before journaling. An operation number can be reused after a cold start.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreationPlan {
    pub attempt: String,
    pub common: Dir,
    pub common_id: (u64, u64),
    pub root_id: (u64, u64),
    pub destination: Dir,
    pub commit: String,
    pub base_ref: Option<String>,
}

/// Persistent identity, unlike a process-local listing id.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Directory {
    pub device: u64,
    pub inode: u64,
    pub created: Option<(u64, u32)>,
}

/// Only a successful add with a verified registration can supply this.
/// A pre-existing empty directory can host Git but is never ours to reap.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Birth {
    pub checkout: Directory,
    pub admin: Directory,
    pub made_directory: bool,
    /// Earlier observations could describe a replacement made by a hook.
    #[serde(default)]
    pub branch_proven: bool,
    pub branch_observation: Option<String>,
}

/// A request written before `git worktree add`. It does not identify a
/// checkout found at the same path after a crash.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ticket {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan: Option<Box<CreationPlan>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub birth: Option<Box<Birth>>,
    pub repo: Dir,
    pub path: Dir,
    pub branch: String,
    pub base: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub issue: Option<CreationIssue>,
}

impl Ticket {
    pub fn same_request(&self, other: &Self) -> bool {
        self.repo == other.repo && self.path == other.path && self.branch == other.branch && self.base == other.base
    }
}

impl CreationPlan {
    /// Identifies the repository this plan was made from, at `folder`.
    pub fn checkout_key(&self, folder: &Dir) -> String {
        checkout_key(folder, &self.common, self.common_id, self.root_id)
    }
}

pub fn checkout_key(folder: &Dir, common: &Dir, common_id: (u64, u64), root_id: (u64, u64)) -> String {
    format!("{}:{}:{}:{}:{}\n{}", common_id.0, common_id.1, root_id.0, root_id.1, folder.as_str(), common.as_str())
}

/// A successful creation outlives the operation's unfinished-work entry.
/// The owner and attempt are fixed before the deck can settle the team.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Receipt {
    pub op: OpId,
    pub workspace: WorkspaceId,
    pub team: TeamId,
    pub ticket: Ticket,
}

/// What a Close ends.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Target {
    Agent { pane: PaneId },
    Team { team: TeamId },
    Workspace,
}

/// The plan for removing one worktree, written before its first step.
/// Only the original branch with a matching creation observation can
/// follow the checkout. Older lists still reserve all their names.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Removal {
    pub repo: Dir,
    pub path: Dir,
    pub branches: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<Box<Receipt>>,
    /// Git binds the tip to the repository and the branch's own reflog.
    /// Older plans (including OID-only `tips`) reserve names only.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub observations: BTreeMap<String, String>,
}

/// One step of an operation's tail that is done. What is not done yet is the
/// plan minus these; a failed step stays undone and is retried at every launch.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Step {
    Checkout { path: Dir },
    Branch { repo: Dir, name: String },
    /// The plantings taken out of a folder.
    Disarm { dir: Dir },
    /// The workspace's data in the stores of Rust removed.
    Stores,
    /// A folder's HEAD kept as the tag `name` before it goes.
    Tag { path: Dir, name: String },
    /// The fork's scaffolding removed.
    Discard,
}

/// What a fork's hook said to remove when its fork does not finish. Paths of
/// the plugin's own store, removed as the plugin: no launch arguments, no
/// secrets.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub struct Discard {
    pub plugin: String,
    /// What is removed once the launch is bound, and on any rollback.
    pub once_started: Vec<String>,
    /// What is removed only by a rollback: the copy itself.
    pub if_never_started: Vec<String>,
}

/// Why a team's move to a new worktree was given up. Kept on disk: a team
/// that later returns to its old target must not resume it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MoveStop {
    /// Nothing proves that this attempt made the worktree.
    Unproven,
    /// The deck holds neither the old target nor the new one.
    TargetChanged,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub enum CloseGitReason {
    Refused { code: keepdeck_lifecycle_api::worktree::Failure },
    Partial,
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export, export_to = "lifecycle/")]
pub enum CloseGitFailure {
    Checkout { path: Dir, reason: CloseGitReason },
    Branch { repo: Dir, name: String, reason: CloseGitReason },
}

impl CloseGitFailure {
    pub fn matches(&self, step: &Step) -> bool {
        match (self, step) {
            (Self::Checkout { path, .. }, Step::Checkout { path: at }) => path == at,
            (Self::Branch { repo, name, .. }, Step::Branch { repo: at, name: branch }) => repo == at && name == branch,
            _ => false,
        }
    }
}

/// Keep the original consent and completed steps intact. A decision to
/// keep the remaining checkouts and branches survives a failed unlink.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CloseProgress {
    pub name: Option<String>,
    pub attempt: u32,
    pub failures: Vec<CloseGitFailure>,
    /// Failed cleanups whose folders the removed deck row no longer names.
    #[serde(default)]
    pub disarm: std::collections::BTreeSet<Dir>,
    pub keep: bool,
}

/// The operation an entry keeps, with its frozen inputs.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Work {
    /// A recovered standalone ticket is observed, never executed again.
    ManageWorktree { request: Box<keepdeck_lifecycle_api::worktree::Request>, space: Dir },
    /// A team whose worktree a ticket creates — a creation, its Retry.
    Create { team: TeamId, ticket: Ticket },
    /// A standing team's next target, in a worktree a ticket creates. `from`
    /// is what the deck held when the move began.
    MoveTeam {
        team: TeamId,
        ticket: Ticket,
        from: super::command::TeamDestination,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        stop: Option<MoveStop>,
    },
    /// A Close, with its membership as final as the ops before it left it.
    Close {
        #[serde(default)]
        progress: CloseProgress,
        target: Target,
        teams: Vec<TeamId>,
        panes: Vec<PaneId>,
        consent: Consent,
        removals: Vec<Removal>,
        /// The repository its branch names are unique within: what they are
        /// held against while its cleanup is owed, its workspace gone or not.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        space: Option<Dir>,
    },
    Archive { panes: Vec<PaneId> },
    /// A legacy path alone can never authorize removal after a restart.
    RemoveUnheld {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        folder_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        selection: Option<String>,
        path: Dir,
        tag: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        repo: Option<Dir>,
        /// The person agreed to lose its uncommitted work. An entry written
        /// before this was kept reads as not: a dirty checkout then stays.
        #[serde(default)]
        discard: bool,
    },
    /// A conversation carried into a new pane. Open until the pane's launch is
    /// bound to it: an open fork at boot did not finish, and is rolled back.
    Fork {
        pane: PaneId,
        source: SessionKey,
        /// The team made for the fork, if it made one.
        team: Option<TeamId>,
        ticket: Option<Ticket>,
        /// Known once the hook's result is accepted.
        discard: Option<Discard>,
    },
}

/// The commands to data owners an operation's tail needs, with whether each
/// is settled (a deck command: durable or rejected) — and, for one its owner
/// refused, the owner's reason, so a restore does not take a refusal for an
/// application.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Sent {
    pub command: Command,
    pub settled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rejected: Option<Why>,
}

/// One operation's entry.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub op: OpId,
    pub workspace: WorkspaceId,
    pub work: Work,
    /// Operations this one joined and waits for — a workspace close that
    /// joined a disband already under way names it here before its first
    /// step.
    #[serde(default)]
    pub joined: Vec<OpId>,
    #[serde(default)]
    pub commands: Vec<Sent>,
    #[serde(default)]
    pub done: Vec<Step>,
}
