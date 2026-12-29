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

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Deserialize, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub enum GitContactPurpose {
    #[default]
    Check,
    Fetch,
    Prune,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, TS)]
#[serde(untagged)]
#[ts(export, export_to = "gitOperations/")]
pub enum GitInspection {
    Advertisement(GitAdvertisement),
    Fetch(std::sync::Arc<GitFetchPlan>),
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
