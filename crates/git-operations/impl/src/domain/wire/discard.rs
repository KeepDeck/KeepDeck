use super::GitName;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub enum GitDiscardKind {
    Discard,
    RestoreDiscard,
}

#[derive(Clone, Eq, PartialEq, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
#[ts(export, export_to = "gitOperations/")]
pub enum GitDiscardAction {
    Discard { paths: Vec<GitName> },
    Restore { id: String },
}

impl std::fmt::Debug for GitDiscardAction {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GitDiscardAction").finish_non_exhaustive()
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export, export_to = "gitOperations/")]
pub struct GitDiscardRequest {
    pub version: String,
    #[ts(type = "number")]
    pub attempt: u64,
    pub action: GitDiscardAction,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, TS)]
#[ts(export, export_to = "gitOperations/")]
pub struct GitDiscardPoint {
    pub id: String,
    #[ts(type = "number")]
    pub timestamp: i64,
    pub count: u32,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, TS)]
#[ts(export, export_to = "gitOperations/")]
pub struct GitDiscardImage {
    pub mode: u32,
    #[ts(type = "number")]
    pub bytes: u64,
    pub digest: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, TS)]
#[ts(export, export_to = "gitOperations/")]
pub struct GitDiscardFile {
    pub path: GitName,
    pub before: Option<GitDiscardImage>,
    pub after: Option<GitDiscardImage>,
}

#[derive(Clone, Eq, PartialEq, Serialize, TS)]
#[serde(tag = "kind", rename = "discard")]
#[ts(export, export_to = "gitOperations/")]
pub struct GitDiscardPlan {
    pub scope: String,
    pub token: String,
    pub version: String,
    pub operation: GitDiscardKind,
    pub files: Vec<GitDiscardFile>,
    #[serde(skip)]
    pub(crate) source: Option<String>,
    #[serde(skip)]
    pub(crate) digest: [u8; 32],
    #[serde(skip)]
    pub(crate) index: Option<[u8; 32]>,
}

impl std::fmt::Debug for GitDiscardPlan {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GitDiscardPlan")
            .field("operation", &self.operation)
            .field("files", &self.files.len())
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub enum GitRecoveryKind {
    Discard,
    Reset,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export, export_to = "gitOperations/")]
pub struct GitRecoveryExport {
    pub version: String,
    pub kind: GitRecoveryKind,
    pub id: String,
}
