use serde::Serialize;
use ts_rs::TS;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, TS)]
#[ts(export, export_to = "gitOperations/")]
pub struct GitBranchCreation {
    pub oid: String,
    pub branch: Option<super::GitName>,
}
