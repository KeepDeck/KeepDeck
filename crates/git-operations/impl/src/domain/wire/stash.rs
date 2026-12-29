use super::{GitName, GitStage};
use serde::{Deserialize, Serialize};
use std::fmt;
use ts_rs::TS;

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[ts(export, export_to = "gitOperations/")]
pub struct GitStashKey {
    pub position: u32,
    pub oid: String,
    #[ts(type = "number[]")]
    pub stamp: [u8; 32],
}

#[derive(Clone, Eq, PartialEq, Serialize, TS)]
#[ts(export, export_to = "gitOperations/")]
pub struct GitStashEntry {
    pub key: GitStashKey,
    pub message: String,
    #[ts(type = "number")]
    pub timestamp: i64,
}

#[derive(Clone, Eq, PartialEq, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
#[ts(export, export_to = "gitOperations/")]
pub enum GitStashAction {
    Save {
        indices: Vec<u32>,
        message: String,
    },
    Apply {
        key: GitStashKey,
        index: bool,
        pop: bool,
    },
    Drop {
        key: GitStashKey,
    },
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[ts(export, export_to = "gitOperations/")]
pub struct GitStashRequest {
    pub version: String,
    #[ts(type = "number")]
    pub attempt: u64,
    pub action: GitStashAction,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub enum GitStashKind {
    SaveStash,
    ApplyStash,
    PopStash,
    DropStash,
}

#[derive(Clone, Eq, PartialEq, Serialize, TS)]
#[ts(export, export_to = "gitOperations/")]
pub struct GitStashFile {
    pub path: GitName,
    pub base: Option<GitStage>,
    pub index: Option<GitStage>,
    pub working: Option<GitStage>,
    pub untracked: bool,
}

#[derive(Clone, Eq, PartialEq, Serialize, TS)]
#[serde(tag = "kind", rename = "stash", rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub struct GitStashPlan {
    pub scope: String,
    pub token: String,
    pub version: String,
    pub operation: GitStashKind,
    pub oid: String,
    pub files: Vec<GitStashFile>,
    pub conflicts: Vec<GitName>,
    pub retains: bool,
    #[serde(skip)]
    pub(crate) action: GitStashAction,
    #[serde(skip)]
    pub(crate) evidence: String,
}

impl fmt::Debug for GitStashEntry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GitStashEntry").finish_non_exhaustive()
    }
}

impl fmt::Debug for GitStashAction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.operation().fmt(f)
    }
}

impl fmt::Debug for GitStashPlan {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GitStashPlan")
            .field("operation", &self.operation)
            .finish_non_exhaustive()
    }
}
