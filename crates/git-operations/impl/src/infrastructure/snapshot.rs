//! Convert a completed checkout observation to the public wire types.
//! Paths never cross this boundary as lossy strings.

use crate::domain::wire::{
    GitBranchCreation, GitChange, GitDetail, GitFailure, GitMovement, GitOperation,
    GitRebaseBackend, GitReference, GitRepository, GitSnapshot, GitStage,
};
use keepdeck_git::operation::{Operation, RebaseBackend};
use keepdeck_git::snapshot::{self, SnapshotError};
use keepdeck_git::status::{Stage, StatusEntry, StatusKind, Tracked};
use std::sync::Arc;

// A changed observation invalidates a request based on an earlier snapshot.
// During discovery the caller can instead retry with a fresh checkout.
pub(super) fn failure(error: SnapshotError, changed: GitFailure) -> GitFailure {
    match error {
        SnapshotError::Changed => changed,
        SnapshotError::Unavailable => GitFailure::Unavailable,
        SnapshotError::ExternalFilter => GitFailure::ExternalFilter,
    }
}

pub(super) fn read(
    pin: &super::Pin,
    journal: Option<&super::journal::Journal>,
    scope: String,
    include_shared: bool,
    preload: Option<&super::graph::Shared>,
) -> Result<GitSnapshot, GitFailure> {
    let checkout = pin.checkout.get().ok_or(GitFailure::Revoked)?;
    // Only the interactive checkout snapshot feeds the sync toolbar.
    let configuration =
        (include_shared && journal.is_some()).then(|| super::sync::configuration(checkout));
    let observation = snapshot::read_with_history(checkout, include_shared, |first| {
        if let Some(shared) = preload {
            shared.preload(checkout, first);
        }
    })
    .map_err(|error| failure(error, GitFailure::Changed))?;
    if observation.refs.is_some() {
        super::graph::prepare(pin, &observation)?;
    }
    let head = super::git_head(observation.status.branch.clone(), observation.status.oid.clone())?;
    let sync_source = configuration.map(|configuration| {
        Arc::new(super::sync::Source::capture(
            checkout, &observation, &head, configuration,
        ))
    });
    let status = observation.status;
    let repository = match (
        include_shared,
        observation.refs,
        observation.graph_version,
        observation.operation,
    ) {
        (true, Some(refs), Some(graph_version), Some(operation)) => Some(GitRepository {
            graph_version,
            creation: observation.creation.map(|point| GitBranchCreation {
                oid: point.oid,
                branch: point.branch.map(Into::into),
            }),
            upstream: status.upstream.map(|s| s.into_vec().into()),
            ahead: status.ahead,
            behind: status.behind,
            refs: refs
                .into_iter()
                .map(|reference| GitReference {
                    name: reference.name.into(),
                    oid: reference.oid,
                    commit: reference.commit,
                    tag_date: reference.tag_date,
                    symbolic: reference.symbolic.map(Into::into),
                    upstream: reference.upstream.map(Into::into),
                })
                .collect(),
            operation: journal
                .and_then(|journal| super::rewrite::status(journal, checkout, &observation.version))
                .map_or_else(
                    || operation.into(),
                    |status| GitOperation::Rewrite { status },
                ),
            stop_match: observation
                .stop
                .and_then(|marker| journal?.matching_stop(checkout, marker)),
            resolved: observation.resolved.into_iter().map(Into::into).collect(),
        }),
        (false, None, None, None) => None,
        _ => return Err(GitFailure::Changed),
    };
    let result = GitSnapshot {
        scope,
        head,
        version: observation.version,
        submodules_unchecked: status.submodules_unchecked,
        changes: Arc::new(
            status
                .entries
                .into_iter()
                .map(change)
                .collect::<Result<_, _>>()?,
        ),
        repository,
    };
    *pin.local.lock().unwrap() = Some(Arc::new(super::comparison::Local {
        version: result.version.clone(),
        changes: result.changes.clone(),
        files: observation.worktree,
    }));
    *pin.sync_source.lock().unwrap() = sync_source;
    Ok(result)
}

fn tracked(t: Tracked, movement: Option<GitMovement>) -> GitDetail {
    GitDetail::Tracked {
        head: t.head.into(),
        index: t.index.into(),
        sub: t.sub.into_iter().map(char::from).collect(),
        worktree_mode: t.worktree_mode,
        movement,
    }
}

fn change(entry: StatusEntry) -> Result<GitChange, GitFailure> {
    let detail = match entry.kind {
        StatusKind::Untracked => GitDetail::Untracked,
        StatusKind::Ordinary(t) => tracked(*t, None),
        StatusKind::RenameOrCopy {
            tracked: t,
            code,
            score,
        } => {
            let from = entry.orig_path.ok_or(GitFailure::Unavailable)?;
            tracked(
                *t,
                Some(GitMovement {
                    from: from.into_vec().into(),
                    code,
                    score,
                }),
            )
        }
        StatusKind::Unmerged(c) => GitDetail::Unmerged {
            base: c.base.into(),
            ours: c.ours.into(),
            theirs: c.theirs.into(),
            worktree_mode: c.worktree_mode,
            sub: c.sub.into_iter().map(char::from).collect(),
        },
    };
    Ok(GitChange {
        path: entry.path.into_vec().into(),
        staged: entry.staged,
        unstaged: entry.unstaged,
        detail,
    })
}

impl From<Stage> for GitStage {
    fn from(stage: Stage) -> Self {
        Self {
            mode: stage.mode,
            oid: stage.oid.into(),
        }
    }
}

impl From<Operation> for GitOperation {
    fn from(operation: Operation) -> Self {
        match operation {
            Operation::None => Self::None,
            Operation::Merge { heads } => Self::Merge { heads },
            Operation::Rebase {
                backend,
                progress,
                head,
                onto,
            } => Self::Rebase {
                backend: match backend {
                    RebaseBackend::Apply => GitRebaseBackend::Apply,
                    RebaseBackend::Merge => GitRebaseBackend::Merge,
                },
                step: progress.step,
                total: progress.total,
                head,
                onto,
            },
            Operation::Am { progress } => Self::Am {
                step: progress.step,
                total: progress.total,
            },
            Operation::CherryPick { head, sequenced } => Self::CherryPick { head, sequenced },
            Operation::Revert { head, sequenced } => Self::Revert { head, sequenced },
            Operation::Incomplete => Self::Incomplete,
            Operation::Ambiguous => Self::Ambiguous,
        }
    }
}
