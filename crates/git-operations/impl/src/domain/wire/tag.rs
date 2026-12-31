use serde::{Deserialize, Serialize};
use std::fmt;
use ts_rs::TS;

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export, export_to = "gitOperations/")]
pub struct GitTagRef {
    pub name: super::GitName,
    pub oid: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
#[ts(export, export_to = "gitOperations/")]
pub enum GitTagFrom {
    Auto,
    Start,
    Tag { tag: GitTagRef },
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, TS)]
#[ts(export, export_to = "gitOperations/")]
pub struct GitTagRange {
    pub to: GitTagRef,
    pub from: Option<GitTagRef>,
}

#[derive(Clone, Eq, PartialEq, Deserialize, Serialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
#[ts(export, export_to = "gitOperations/")]
pub enum GitTagAction {
    Create {
        name: String,
        commit: String,
        message: Option<String>,
    },
    Delete {
        name: String,
        oid: String,
    },
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[ts(export, export_to = "gitOperations/")]
pub struct GitTagRequest {
    pub version: String,
    #[ts(type = "number")]
    pub attempt: u64,
    pub action: GitTagAction,
}

#[derive(Clone, Eq, PartialEq, Serialize, TS)]
#[ts(export, export_to = "gitOperations/")]
pub struct GitTag {
    pub name: String,
    pub oid: String,
    pub commit: String,
    pub message: Option<String>,
}

#[derive(Clone, Eq, PartialEq, Serialize, TS)]
#[serde(tag = "kind", rename = "tag", rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub struct GitTagPlan {
    pub scope: String,
    pub token: String,
    pub version: String,
    pub tag: GitTag,
    pub deleting: bool,
    #[serde(skip)]
    pub(crate) action: GitTagAction,
    #[serde(skip)]
    pub(crate) evidence: String,
}

impl fmt::Debug for GitTag {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GitTag").finish_non_exhaustive()
    }
}
impl fmt::Debug for GitTagAction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Create { .. } => "Create",
            Self::Delete { .. } => "Delete",
        })
    }
}
impl fmt::Debug for GitTagPlan {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GitTagPlan")
            .field("action", &self.action)
            .finish_non_exhaustive()
    }
}
