use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, TS)]
#[ts(export, export_to = "gitOperations/")]
pub struct GitWorktree {
    pub id: String,
    pub path: String,
    pub head: Option<String>,
    pub branch: Option<String>,
    pub main: bool,
    pub bare: bool,
    pub locked: bool,
    pub prunable: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
#[ts(export, export_to = "gitOperations/")]
pub enum GitWorktreeAction {
    Create {
        path: String,
        branch: String,
        commit: String,
        #[serde(rename = "newBranch")]
        new_branch: bool,
    },
    Detach {
        path: String,
        commit: String,
    },
    Move {
        id: String,
        path: String,
    },
    Lock {
        id: String,
    },
    Unlock {
        id: String,
    },
    Remove {
        id: String,
    },
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[ts(export, export_to = "gitOperations/")]
pub struct GitWorktreeRequest {
    pub version: String,
    pub action: GitWorktreeAction,
    #[ts(type = "number")]
    pub attempt: u64,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, TS)]
#[serde(tag = "kind", rename = "worktree", rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub struct GitWorktreePlan {
    pub scope: String,
    pub token: String,
    pub version: String,
    pub action: GitWorktreeAction,
    pub path: String,
    pub head: String,
    pub branch: Option<String>,
    #[serde(skip)]
    pub(crate) evidence: String,
}
