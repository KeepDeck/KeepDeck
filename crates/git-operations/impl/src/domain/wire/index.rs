use super::{GitName, GitStage};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub enum GitIndexAction {
    Stage,
    Unstage,
}

/// Positions refer to the accepted status, never to the sorted view.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[ts(export, export_to = "gitOperations/")]
pub struct GitIndexRequest {
    pub version: String,
    #[ts(type = "number")]
    pub attempt: u64,
    pub action: GitIndexAction,
    pub selection: GitIndexSelection,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
#[ts(export, export_to = "gitOperations/")]
pub enum GitIndexSelection {
    Files {
        indices: Vec<u32>,
    },
    Lines {
        index: u32,
        #[ts(type = "number")]
        comparison: u64,
        ranges: Vec<GitLineRange>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[ts(export, export_to = "gitOperations/")]
pub struct GitLineRange {
    pub edit: u32,
    pub side: GitLineSide,
    pub start: u32,
    pub end: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub enum GitLineSide {
    Before,
    After,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub struct GitIndexPlan {
    pub id: String,
    pub action: GitIndexAction,
    pub changes: Vec<GitIndexChange>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub struct GitIndexChange {
    pub path: GitName,
    pub before: Option<GitStage>,
    pub after: Option<GitStage>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub enum GitIndexDecision {
    Apply,
    Cancel,
    Status,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub enum GitIndexOutcome {
    Ready,
    Applying,
    Applied,
    Cancelled,
    Unknown,
}

/// Only a durable completion can attest to the result. The other states
/// describe an observation made when a full checkout is opened.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub enum GitIndexStatus {
    Applied,
    Failed,
    Before,
    After,
    Diverged,
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub enum GitCommitIndexStatus {
    Same,
    Changed,
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub enum GitIntegrationHead {
    Original,
    Target,
    Other,
    Unknown,
}

/// Correlates a write with its originating click, without reusing the write ID.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
#[ts(export, export_to = "gitOperations/")]
pub enum GitSyncReceipt {
    FetchAll { id: String, last: bool },
    Pull { id: String },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub enum GitIndexRecovery {
    Unavailable,
    Push {
        id: String,
        #[ts(type = "number")]
        at: u64,
        operation: super::GitPushKind,
        status: GitIndexStatus,
    },
    Fetch {
        #[serde(skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        sync: Option<Box<GitSyncReceipt>>,
        id: String,
        #[ts(type = "number")]
        at: u64,
        status: GitIndexStatus,
    },
    Submodule {
        id: String,
        #[ts(type = "number")]
        at: u64,
        init: bool,
        oid: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        path: Option<String>,
        status: GitIndexStatus,
    },
    Discard {
        id: String,
        #[ts(type = "number")]
        at: u64,
        operation: super::GitDiscardKind,
        point: String,
        status: GitIndexStatus,
    },
    Reset {
        id: String,
        #[ts(type = "number")]
        at: u64,
        operation: super::GitResetKind,
        mode: super::GitResetMode,
        before: String,
        after: String,
        point: String,
        status: GitIndexStatus,
    },
    Stash {
        id: String,
        #[ts(type = "number")]
        at: u64,
        operation: super::GitStashKind,
        oid: String,
        status: GitIndexStatus,
    },
    Tag {
        id: String,
        #[ts(type = "number")]
        at: u64,
        deleting: bool,
        status: GitIndexStatus,
    },
    Remote {
        id: String,
        #[ts(type = "number")]
        at: u64,
        operation: super::GitRemoteKind,
        status: GitIndexStatus,
    },
    Branch {
        id: String,
        #[ts(type = "number")]
        at: u64,
        operation: super::GitBranchKind,
        head: Option<String>,
        target: String,
        status: GitIndexStatus,
    },
    Integration {
        #[serde(skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        sync: Option<Box<GitSyncReceipt>>,
        #[serde(skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        rewrite: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        empty: Option<bool>,
        stopped: bool,
        observed: GitIntegrationHead,
        index: GitCommitIndexStatus,
        id: String,
        #[ts(type = "number")]
        at: u64,
        operation: super::GitIntegrationKind,
        head: String,
        target: String,
        status: GitIndexStatus,
    },
    Conflict {
        #[serde(skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        head: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        empty: Option<bool>,
        stopped: bool,
        id: String,
        #[ts(type = "number")]
        at: u64,
        action: super::GitConflictAction,
        status: GitIndexStatus,
    },
    Commit {
        id: String,
        #[ts(type = "number")]
        at: u64,
        oid: String,
        status: GitIndexStatus,
        index: GitCommitIndexStatus,
    },
    Receipt {
        id: String,
        #[ts(type = "number")]
        at: u64,
        action: GitIndexAction,
        count: u32,
        lines: bool,
        status: GitIndexStatus,
    },
}
