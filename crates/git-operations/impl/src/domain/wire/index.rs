use super::{GitName, GitStage};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub enum GitIndexAction {
    Stage,
    Unstage,
}

/// Positions refer to the accepted status, never to the sorted view.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[ts(export, export_to = "gitOperations/")]
pub struct GitIndexRequest {
    pub version: String,
    #[ts(type = "number")]
    pub attempt: u64,
    pub action: GitIndexAction,
    pub indices: Vec<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub struct GitIndexPlan {
    pub id: String,
    pub action: GitIndexAction,
    pub changes: Vec<GitIndexChange>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub struct GitIndexChange {
    pub path: GitName,
    pub before: Option<GitStage>,
    pub after: Option<GitStage>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub enum GitIndexDecision {
    Apply,
    Cancel,
    Status,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub enum GitIndexOutcome {
    Ready,
    Applying,
    Applied,
    Cancelled,
    Unknown,
}
