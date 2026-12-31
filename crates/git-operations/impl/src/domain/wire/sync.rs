use super::{GitAccess, GitConflictOutcome, GitDirection, GitFailure};
use serde::{Deserialize, Serialize};
use std::fmt;
use ts_rs::TS;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub enum GitSyncStrategy {
    FfOnly,
    Merge,
    Rebase,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[ts(export, export_to = "gitOperations/")]
pub struct GitSyncPreferences {
    pub remote: Option<String>,
    pub pull: GitSyncStrategy,
    pub access: Vec<GitSyncAccess>,
}

#[derive(Clone, Eq, PartialEq, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[ts(export, export_to = "gitOperations/")]
pub struct GitSyncAccess {
    pub remote: String,
    pub address: String,
    pub direction: GitDirection,
    pub access: GitAccess,
}

impl fmt::Debug for GitSyncAccess {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GitSyncAccess")
            .field("access", &self.access)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub enum GitSyncReason {
    ChooseRemote,
    ChooseAccess,
    DifferentAddress,
    DifferentBranch,
    Publish,
}

#[derive(Clone, Eq, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub struct GitSyncOption {
    pub intent_id: String,
    pub remote: String,
    pub address: String,
    pub access: GitAccess,
    pub reference: Option<String>,
    pub primary: bool,
    pub reason: Option<GitSyncReason>,
}

impl fmt::Debug for GitSyncOption {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GitSyncOption")
            .field("primary", &self.primary)
            .field("reason", &self.reason)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub struct GitSyncOptions {
    pub scope: String,
    pub version: String,
    pub fetch: Vec<GitSyncOption>,
    pub pull: Vec<GitSyncOption>,
    pub push: Vec<GitSyncOption>,
    pub fetch_all: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub struct GitSyncResult {
    pub outcome: GitConflictOutcome,
    pub updated: u32,
    pub fetched: Vec<String>,
    pub failure: Option<GitFailure>,
}
