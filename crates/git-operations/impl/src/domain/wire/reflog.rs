use serde::Serialize;
use ts_rs::TS;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub enum GitReflogReason {
    Commit,
    Amend,
    Checkout,
    Reset,
    Rebase,
    Merge,
    CherryPick,
    Revert,
    Pull,
    Fetch,
    Branch,
    Other,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub struct GitReflogEntry {
    pub previous: Option<String>,
    pub previous_available: bool,
    pub oid: String,
    pub available: bool,
    pub author: Option<String>,
    #[ts(type = "number")]
    pub timestamp: i64,
    pub reason: GitReflogReason,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub struct GitReflog {
    pub entries: Vec<GitReflogEntry>,
    pub truncated: bool,
}
