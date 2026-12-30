use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub enum GitDirection {
    Fetch,
    Push,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub enum GitAccess {
    Anonymous,
    SystemCredentials,
    SshAgent,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[ts(export, export_to = "gitOperations/")]
pub struct GitContactRequest {
    #[serde(default)]
    pub purpose: GitContactPurpose,
    pub version: String,
    #[ts(type = "number")]
    pub attempt: u64,
    pub name: String,
    pub direction: GitDirection,
    pub access: GitAccess,
}

#[derive(Clone, Eq, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub struct GitContact {
    pub purpose: GitContactPurpose,
    pub scope: String,
    pub version: String,
    pub token: String,
    pub name: String,
    pub direction: GitDirection,
    pub access: GitAccess,
    pub address: String,
}

impl std::fmt::Debug for GitContact {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GitContact")
            .field("direction", &self.direction)
            .field("access", &self.access)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub struct GitAdvertisement {
    pub scope: String,
    pub version: String,
    pub branches: u32,
    pub tags: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub enum GitPushKind {
    PublishBranch,
    PublishTag,
    DeleteRemoteTag,
    DeleteRemoteBranch,
}

#[derive(Clone, Default, Eq, PartialEq, Deserialize, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub enum GitContactPurpose {
    #[default]
    Check,
    Submodule,
    Fetch,
    Prune,
    Pull {
        reference: String,
    },
    PublishBranch {
        branch: String,
        oid: String,
        reference: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        force: Option<GitForceLease>,
    },
    PublishTag {
        name: String,
        oid: String,
    },
    ReconcilePush {
        id: String,
    },
    DeleteBranch {
        reference: String,
        oid: String,
    },
    DeleteTag {
        name: String,
        oid: String,
    },
}

impl std::fmt::Debug for GitContactPurpose {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Check => "Check",
            Self::Submodule => "Submodule",
            Self::Fetch => "Fetch",
            Self::Prune => "Prune",
            Self::Pull { .. } => "Pull",
            Self::PublishBranch { .. } => "PublishBranch",
            Self::PublishTag { .. } => "PublishTag",
            Self::DeleteTag { .. } => "DeleteTag",
            Self::ReconcilePush { .. } => "ReconcilePush",
            Self::DeleteBranch { .. } => "DeleteBranch",
        })
    }
}

impl GitContactPurpose {
    pub(crate) fn allows(&self, direction: GitDirection) -> bool {
        match self {
            Self::Check => true,
            Self::Submodule => false, // Only a pinned gitlink can request this transport.
            Self::ReconcilePush { .. } => direction == GitDirection::Push,
            Self::Fetch | Self::Prune => direction == GitDirection::Fetch,
            Self::Pull { reference } => {
                direction == GitDirection::Fetch
                    && reference
                        .strip_prefix("refs/heads/")
                        .is_some_and(|s| !s.is_empty())
            }
            Self::PublishBranch { .. }
            | Self::PublishTag { .. }
            | Self::DeleteTag { .. }
            | Self::DeleteBranch { .. } => direction == GitDirection::Push,
        }
    }
}

#[derive(Clone, Eq, PartialEq, Deserialize, Serialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[ts(export, export_to = "gitOperations/")]
pub struct GitForceLease {
    pub token: String,
    pub expected: String,
    // Captured by the planner. Never accept this binding from the webview.
    #[serde(skip)]
    pub(crate) destination: String,
}

#[derive(Clone, Copy, Eq, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub enum GitPushMode {
    Normal,
    Diverged,
    Force,
}

#[derive(Clone, Eq, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub struct GitPushHistory {
    pub branch: String,
    pub mode: GitPushMode,
    pub outgoing: Vec<super::GitPlanEntry>,
    pub lost: Vec<super::GitPlanEntry>,
    #[ts(type = "number")]
    pub outgoing_total: u64,
    #[ts(type = "number")]
    pub lost_total: u64,
    #[serde(skip)]
    pub(crate) destination: String,
}

#[derive(Clone, Eq, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub struct GitPushPlan {
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub history: Option<GitPushHistory>,
    pub scope: String,
    pub version: String,
    pub token: String,
    pub name: String,
    pub reference: String,
    pub before: Option<String>,
    pub after: Option<String>,
    #[serde(skip)]
    pub(crate) contact: String,
}

impl std::fmt::Debug for GitPushPlan {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GitPushPlan")
            .field("deleting", &self.after.is_none())
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, TS)]
#[serde(untagged)]
#[ts(export, export_to = "gitOperations/")]
pub enum GitInspection {
    Advertisement(GitAdvertisement),
    Submodule(std::sync::Arc<super::GitSubmodulePlan>),
    Fetch(std::sync::Arc<GitFetchPlan>),
    Push(std::sync::Arc<GitPushPlan>),
    Checked(GitPushCheck),
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub struct GitPushCheck {
    pub scope: String,
    pub version: String,
    pub id: String,
    pub observation: GitPushObservation,
    pub observed: Option<String>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub enum GitPushObservation {
    Before,
    After,
    Diverged,
    Unadvertised,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub struct GitPendingPush {
    pub id: String,
    #[ts(type = "number")]
    pub at: u64,
    pub reference: String,
    pub before: Option<String>,
    pub after: Option<String>,
    pub remote: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub struct GitTrackingChange {
    pub reference: String,
    pub old: Option<String>,
    pub new: Option<String>,
}

#[derive(Clone, Eq, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub struct GitFetchPlan {
    pub scope: String,
    pub version: String,
    pub token: String,
    pub name: String,
    pub heads: u32,
    /// Exact advertised head requested by Pull, including unchanged refs.
    /// Absence never licenses integration of a stale local tracking ref.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub tip: Option<String>,
    pub prune: bool,
    pub changes: Vec<GitTrackingChange>,
    #[serde(skip)]
    pub(crate) contact: String,
}

impl std::fmt::Debug for GitFetchPlan {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GitFetchPlan")
            .field("heads", &self.heads)
            .field("prune", &self.prune)
            .field("changes", &self.changes.len())
            .finish_non_exhaustive()
    }
}
