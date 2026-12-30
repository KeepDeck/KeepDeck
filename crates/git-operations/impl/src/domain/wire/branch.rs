use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
#[ts(export, export_to = "gitOperations/")]
pub enum GitBranchAction {
    Create { name: String },
    Restore { name: String },
    Rename { name: String },
    Delete,
    Switch,
    Detach,
}

/// Receipts record the operation without retaining local ref names.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub enum GitBranchKind {
    Create,
    Restore,
    Rename,
    Delete,
    Switch,
    Detach,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[ts(export, export_to = "gitOperations/")]
pub struct GitBranchRequest {
    pub version: String,
    pub action: GitBranchAction,
    pub target: String,
    pub reference: Option<String>,
    #[ts(type = "number")]
    pub attempt: u64,
}

#[derive(Clone, Eq, PartialEq, Serialize, TS)]
#[serde(tag = "kind", rename = "branch", rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub struct GitBranchPlan {
    pub scope: String,
    pub token: String,
    pub version: String,
    pub action: GitBranchAction,
    pub head: Option<String>,
    pub target: String,
    pub reference: Option<String>,
    pub branch: Option<String>,
    #[serde(skip)]
    pub(crate) evidence: String,
}

impl std::fmt::Debug for GitBranchPlan {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GitBranchPlan").finish_non_exhaustive()
    }
}

/// Ordinary errors retain their string representation. Only a branch
/// preview can suggest a registered worktree, without disclosing a path.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, TS)]
#[serde(untagged)]
#[ts(export, export_to = "gitOperations/")]
pub enum GitBranchRefusal {
    Failure(super::GitFailure),
    Occupied { occupied: Option<String> },
}

impl From<super::GitFailure> for GitBranchRefusal {
    fn from(error: super::GitFailure) -> Self {
        Self::Failure(error)
    }
}
