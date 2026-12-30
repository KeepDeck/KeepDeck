use super::{GitAccess, GitContact, GitName};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use ts_rs::TS;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub enum GitSubmoduleState {
    Unknown,
    Uninitialized,
    Checkout {
        oid: String,
        staged: bool,
        unstaged: bool,
        untracked: bool,
        conflicted: bool,
        nested: bool,
        absorbed: bool,
    },
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, TS)]
#[ts(export, export_to = "gitOperations/")]
pub struct GitSubmodule {
    pub path: GitName,
    pub index: Option<String>,
    pub head: Option<String>,
    pub state: GitSubmoduleState,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[ts(export, export_to = "gitOperations/")]
pub struct GitSubmoduleRequest {
    pub version: String,
    #[ts(type = "number")]
    pub attempt: u64,
    pub path: String,
    pub index: String,
    pub current: Option<String>,
    pub access: Option<GitAccess>,
}

#[derive(Clone, Eq, PartialEq, Serialize, TS)]
#[serde(tag = "kind", rename = "submodule", rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub struct GitSubmodulePlan {
    pub scope: String,
    pub version: String,
    pub token: String,
    pub path: String,
    pub index: String,
    pub current: Option<String>,
    pub address: Option<String>,
    #[serde(skip)]
    pub(crate) contact: Option<String>,
}

impl std::fmt::Debug for GitSubmodulePlan {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GitSubmodulePlan").finish_non_exhaustive()
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, TS)]
#[serde(untagged)]
#[ts(export, export_to = "gitOperations/")]
pub enum GitSubmodulePreview {
    Local(Arc<GitSubmodulePlan>),
    Contact(Arc<GitContact>),
}
