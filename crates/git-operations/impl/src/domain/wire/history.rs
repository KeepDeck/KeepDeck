use super::GitName;
use keepdeck_discussions_api::GitReviewBase;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
#[ts(export, export_to = "gitOperations/")]
pub enum GitHistoryBase {
    Ref { name: GitName, oid: String },
    Commit { oid: String },
}

impl GitHistoryBase {
    pub(crate) fn oid(&self) -> &str {
        match self {
            Self::Ref { oid, .. } | Self::Commit { oid } => oid,
        }
    }
}

impl From<GitHistoryBase> for GitReviewBase {
    fn from(base: GitHistoryBase) -> Self {
        match base {
            GitHistoryBase::Commit { oid } => Self {
                oid,
                reference: None,
            },
            GitHistoryBase::Ref { oid, name } => Self {
                oid,
                reference: Some(name.bytes().to_vec()),
            },
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export, export_to = "gitOperations/")]
pub struct GitBranchTarget {
    pub head: String,
    pub base: GitHistoryBase,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub enum GitMergeBase {
    Unique { oid: String },
    None,
    Multiple,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub struct GitBranchSummary {
    pub scope: String,
    pub version: String,
    pub target: GitBranchTarget,
    #[ts(type = "number")]
    pub head_only: u64,
    #[ts(type = "number")]
    pub base_only: u64,
    pub merge_base: GitMergeBase,
    pub shallow: bool,
}
