//! Divergence of pinned commits. No graph rows or ref lookups are needed.

use super::{cmd, guard, is_commit_sha, Error};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Debug, PartialEq, Eq)]
pub enum MergeBase {
    Unique(String),
    None,
    Multiple,
}

#[derive(Debug, PartialEq, Eq)]
pub struct BranchSummary {
    /// Commits in base..head, including merges.
    pub ahead: u64,
    /// Commits in head..base.
    pub behind: u64,
    pub merge_base: MergeBase,
}

pub(super) fn check_pair(base: &str, head: &str) -> Result<(), Error> {
    if base.len() != head.len()
        || [base, head]
            .iter()
            .any(|id| !is_commit_sha(id) || id.bytes().all(|b| b == b'0'))
    {
        return Err(Error::InvalidRecord);
    }
    Ok(())
}

/// The caller verifies both commit IDs against its checkout snapshot.
/// Page the same selection with `super::Cursor::range(repo, head, Some(base))`.
pub fn branch_summary(
    repo: &Path,
    base: &str,
    head: &str,
    cancelled: &AtomicBool,
) -> Result<BranchSummary, Error> {
    if cancelled.load(Ordering::Acquire) {
        return Err(Error::Cancelled);
    }
    if base.eq_ignore_ascii_case(head) {
        check_pair(base, head)?;
        return Ok(BranchSummary {
            ahead: 0,
            behind: 0,
            merge_base: MergeBase::Unique(head.to_ascii_lowercase()),
        });
    }
    let active = |err| {
        if cancelled.load(Ordering::Acquire) {
            Error::Cancelled
        } else {
            err
        }
    };
    let (behind, ahead) = counts(repo, Some(base), head, cancelled).map_err(active)?;
    let merge_base = merge_base(repo, base, head, cancelled).map_err(active)?;
    Ok(BranchSummary {
        ahead,
        behind,
        merge_base,
    })
}

/// Left-only, then right-only. A new push destination has no left tip.
pub(crate) fn counts(
    repo: &Path,
    base: Option<&str>,
    head: &str,
    cancelled: &AtomicBool,
) -> Result<(u64, u64), Error> {
    check_pair(base.unwrap_or(head), head)?;
    let range = base.map_or_else(|| head.to_owned(), |base| format!("{base}...{head}"));
    let counts = guard::read_with_cancel(
        repo,
        &[
            "rev-list",
            "--left-right",
            "--count",
            "--end-of-options",
            &range,
            "--",
        ],
        64,
        Some(cancelled),
    )?;
    let (left, right) = std::str::from_utf8(&counts.bytes)
        .ok()
        .filter(|_| !counts.truncated)
        .and_then(|v| v.strip_suffix('\n'))
        .and_then(|v| v.split_once('\t'))
        .ok_or(Error::InvalidRecord)?;
    Ok((
        left.parse().map_err(|_| Error::InvalidRecord)?,
        right.parse().map_err(|_| Error::InvalidRecord)?,
    ))
}

pub(crate) fn merge_base(
    repo: &Path,
    left: &str,
    right: &str,
    cancelled: &AtomicBool,
) -> Result<MergeBase, Error> {
    // One complete OID plus LF. A second best ancestor rules out a
    // unique boundary, however many more there might be.
    let (git, shown) = guard::command(repo, &["merge-base", "--all", "--", left, right]);
    let Some(out) = cmd::lookup(git, shown, left.len() + 1, cancelled, "")? else {
        return Ok(MergeBase::None);
    };
    let id = std::str::from_utf8(&out.bytes)
        .ok()
        .and_then(|v| v.strip_suffix('\n'))
        .filter(|v| v.len() == left.len() && is_commit_sha(v))
        .ok_or(Error::InvalidRecord)?;
    Ok(if out.truncated {
        MergeBase::Multiple
    } else {
        MergeBase::Unique(id.to_owned())
    })
}
