use super::{content, Pin};
use crate::domain::comparison::{sides, Side};
use crate::domain::wire::{GitChange, GitComparison, GitFailure, GitFileVersion, GitLocalRequest};
use keepdeck_git::checkout::Checkout;
use keepdeck_git::snapshot::WorktreeFile;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// Share the same rows the plugin saw. Only the worker gets the file stamps.
pub(super) struct Local {
    pub(super) version: String,
    pub(super) changes: Arc<Vec<GitChange>>,
    pub(super) files: Vec<WorktreeFile>,
}

#[derive(Default)]
pub(super) struct Pending(pub(super) Arc<AtomicBool>);

impl Drop for Pending {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

impl Local {
    pub(super) fn read(
        &self,
        pin: &Pin,
        scope: String,
        request: GitLocalRequest,
        cancelled: &AtomicBool,
    ) -> Result<GitComparison, GitFailure> {
        if self.version != request.version || cancelled.load(Ordering::Acquire) {
            return Err(GitFailure::Stale);
        }
        let checkout = pin.checkout.get().ok_or(GitFailure::Revoked)?;
        let index = request.index as usize;
        let change = self.changes.get(index).ok_or(GitFailure::Stale)?;
        let (before, after) = sides(change, &request.view)?;
        let load = |side| self.read_side(checkout, index, side, cancelled);
        checkout.verify().map_err(|_| GitFailure::Changed)?;
        let result = (|| {
            Ok(GitComparison {
                scope,
                version: request.version,
                before: before.map(load).transpose()?,
                after: after.map(load).transpose()?,
            })
        })();
        if cancelled.load(Ordering::Acquire) {
            return Err(GitFailure::Stale);
        }
        checkout.verify().map_err(|_| GitFailure::Changed)?;
        result
    }

    fn read_side(
        &self,
        checkout: &Checkout,
        index: usize,
        side: Side<'_>,
        cancelled: &AtomicBool,
    ) -> Result<GitFileVersion, GitFailure> {
        Ok(match side {
            Side::Blob(path, stage) => GitFileVersion {
                path: path.clone(),
                mode: Some(stage.mode),
                oid: Some(stage.oid.clone()),
                content: content::blob(checkout, &stage.oid, stage.mode, cancelled)?,
            },
            Side::Working(path, mode) => {
                let position = self
                    .files
                    .binary_search_by_key(&index, |file| file.index)
                    .map_err(|_| GitFailure::Stale)?;
                GitFileVersion {
                    path: path.clone(),
                    mode,
                    oid: None,
                    content: content::worktree(checkout, &self.files[position], cancelled)?,
                }
            }
        })
    }
}
