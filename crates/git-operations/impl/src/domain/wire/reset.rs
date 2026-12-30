use super::{GitName, GitStage};
use serde::{Deserialize, Serialize};
use std::fmt;
use ts_rs::TS;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub enum GitResetMode {
    Soft,
    Mixed,
    Hard,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub enum GitResetKind {
    Reset,
    RestoreReset,
}

#[derive(Clone, Eq, PartialEq, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
#[ts(export, export_to = "gitOperations/")]
pub enum GitResetAction {
    Reset { oid: String, mode: GitResetMode },
    Restore { id: String },
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[ts(export, export_to = "gitOperations/")]
pub struct GitResetRequest {
    pub version: String,
    #[ts(type = "number")]
    pub attempt: u64,
    pub action: GitResetAction,
}

#[derive(Clone, Eq, PartialEq, Serialize, TS)]
#[ts(export, export_to = "gitOperations/")]
pub struct GitResetPoint {
    pub id: String,
    pub before: String,
    pub after: String,
    pub mode: GitResetMode,
    pub branch: Option<GitName>,
    #[ts(type = "number")]
    pub timestamp: i64,
}

#[derive(Clone, Eq, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub struct GitResetFile {
    pub path: GitName,
    pub head: Option<GitStage>,
    pub index: Option<GitStage>,
    pub working: Option<GitStage>,
    pub next_head: Option<GitStage>,
    pub next_index: Option<GitStage>,
    pub next_working: Option<GitStage>,
}

#[derive(Clone, Eq, PartialEq, Serialize, TS)]
#[serde(tag = "kind", rename = "reset", rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub struct GitResetPlan {
    pub scope: String,
    pub token: String,
    pub version: String,
    pub operation: GitResetKind,
    pub mode: GitResetMode,
    pub branch: Option<GitName>,
    pub before: String,
    pub after: String,
    pub files: Vec<GitResetFile>,
    pub changes: bool,
    #[serde(skip)]
    pub(crate) source: Option<String>,
    #[serde(skip)]
    pub(crate) evidence: String,
}

impl GitResetPlan {
    pub(crate) fn point<'a>(&'a self, id: &'a str) -> &'a str {
        self.source.as_deref().unwrap_or(id)
    }

    pub(crate) fn changes(before: &str, after: &str, files: &[GitResetFile]) -> bool {
        before != after
            || files
                .iter()
                .any(|f| f.index != f.next_index || f.working != f.next_working)
    }

    pub(crate) fn claim(&self) -> keepdeck_lifecycle_api::BranchClaim {
        let mut claim = keepdeck_lifecycle_api::BranchClaim::default();
        if self.before != self.after {
            claim.updates_tip = true;
            if let Some(GitName::Text(branch)) = &self.branch {
                claim.names.push(branch.clone());
            }
        }
        claim
    }
}

impl fmt::Debug for GitResetPlan {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GitResetPlan")
            .field("operation", &self.operation)
            .field("mode", &self.mode)
            .finish_non_exhaustive()
    }
}
impl fmt::Debug for GitResetAction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GitResetAction").finish_non_exhaustive()
    }
}
impl fmt::Debug for GitResetPoint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GitResetPoint").finish_non_exhaustive()
    }
}
