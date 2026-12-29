//! Read one side selected by the host. The caller verifies the checkout
//! and the owner's access around the whole comparison.

use crate::domain::wire::{GitContent, GitFailure};
use keepdeck_git::blob::{self, Body};
use keepdeck_git::checkout::Checkout;
use keepdeck_git::snapshot::{SnapshotError, WorktreeFile};
use std::sync::atomic::{AtomicBool, Ordering};

pub(super) fn blob(
    checkout: &Checkout,
    oid: &str,
    mode: u32,
    cancelled: &AtomicBool,
) -> Result<GitContent, GitFailure> {
    read(cancelled, || {
        blob::read_oid(checkout.selected(), oid, mode, cancelled)
            .map_err(|_| GitFailure::Unavailable)
    })
}

pub(super) fn worktree(
    checkout: &Checkout,
    entry: &WorktreeFile,
    cancelled: &AtomicBool,
) -> Result<GitContent, GitFailure> {
    read(cancelled, || {
        entry
            .read(checkout, cancelled)
            .map_err(|error| match error {
                SnapshotError::Changed => GitFailure::Stale,
                SnapshotError::Unavailable => GitFailure::Unavailable,
            })
    })
}

fn read(
    cancelled: &AtomicBool,
    load: impl FnOnce() -> Result<Body, GitFailure>,
) -> Result<GitContent, GitFailure> {
    if cancelled.load(Ordering::Acquire) {
        return Err(GitFailure::Stale);
    }
    let result = load().map(|body| match body {
        Body::Bytes(bytes) => {
            let size = bytes.len() as u64;
            match String::from_utf8(bytes) {
                Ok(text) if !text.contains('\0') => GitContent::Text { text },
                _ => GitContent::Binary { size },
            }
        }
        Body::TooLarge { size } => GitContent::TooLarge { size },
        Body::Symlink => GitContent::Symlink,
        Body::Gitlink => GitContent::Gitlink,
    });
    if cancelled.load(Ordering::Acquire) {
        return Err(GitFailure::Stale);
    }
    result
}

#[cfg(test)]
mod tests;
