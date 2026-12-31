use super::{GitFileVersion, GitHistoryBase, GitName};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
#[ts(export, export_to = "gitOperations/")]
pub enum GitRangeChoice {
    Direct {
        left: String,
        right: String,
    },
    MergeBase {
        left: String,
        right: String,
    },
    Branch {
        left: String,
        right: String,
        base: GitHistoryBase,
    },
    Working {
        left: String,
        version: String,
        untracked: bool,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[ts(export, export_to = "gitOperations/")]
pub struct GitRangeExport {
    pub version: String,
    #[ts(type = "number")]
    pub attempt: u64,
    pub selection: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[ts(export, export_to = "gitOperations/")]
pub struct GitCommitRange {
    pub commit: String,
    pub parent: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub struct GitCommitPage {
    pub scope: String,
    pub version: String,
    pub range: GitCommitRange,
    pub selection: String,
    pub changes: Vec<GitCommitChange>,
    pub next: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub struct GitCommitChange {
    pub index: u32,
    pub kind: GitCommitKind,
    pub score: Option<u8>,
    pub before: Option<GitCommitSide>,
    pub after: Option<GitCommitSide>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub enum GitCommitKind {
    Added,
    Deleted,
    Modified,
    TypeChanged,
    Renamed,
    Copied,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub struct GitCommitSide {
    pub path: GitName,
    pub mode: u32,
    pub oid: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[ts(export, export_to = "gitOperations/")]
pub struct GitCommitRequest {
    pub version: String,
    #[ts(type = "number")]
    pub attempt: u64,
    pub selection: String,
    pub index: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[ts(export, export_to = "gitOperations/")]
pub struct GitFileRequest {
    pub version: String,
    #[ts(type = "number")]
    pub attempt: u64,
    pub commit: String,
    pub path: GitName,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub struct GitFile {
    pub scope: String,
    pub version: String,
    pub file: GitFileVersion,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub enum GitTraceMode {
    History,
    Blame,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[ts(export, export_to = "gitOperations/")]
pub struct GitTraceRequest {
    pub version: String,
    #[ts(type = "number")]
    pub attempt: u64,
    pub commit: String,
    pub path: GitName,
    pub mode: GitTraceMode,
    pub offset: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub struct GitTracePage {
    pub scope: String,
    pub version: String,
    pub rows: Vec<super::GitGraphRow>,
    pub lines: Vec<u32>,
    pub next_offset: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub limited: Option<bool>,
}
