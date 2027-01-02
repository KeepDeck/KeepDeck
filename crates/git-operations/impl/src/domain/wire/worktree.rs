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
    /// Identifies a verified linked checkout whatever its HEAD. Grants nothing.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub registration: Option<String>,
}

/// A project inventory is display data. Its rows carry no local action ID.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub struct GitProjectWorktrees {
    pub repositories: Vec<GitProjectRepository>,
    pub unavailable: Vec<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub struct GitProjectRepository {
    pub folder_id: Option<String>,
    pub folder_path: String,
    pub current: bool,
    pub worktrees: Vec<GitProjectWorktree>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub struct GitProjectWorktree {
    pub path: String,
    pub head: Option<String>,
    pub branch: Option<String>,
    pub main: bool,
    pub locked: bool,
    pub available: bool,
    pub project_folder: bool,
    pub teams: Vec<keepdeck_lifecycle_api::TeamId>,
    /// Identifies a verified linked checkout whatever its HEAD. Grants nothing.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub registration: Option<String>,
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
