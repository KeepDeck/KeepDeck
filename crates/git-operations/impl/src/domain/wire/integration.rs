use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub enum GitIntegrationKind {
    CherryPick,
    Revert,
    Merge,
    Rebase,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub enum GitRelation {
    Single,
    Current,
    FastForward,
    Diverged,
}

#[derive(Clone, Eq, PartialEq, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[ts(export, export_to = "gitOperations/")]
pub struct GitCommitPlanRequest {
    pub version: String,
    pub message: String,
    pub amend: bool,
    pub public_key: Option<String>,
    #[ts(type = "number")]
    pub attempt: u64,
}

impl std::fmt::Debug for GitCommitPlanRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GitCommitPlanRequest")
            .field("attempt", &self.attempt)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub struct GitAmend {
    pub replaced: String,
    pub parents: Vec<String>,
    pub published: bool,
}

#[derive(Clone, Eq, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub struct GitCommitPlan {
    pub scope: String,
    pub token: String,
    pub version: String,
    pub tree: String,
    pub amend: Option<GitAmend>,
    pub fingerprint: Option<String>,
}

impl std::fmt::Debug for GitCommitPlan {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GitCommitPlan")
            .field("amend", &self.amend)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[ts(export, export_to = "gitOperations/")]
pub struct GitPlanRequest {
    pub version: String,
    pub kind: GitIntegrationKind,
    #[ts(optional)]
    pub rewrite: Option<GitRewriteRequest>,
    #[ts(optional)]
    pub mainline: Option<String>,
    pub target: String,
    pub reference: Option<String>,
    #[ts(type = "number")]
    pub attempt: u64,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub struct GitPlanEntry {
    pub oid: String,
    pub subject: String,
}

#[derive(Clone, Eq, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub struct GitIntegrationPlan {
    pub scope: String,
    pub token: String,
    pub version: String,
    pub kind: GitIntegrationKind,
    pub head: String,
    pub target: String,
    pub reference: Option<String>,
    pub branch: String,
    pub relation: GitRelation,
    pub commits: Vec<GitPlanEntry>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub rewrite: Option<GitRewritePlan>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub mainline: Option<String>,
    pub published: bool,
}

impl std::fmt::Debug for GitIntegrationPlan {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GitIntegrationPlan")
            .field("kind", &self.kind)
            .field("relation", &self.relation)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, PartialEq, Eq, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[ts(export, export_to = "gitOperations/")]
pub struct GitStartRequest {
    pub id: String,
    pub token: String,
}

impl std::fmt::Debug for GitStartRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GitStartRequest")
            .field("id", &self.id)
            .finish()
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "gitOperations/")]
pub enum GitRewriteAction {
    Pick,
    Squash,
    Fixup,
    Edit,
    Drop,
}

#[derive(Clone, Eq, PartialEq, Deserialize, Serialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[ts(export, export_to = "gitOperations/")]
pub struct GitRewriteStep {
    pub oid: String,
    pub action: GitRewriteAction,
    /// Optional replacement message for the resulting group at this step.
    pub message: Option<String>,
}

impl std::fmt::Debug for GitRewriteStep {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GitRewriteStep")
            .field("action", &self.action)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Eq, PartialEq, Deserialize, Serialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
#[ts(export, export_to = "gitOperations/")]
pub enum GitRewriteRequest {
    Plan {
        steps: Option<Vec<GitRewriteStep>>,
    },
    Acknowledge {
        id: String,
    },
    Resume {
        id: String,
        abort: bool,
        message: Option<String>,
    },
}

#[derive(Clone, Eq, PartialEq, Deserialize, Serialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[ts(export, export_to = "gitOperations/")]
pub struct GitRewriteGroup {
    pub members: Vec<String>,
    pub message: String,
}

#[derive(Clone, Eq, PartialEq, Deserialize, Serialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[ts(export, export_to = "gitOperations/")]
pub struct GitRewritePlan {
    pub steps: Vec<GitRewriteStep>,
    pub groups: Vec<GitRewriteGroup>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub resume: Option<GitRewriteResume>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub acknowledge: Option<String>,
    /// A read-only initial draft or legacy stop needs a replacement message.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub needs_message: Option<bool>,
}

#[derive(Clone, Eq, PartialEq, Deserialize, Serialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[ts(export, export_to = "gitOperations/")]
pub struct GitRewriteResume {
    pub id: String,
    pub group: u32,
    pub abort: bool,
    pub stamp: String,
}

#[derive(Clone, Eq, PartialEq, Serialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
#[ts(export, export_to = "gitOperations/")]
pub enum GitRewriteStatus {
    Unknown,
    Recoverable {
        id: String,
    },
    Paused {
        id: String,
        branch: String,
        target: String,
        group: u32,
        total: u32,
        oid: String,
        message: String,
        conflict: bool,
        blocked: bool,
        can_abort: bool,
        can_continue: bool,
    },
}

impl std::fmt::Debug for GitRewriteRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GitRewriteRequest").finish_non_exhaustive()
    }
}
impl std::fmt::Debug for GitRewriteStatus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GitRewriteStatus").finish_non_exhaustive()
    }
}
