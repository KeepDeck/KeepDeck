use super::{GitContent, GitName};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[ts(export, export_to = "gitOperations/")]
pub struct GitLocalRequest {
    pub version: String,
    #[ts(type = "number")]
    pub attempt: u64,
    pub index: u32,
    pub view: GitLocalView,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub enum GitLocalView {
    Staged,
    Working,
    Conflict {
        before: GitConflictSide,
        after: GitConflictSide,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub enum GitConflictSide {
    Base,
    Ours,
    Theirs,
    Working,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub struct GitComparison {
    pub scope: String,
    pub version: String,
    pub before: Option<GitFileVersion>,
    pub after: Option<GitFileVersion>,
    pub edits: Option<Vec<GitLineEdit>>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub struct GitLineEdit {
    pub before: u32,
    pub removed: u32,
    pub after: u32,
    pub added: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub struct GitFileVersion {
    pub path: GitName,
    pub mode: Option<u32>,
    pub oid: Option<String>,
    pub content: GitContent,
}
