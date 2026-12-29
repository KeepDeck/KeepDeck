//! One immutable comparison per selected commit and parent. Keep the table
//! after the cursor closes so earlier pages can still open their files.
use super::{content, Pin};
use crate::domain::wire::{
    GitCommitChange, GitCommitKind, GitCommitPage, GitCommitRange, GitCommitSide, GitComparison,
    GitFailure, GitFile, GitFileVersion, GitName, GitTraceMode, GitTracePage,
};
use crate::domain::{Observed, Reply, Revision, GRAPH_PAGE_SIZE};
use keepdeck_git::{checkout::Checkout, compare, graph::trace, tree};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use uuid::Uuid;

#[derive(Default)]
pub(super) struct Table {
    data: OnceLock<Data>,
    offset: Mutex<usize>,
}

struct Data {
    selection: String,
    range: GitCommitRange,
    entries: Vec<compare::Change>,
}

fn checked<T>(
    pin: &Pin,
    cancelled: &AtomicBool,
    read: impl FnOnce(&Checkout) -> Result<T, GitFailure>,
) -> Result<T, GitFailure> {
    if cancelled.load(Ordering::Acquire) {
        return Err(GitFailure::Stale);
    }
    let checkout = pin.checkout.get().ok_or(GitFailure::Revoked)?;
    if checkout.selected() != checkout.layout().root {
        return Err(GitFailure::NotCheckout);
    }
    content::checked(checkout, cancelled, || read(checkout))
}

impl Table {
    pub(super) fn page(
        &self,
        pin: &Pin,
        scope: String,
        version: String,
        range: GitCommitRange,
        cancelled: &AtomicBool,
    ) -> Result<GitCommitPage, GitFailure> {
        checked(pin, cancelled, |checkout| {
            let mut offset = self.offset.try_lock().map_err(|_| GitFailure::Stale)?;
            if self.data.get().is_none() {
                let entries = compare::read(
                    checkout.selected(),
                    &range.commit,
                    range.parent.as_deref(),
                    cancelled,
                )
                .map_err(|_| GitFailure::Unavailable)?;
                self.data
                    .set(Data {
                        selection: Uuid::new_v4().to_string(),
                        range: range.clone(),
                        entries,
                    })
                    .map_err(|_| GitFailure::Stale)?;
            }
            let data = self
                .data
                .get()
                .filter(|d| d.range == range)
                .ok_or(GitFailure::Stale)?;
            let mut changes = Vec::new();
            // The raw byte name can expand to six JSON characters per byte.
            let mut remaining = 512 * 1024 - 1024;
            for (index, change) in data
                .entries
                .iter()
                .enumerate()
                .skip(*offset)
                .take(GRAPH_PAGE_SIZE)
            {
                let cost = 512
                    + change
                        .before
                        .iter()
                        .chain(&change.after)
                        .map(|s| s.path.len() * 6)
                        .sum::<usize>();
                if cost > remaining {
                    if changes.is_empty() {
                        return Err(GitFailure::Unavailable);
                    }
                    break;
                }
                remaining -= cost;
                changes.push(GitCommitChange {
                    index: index as u32,
                    kind: match change.kind {
                        compare::Kind::Added => GitCommitKind::Added,
                        compare::Kind::Deleted => GitCommitKind::Deleted,
                        compare::Kind::Modified => GitCommitKind::Modified,
                        compare::Kind::TypeChanged => GitCommitKind::TypeChanged,
                        compare::Kind::Renamed => GitCommitKind::Renamed,
                        compare::Kind::Copied => GitCommitKind::Copied,
                    },
                    score: change.score,
                    before: change.before.as_ref().map(side),
                    after: change.after.as_ref().map(side),
                });
            }
            *offset += changes.len();
            Ok(GitCommitPage {
                scope,
                version,
                range,
                selection: data.selection.clone(),
                changes,
                next: (*offset < data.entries.len()).then(|| Uuid::new_v4().to_string()),
            })
        })
    }

    pub(super) fn read(
        &self,
        pin: &Pin,
        scope: String,
        request: Revision,
        cancelled: &AtomicBool,
    ) -> Reply {
        checked(pin, cancelled, |checkout| {
            let load = |side: GitCommitSide| -> Result<GitFileVersion, GitFailure> {
                Ok(GitFileVersion {
                    content: content::blob(checkout, &side.oid, side.mode, cancelled)?,
                    oid: Some(side.oid),
                    mode: Some(side.mode),
                    path: side.path,
                })
            };
            match request {
                Revision::Change(r) => {
                    let change = self
                        .data
                        .get()
                        .filter(|d| d.selection == r.selection)
                        .and_then(|d| d.entries.get(r.index as usize))
                        .ok_or(GitFailure::Stale)?;
                    Ok(Observed::Comparison(Box::new(GitComparison::new(
                        scope,
                        r.version,
                        change.before.as_ref().map(side).map(load).transpose()?,
                        change.after.as_ref().map(side).map(load).transpose()?,
                        || !cancelled.load(Ordering::Acquire),
                    ))))
                }
                Revision::Trace(r) => {
                    let read = match r.mode {
                        GitTraceMode::History => trace::history,
                        GitTraceMode::Blame => trace::blame,
                    };
                    let page = read(
                        checkout.layout(),
                        &r.commit,
                        path_bytes(&r.path),
                        r.offset,
                        cancelled,
                    )
                    .map_err(|_| GitFailure::Unavailable)?;
                    let count = match r.mode {
                        GitTraceMode::History => page.rows.len(),
                        GitTraceMode::Blame => page.lines.len(),
                    };
                    Ok(Observed::Trace(GitTracePage {
                        scope,
                        version: r.version,
                        rows: page.rows.into_iter().map(Into::into).collect(),
                        lines: page.lines,
                        next_offset: page.has_more.then_some(r.offset + count as u32),
                    }))
                }
                Revision::File(r) => {
                    let path = path_bytes(&r.path);
                    let entry = tree::file(checkout.selected(), &r.commit, path, cancelled)
                        .map_err(|_| GitFailure::Unavailable)?;
                    Ok(Observed::File(Box::new(GitFile {
                        scope,
                        version: r.version,
                        file: load(GitCommitSide {
                            path: entry.name.into(),
                            mode: entry.mode,
                            oid: entry.oid,
                        })?,
                    })))
                }
            }
        })
    }
}

fn path_bytes(path: &GitName) -> &[u8] {
    match path {
        GitName::Text(path) => path.as_bytes(),
        GitName::Raw { bytes } => bytes,
    }
}

fn side(entry: &compare::Side) -> GitCommitSide {
    GitCommitSide {
        path: entry.path.clone().into(),
        mode: entry.mode,
        oid: entry.oid.clone(),
    }
}
