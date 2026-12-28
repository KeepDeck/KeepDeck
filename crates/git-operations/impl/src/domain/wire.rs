use keepdeck_lifecycle_api::{TeamId, WorkspaceId};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// The host stamps the selection before its first await. No path is accepted.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[ts(export, export_to = "gitOperations/")]
pub struct GitTarget {
    pub workspace: WorkspaceId,
    pub instance: String,
    #[ts(type = "number")]
    pub assigned_at: u64,
    pub team: Option<GitTeam>,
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
    pub extent: GitExtent,
    pub linked: bool,
    pub head: GitHead,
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
    Unborn { branch: String },
    Branch { branch: String, oid: String },
    Detached { oid: String },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub enum GitFailure {
    Unavailable,
    Revoked,
    Changed,
    NotCheckout,
    Busy,
}
