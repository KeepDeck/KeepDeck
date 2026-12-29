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
