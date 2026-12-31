use super::{failure, verify, Checkout, GitFailure, Pin, Tips};
use crate::domain::history::Base;
use crate::domain::wire::{GitBranchSummary, GitBranchTarget, GitMergeBase};
use keepdeck_git::{graph, refs, repo};
use std::sync::atomic::AtomicBool;

#[cfg(test)]
mod tests;

fn current(
    checkout: &Checkout,
    tips: &Tips,
    target: &GitBranchTarget,
    source: Base<'_>,
    cancelled: &AtomicBool,
) -> Result<(), GitFailure> {
    let dir = checkout.selected();
    let branch = repo::current_branch_with_cancel(dir, Some(cancelled))
        .map_err(|_| GitFailure::Unavailable)?;
    if branch != tips.branch {
        return Err(GitFailure::Stale);
    }
    let head = target.head.as_str();
    let base = target.base.oid();
    let reference = match source {
        Base::Named(name) => Some((name, base)),
        _ => None,
    };
    let endpoints = std::iter::once((b"HEAD".as_slice(), head)).chain(reference);
    if !refs::matches(dir, endpoints, cancelled).map_err(|_| GitFailure::Unavailable)? {
        return Err(GitFailure::Stale);
    }
    if matches!(source, Base::Creation) {
        let point = tips.creation.as_ref().ok_or(GitFailure::Stale)?;
        let branch = branch.as_deref().ok_or(GitFailure::Stale)?;
        if !point
            .matches(dir, branch, head, cancelled)
            .map_err(|_| GitFailure::Unavailable)?
        {
            return Err(GitFailure::Stale);
        }
    }
    Ok(())
}

// The caller brackets this with the checkout and shallow boundary checks.
// Only opening needs an ancestry probe. Subsequent pages own a pinned cursor.
pub(super) fn checked<T>(
    checkout: &Checkout,
    tips: &Tips,
    target: &GitBranchTarget,
    cancelled: &AtomicBool,
    opening: bool,
    read: impl FnOnce() -> Result<T, GitFailure>,
) -> Result<T, GitFailure> {
    let source = tips.branches.resolve(
        tips.head.as_deref(),
        tips.creation.as_ref().map(|point| point.oid.as_str()),
        target,
    )?;
    current(checkout, tips, target, source, cancelled)?;
    let result = (|| {
        if opening {
            let base = target.base.oid();
            let pinned = (!matches!(source, Base::VisibleCommit)).then_some(base);
            let starts = pinned
                .into_iter()
                .chain(tips.starts.iter().map(String::as_str));
            if !graph::contains_commit(checkout.selected(), base, starts, cancelled)
                .map_err(failure)?
            {
                return Err(GitFailure::Stale);
            }
        }
        read()
    })();
    current(checkout, tips, target, source, cancelled)?;
    result
}

pub(in crate::infrastructure) fn summary(
    pin: &Pin,
    tips: &Tips,
    scope: String,
    target: GitBranchTarget,
    cancelled: &AtomicBool,
) -> Result<GitBranchSummary, GitFailure> {
    let checkout = pin.checkout.get().ok_or(GitFailure::Revoked)?;
    verify(checkout, tips, cancelled)?;
    let result = checked(checkout, tips, &target, cancelled, true, || {
        graph::branch_summary(
            checkout.selected(),
            target.base.oid(),
            &target.head,
            cancelled,
        )
        .map_err(failure)
    });
    verify(checkout, tips, cancelled)?;
    let summary = result?;
    Ok(GitBranchSummary {
        scope,
        version: tips.version.clone(),
        target,
        head_only: summary.ahead,
        base_only: summary.behind,
        shallow: tips.boundary.is_shallow(),
        merge_base: match summary.merge_base {
            graph::MergeBase::Unique(oid) => GitMergeBase::Unique { oid },
            graph::MergeBase::Multiple => GitMergeBase::Multiple,
            graph::MergeBase::None => GitMergeBase::None,
        },
    })
}
