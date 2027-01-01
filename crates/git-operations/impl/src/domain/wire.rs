mod setup;
pub use setup::*;
mod submodule;
pub use submodule::*;
mod discard;
pub use discard::*;
mod reset;
pub use reset::*;
mod stash;
pub use stash::*;
mod tag;
pub use tag::*;
mod branch;
pub use branch::*;
mod creation;
pub use creation::*;
mod history;
pub use history::*;
mod comparison;
mod integration;
pub use integration::*;
mod conflict;
pub use conflict::*;
mod index;
pub use index::*;
mod worktree;
pub use worktree::*;
mod contact;
pub use contact::*;
mod sync;
pub use sync::*;
mod reflog;
pub use reflog::*;
mod remote;
pub use remote::*;
mod revision;
pub use comparison::*;
use keepdeck_lifecycle_api::{TeamId, WorkspaceId};
pub use revision::*;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use ts_rs::TS;

/// The host stamps the selection before its first await. No path is accepted
/// on its own word.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[ts(export, export_to = "gitOperations/")]
pub struct GitTarget {
    pub workspace: WorkspaceId,
    pub instance: String,
    #[ts(type = "number")]
    pub assigned_at: u64,
    pub team: Option<GitTeam>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub folder_id: Option<String>,
    /// A linked checkout of that folder's repository.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub linked: Option<GitLinked>,
}

