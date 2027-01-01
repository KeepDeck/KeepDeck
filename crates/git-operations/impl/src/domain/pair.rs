//! A comparison of two commits, named by what its round recorded and never
//! by where the branches are today.
use super::reading::Name;
use super::wire::{GitCommitKind, GitName};
use keepdeck_discussions_api::anchor::Comparison;
use keepdeck_discussions_api::{GitComparisonKind, GitProvenance};
use serde::Serialize;

/// Why the code of a comparison cannot be opened. Nothing else is shown in
/// its place.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Closed {
    /// The round was saved before its source was.
    SourceUnknown,
    /// It compared the index or the files, which no commit holds.
    NotCommits,
    /// The repository no longer has one of the two commits.
    CommitMissing,
    BaseMissing,
    NoCommonBase,
    MultipleBases,
}

/// The exact ends of a comparison, for a reader outside the host.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Ends {
    kind: GitComparisonKind,
    before: Option<String>,
    after: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    base: Option<Base>,
    branch: Option<GitName>,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
struct Base {
    oid: String,
    reference: Option<GitName>,
}

impl From<&GitProvenance> for Ends {
    fn from(source: &GitProvenance) -> Self {
        Self {
            kind: source.kind,
            before: source.before.clone(),
            after: source.after.clone(),
            base: source.base.as_ref().map(|base| Base {
                oid: base.oid.clone(),
                reference: base.reference.clone().map(Into::into),
            }),
            branch: source.branch.clone().map(Into::into),
        }
    }
}

/// One changed file of a comparison.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Entry {
    pub index: u32,
    pub change: GitCommitKind,
    #[serde(flatten)]
    pub name: Name,
    /// The earlier path of a renamed or copied file.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from: Option<Name>,
}

/// The identity that the page gave the same two commits.
pub(crate) fn comparison(source: &GitProvenance) -> Option<Comparison> {
    let GitProvenance {
        kind,
        before,
        after,
        base,
        ..
    } = source.clone();
    Some(match kind {
        GitComparisonKind::Branch | GitComparisonKind::Direct => Comparison::Direct {
            left: before?,
            right: after?,
        },
        GitComparisonKind::MergeBase => Comparison::MergeBase {
            left: base?.oid,
            right: after?,
            base: before?,
        },
        GitComparisonKind::Commit => Comparison::Commit {
            parent: before,
            commit: after?,
        },
        GitComparisonKind::Staged
        | GitComparisonKind::Working
        | GitComparisonKind::AgainstWorking
        | GitComparisonKind::AgainstWorkingWithUntracked => return None,
    })
}
