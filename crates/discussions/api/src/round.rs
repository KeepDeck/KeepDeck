use serde::{Deserialize, Serialize};

/// Git inputs verified against the repository and worktree of the owning review.
/// Commit comparisons store their exact diff endpoints. Local comparisons also
/// pin the starting HEAD when their diff is against a mutable index or tree.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GitProvenance {
    pub kind: GitComparisonKind,
    pub before: Option<String>,
    pub after: Option<String>,
    pub base: Option<GitReviewBase>,
    pub branch: Option<Vec<u8>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum GitComparisonKind {
    Branch,
    Direct,
    MergeBase,
    Commit,
    Staged,
    Working,
    AgainstWorking,
    AgainstWorkingWithUntracked,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GitReviewBase {
    pub oid: String,
    pub reference: Option<Vec<u8>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum RoundChange {
    Unchanged,
    Continue,
    BaseChanged,
    HistoryChanged,
    BaseAndHistoryChanged,
    Separate,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct RoundPreview {
    pub previous: Option<GitProvenance>,
    pub proposed: Option<GitProvenance>,
    pub change: RoundChange,
}