/// A row the user picked. The path alone opens nothing: the registration is
/// read again on disk and must still be the same.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[ts(export, export_to = "gitOperations/")]
pub struct GitLinked {
    pub path: String,
    pub registration: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[ts(export, export_to = "gitOperations/")]
pub struct GitTeam {
    pub id: TeamId,
    #[ts(type = "number")]
    pub assigned_at: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub struct GitScope {
    pub scope: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub checkout_id: Option<String>,
    pub extent: GitExtent,
    pub linked: bool,
    pub head: GitHead,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub recovery: Option<GitIndexRecovery>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub earlier_recovery: Option<GitIndexRecovery>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub index_locked: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub pending_pushes: Option<Vec<GitPendingPush>>,
}

/// Checkout configuration observed for display. It grants no write access.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub struct GitCommitRequirements {
    pub hooks: bool,
    pub signing: bool,
}

#[derive(Clone, PartialEq, Eq, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[ts(export, export_to = "gitOperations/")]
pub struct GitLocalCommitRequest {
    pub id: String,
    pub version: String,
    #[ts(type = "number")]
    pub attempt: u64,
    pub message: String,
}

impl std::fmt::Debug for GitLocalCommitRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GitLocalCommitRequest")
            .field("attempt", &self.attempt)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub enum GitCommitResult {
    Committed { oid: String },
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub enum GitExtent {
    Folder,
    Checkout,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub enum GitHead {
    Unborn { branch: GitName },
    Branch { branch: GitName, oid: String },
    Detached { oid: String },
}

/// Ref names and paths are bytes in Git. Text is the common compact case.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(untagged)]
#[ts(export, export_to = "gitOperations/")]
pub enum GitName {
    Text(String),
    Raw { bytes: Vec<u8> },
}

impl GitName {
    pub(crate) fn bytes(&self) -> &[u8] {
        match self {
            Self::Text(text) => text.as_bytes(),
            Self::Raw { bytes } => bytes,
        }
    }
}

impl From<Vec<u8>> for GitName {
    fn from(bytes: Vec<u8>) -> Self {
        match String::from_utf8(bytes) {
            Ok(name) => Self::Text(name),
            Err(error) => Self::Raw {
                bytes: error.into_bytes(),
            },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub enum GitFailure {
    Unavailable,
    Revoked,
    Changed,
    NotCheckout,
    HeadUnavailable,
    Busy,
    Stale,
    IndexTooLarge,
    IndexUnsupported,
    IndexJournal,
    ResetStorageFull,
    CommitMessage,
    CommitIdentity,
    CommitUnsupported,
    CommitCancelled,
    CommitSigning,
    ResolutionUnsupported,
    ResolutionTooLarge,
    OperationDirty,
    OperationUnsupported,
    ExternalFilter,
    BranchInvalid,
    BranchExists,
    BranchActive,
    BranchUnmerged,
    BranchOccupied,
    BranchReserved,
    TagInvalid,
    TagMessage,
    TagExists,
    TagIdentity,
    TagSigning,
    TagUnsupported,
    RangeNoBase,
    RangeMultipleBases,
    RangeUnsupported,
    RangeTooLarge,
    TraceTooLarge,
    TraceUnsupported,
    PatchDestination,
    RecoveryDestination,
    RecoveryIncomplete,
    WorktreeMain,
    WorktreeLocked,
    WorktreeDestination,
    WorktreeExists,
    WorktreeUnsupported,
    WorktreePathUnresolved,
    WorktreeArchived,
    RemoteInvalid,
    RemoteUrl,
    RemoteExists,
    RemoteUnsupported,
    RemotePruneHead,
    RemoteAlreadyCurrent,
    RemoteMissing,
    RemoteMismatch,
    PullDiverged,
    PullPublished,
    PushHooks,
    PushSigning,
    /// The histories diverged, so an ordinary push stopped before sending.
    PushDiverged,
    /// An approved push was attempted and not accepted.
    PushRejected,
    PushNeedsFetch,
    RemoteCredentials,
    RemoteCancelled,
    RemoteTooLarge,
    CloneEntryLimit,
    ClonePathLimit,
    CloneListingLimit,
    RemoteTimeout,
    RemoteFailed,
    OperationUnresolved,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[ts(export, export_to = "gitOperations/")]
pub struct GitGraphRequest {
    pub version: String,
    #[ts(type = "number")]
    pub attempt: u64,
    pub next: Option<String>,
}

/// The plugin's lane frontier immediately before a page.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[ts(export, export_to = "gitOperations/")]
pub struct GitLaneFrontier {
    pub waiting: Vec<(String, u16)>,
    pub holes: Vec<u16>,
    pub columns: u16,
    pub occupied: Vec<Option<u32>>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[ts(export, export_to = "gitOperations/")]
pub struct GitGraphRecord {
    pub start: u32,
    pub lanes: Option<GitLaneFrontier>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub enum GitGraphSource {
    History,
    Search,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[ts(export, export_to = "gitOperations/")]
pub struct GitGraphWindowRequest {
    pub version: String,
    #[ts(type = "number")]
    pub attempt: u64,
    pub source: GitGraphSource,
    pub index: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub struct GitGraphWindowPage {
    pub scope: String,
    pub version: String,
    pub start: u32,
    pub lanes: Option<GitLaneFrontier>,
    pub rows: Vec<GitGraphRow>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
#[ts(export, export_to = "gitOperations/")]
pub enum GitSearch {
    Text {
        text: String,
    },
    Message {
        text: String,
    },
    Author {
        text: String,
    },
    Sha {
        text: String,
    },
    Tip {
        oid: String,
    },
    TagRange {
        to: GitTagRef,
        from: GitTagFrom,
    },
    BranchRange {
        target: GitBranchTarget,
        filter: Option<String>,
    },
    BranchSolo {
        name: GitName,
        oid: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        after: Option<String>,
    },
    Path {
        path: GitName,
    },
    Clear,
}

/// A complete object ID and a literal, root-relative directory name.
/// The empty name selects the commit's root tree.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[ts(export, export_to = "gitOperations/")]
pub struct GitTreeDirectory {
    pub commit: String,
    pub path: GitName,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub struct GitTreePage {
    pub scope: String,
    pub version: String,
    pub commit: String,
    pub tree: String,
    pub entries: Vec<GitTreeEntry>,
    pub next: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub struct GitTreeEntry {
    pub path: GitName,
    pub mode: u32,
    pub kind: GitTreeKind,
    pub oid: String,
    #[ts(type = "number | null")]
    pub size: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub enum GitTreeKind {
    Blob,
    Tree,
    Commit,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub struct GitGraphPage {
    pub scope: String,
    pub version: String,
    pub rows: Vec<GitGraphRow>,
    pub next: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub tag_range: Option<GitTagRange>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub struct GitGraphRow {
    pub oid: String,
    pub parents: Vec<String>,
    pub author: String,
    #[ts(type = "number")]
    pub timestamp: i64,
    pub subject: String,
    pub author_truncated: bool,
    pub subject_truncated: bool,
}

/// A refresh token is only for invalidating the UI. A write requires its own
/// admission and preconditions.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub struct GitSnapshot {
    pub scope: String,
    pub version: String,
    pub head: GitHead,
    pub changes: Arc<Vec<GitChange>>,
    pub submodules_unchecked: bool,
    pub repository: Option<GitRepository>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub enum GitStopMatch {
    Start,
    Step,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub struct GitRepository {
    pub graph_version: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub creation: Option<GitBranchCreation>,
    pub upstream: Option<GitName>,
    pub ahead: Option<u32>,
    pub behind: Option<u32>,
    pub refs: Vec<GitReference>,
    pub operation: GitOperation,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub stop_match: Option<GitStopMatch>,
    /// Resolutions confirmed for this operation, including unchanged paths.
    pub resolved: Vec<GitName>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub struct GitReference {
    pub name: GitName,
    pub oid: String,
    pub commit: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional, type = "number")]
    pub tag_date: Option<i64>,
    pub symbolic: Option<GitName>,
    pub upstream: Option<GitName>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "gitOperations/")]
pub struct GitChange {
    pub path: GitName,
    pub staged: char,
    pub unstaged: char,
    pub detail: GitDetail,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
#[ts(export, export_to = "gitOperations/")]
pub enum GitDetail {
    Untracked,
    Tracked {
        head: GitStage,
        index: GitStage,
        sub: String,
        worktree_mode: u32,
        movement: Option<GitMovement>,
    },
    Unmerged {
        base: GitStage,
        ours: GitStage,
        theirs: GitStage,
        sub: String,
        worktree_mode: u32,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "gitOperations/")]
pub struct GitMovement {
    pub from: GitName,
    pub code: char,
    pub score: u8,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "gitOperations/")]
pub struct GitStage {
    pub mode: u32,
    pub oid: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub enum GitOperation {
    None,
    Rewrite {
        status: GitRewriteStatus,
    },
    Merge {
        heads: Vec<String>,
    },
    Rebase {
        backend: GitRebaseBackend,
        step: u32,
        total: u32,
        head: Option<String>,
        onto: Option<String>,
    },
    Am {
        step: u32,
        total: u32,
    },
    CherryPick {
        head: Option<String>,
        sequenced: bool,
    },
    Revert {
        head: Option<String>,
        sequenced: bool,
    },
    Incomplete,
    Ambiguous,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub enum GitRebaseBackend {
    Merge,
    Apply,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub enum GitNotice {
    Changed,
    Lost,
    ProjectFolders,
}

/// Only bounded regular text enters the code viewer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub enum GitContent {
    Text {
        text: String,
    },
    Binary {
        #[ts(type = "number")]
        size: u64,
    },
    TooLarge {
        #[ts(type = "number")]
        size: u64,
    },
    Symlink,
    Gitlink,
}
