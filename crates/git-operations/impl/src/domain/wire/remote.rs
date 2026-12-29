use serde::{Deserialize, Serialize};
use std::fmt;
use ts_rs::TS;

#[derive(Clone, Eq, PartialEq, Serialize, TS)]
#[ts(export, export_to = "gitOperations/")]
pub struct GitRemote {
    pub name: String,
    pub url: Option<String>,
    pub push: Option<String>,
}

#[derive(Clone, Eq, PartialEq, Deserialize, Serialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
#[ts(export, export_to = "gitOperations/")]
pub enum GitRemoteAction {
    Add {
        name: String,
        url: String,
        push: Option<String>,
    },
    SetUrl {
        name: String,
        url: String,
        push: Option<String>,
    },
    Rename {
        name: String,
        #[serde(rename = "newName")]
        new_name: String,
    },
    Remove {
        name: String,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub enum GitRemoteKind {
    Add,
    SetUrl,
    Rename,
    Remove,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[ts(export, export_to = "gitOperations/")]
pub struct GitRemoteRequest {
    pub version: String,
    pub action: GitRemoteAction,
    #[ts(type = "number")]
    pub attempt: u64,
}

#[derive(Clone, Eq, PartialEq, Serialize, TS)]
#[serde(tag = "kind", rename = "remote", rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub struct GitRemotePlan {
    pub scope: String,
    pub token: String,
    pub version: String,
    pub action: GitRemoteAction,
    pub old_url: Option<String>,
    pub old_push: Option<String>,
    pub branches: Vec<String>,
    pub refs: Vec<String>,
    #[serde(skip)]
    pub(crate) evidence: String,
}

impl GitRemoteAction {
    pub(crate) fn operation(&self) -> GitRemoteKind {
        match self {
            Self::Add { .. } => GitRemoteKind::Add,
            Self::SetUrl { .. } => GitRemoteKind::SetUrl,
            Self::Rename { .. } => GitRemoteKind::Rename,
            Self::Remove { .. } => GitRemoteKind::Remove,
        }
    }
}

// Neither accepted nor rejected addresses belong in host diagnostics.
impl fmt::Debug for GitRemote {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GitRemote").finish_non_exhaustive()
    }
}
impl fmt::Debug for GitRemoteAction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.operation().fmt(f)
    }
}
impl fmt::Debug for GitRemotePlan {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GitRemotePlan")
            .field("action", &self.action)
            .finish_non_exhaustive()
    }
}
