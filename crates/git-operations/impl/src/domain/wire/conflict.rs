use serde::{Deserialize, Serialize};
use std::fmt;
use ts_rs::TS;

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[ts(export, export_to = "gitOperations/")]
pub struct GitConflictRequest {
    pub version: String,
    pub index: u32,
    #[ts(type = "number")]
    pub attempt: u64,
}

#[derive(Clone, PartialEq, Eq, Serialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub enum GitConflictBlock {
    Common {
        text: String,
    },
    Conflict {
        ours: String,
        base: String,
        theirs: String,
    },
}

#[derive(Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub struct GitConflictFile {
    pub scope: String,
    pub version: String,
    pub index: u32,
    pub token: String,
    pub working: String,
    pub blocks: Vec<GitConflictBlock>,
}

#[derive(Clone, PartialEq, Eq, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[ts(export, export_to = "gitOperations/")]
pub struct GitResolutionRequest {
    pub version: String,
    pub index: u32,
    pub token: String,
    pub text: String,
}

// Keep file contents and tokens out of event and effect diagnostics.
impl fmt::Debug for GitConflictFile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GitConflictFile")
            .field("index", &self.index)
            .finish_non_exhaustive()
    }
}

impl fmt::Debug for GitResolutionRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GitResolutionRequest")
            .field("index", &self.index)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub enum GitResolutionOutcome {
    Saved,
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub enum GitConflictChoice {
    Working,
    Ours,
    Theirs,
    Delete,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
#[ts(export, export_to = "gitOperations/")]
pub enum GitConflictAction {
    Resolve {
        index: u32,
        choice: GitConflictChoice,
    },
    Continue,
    Skip,
    Abort,
}

#[derive(Clone, PartialEq, Eq, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[ts(export, export_to = "gitOperations/")]
pub struct GitConflictActionRequest {
    pub id: String,
    pub version: String,
    pub action: GitConflictAction,
    pub token: Option<String>,
    #[ts(type = "number")]
    pub attempt: u64,
}

impl fmt::Debug for GitConflictActionRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GitConflictActionRequest")
            .field("action", &self.action)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub enum GitConflictOutcome {
    Completed,
    Empty,
    Paused,
    Partial,
    Conflict,
    Unknown,
}
