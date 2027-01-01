//! One immutable comparison per selected commit and parent. Keep the table
//! after the cursor closes so earlier pages can still open their files.
use super::{content, Pin};
use crate::domain::wire::GitRangeChoice;
use crate::domain::wire::{
    GitCommitChange, GitCommitKind, GitCommitPage, GitCommitRange, GitCommitSide, GitComparison,
    GitFailure, GitFile, GitFileVersion, GitName, GitTraceMode, GitTracePage,
};
use crate::domain::{ChangeSource, Observed, Reply, Revision, GRAPH_PAGE_SIZE};
use keepdeck_git::compare::range::{self, Choice};
use keepdeck_git::{checkout::Checkout, compare, graph::trace, snapshot::Shallow, tree};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use uuid::Uuid;

#[derive(Default)]
pub(super) struct Table {
    data: OnceLock<Data>,
    offset: Mutex<usize>,
    // The table belongs to one checkout and graph version. Retain one
    // file walk, with no child process or open pipe between page reads.
    history: Mutex<Option<trace::History>>,
}

struct Data {
    selection: String,
    comparison: ChangeSource,
    graph: String,
    /// Read before the comparison: its graph version covers a later change.
    shallow: Shallow,
    prepared: range::Prepared,
}

fn choice(input: &ChangeSource) -> Choice<'_> {
    match input {
        ChangeSource::Parent(r) => Choice::Parent {
            commit: &r.commit,
            parent: r.parent.as_deref(),
        },
        ChangeSource::Range(GitRangeChoice::Direct { left, right }) => {
            Choice::Direct { left, right }
        }
        ChangeSource::Range(GitRangeChoice::MergeBase { left, right }) => {
            Choice::MergeBase { left, right }
        }
        ChangeSource::Range(GitRangeChoice::Branch { base, right, .. }) => Choice::MergeBase {
            left: base.oid(),
            right,
        },
        ChangeSource::Range(GitRangeChoice::Working {
            left,
            version,
            untracked,
        }) => Choice::Working {
            left,
            version,
            untracked: *untracked,
        },
    }
}

pub(super) fn failure(error: range::Error) -> GitFailure {
    match error {
        range::Error::NoBase => GitFailure::RangeNoBase,
        range::Error::MultipleBases => GitFailure::RangeMultipleBases,
        range::Error::Stale => GitFailure::Stale,
        range::Error::Unsupported => GitFailure::RangeUnsupported,
        range::Error::TooLarge => GitFailure::RangeTooLarge,
        range::Error::Unavailable => GitFailure::Unavailable,
    }
}

fn trace_failure(error: keepdeck_git::graph::Error) -> GitFailure {
    use keepdeck_git::{graph::Error, GitError};
    match error {
        Error::Limit => GitFailure::TraceTooLarge,
        Error::InvalidRecord | Error::Git(GitError::InvalidInput(_)) => GitFailure::TraceUnsupported,
        Error::Cancelled => GitFailure::Stale,
        Error::Incomplete | Error::Git(_) => GitFailure::Unavailable,
    }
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

impl From<compare::Kind> for GitCommitKind {
    fn from(kind: compare::Kind) -> Self {
        match kind {
            compare::Kind::Added => Self::Added,
            compare::Kind::Deleted => Self::Deleted,
            compare::Kind::Modified => Self::Modified,
            compare::Kind::TypeChanged => Self::TypeChanged,
            compare::Kind::Renamed => Self::Renamed,
            compare::Kind::Copied => Self::Copied,
        }
    }
}

fn load(
    checkout: &Checkout,
    side: GitCommitSide,
    cancelled: &AtomicBool,
) -> Result<GitFileVersion, GitFailure> {
    Ok(GitFileVersion {
        content: content::blob(checkout, &side.oid, side.mode, cancelled)?,
        oid: Some(side.oid),
        mode: Some(side.mode),
        path: side.path,
    })
}

/// Both sides of one changed file, from the objects the comparison names.
pub(super) fn file(
    checkout: &Checkout,
    prepared: &range::Prepared,
    index: u32,
    scope: String,
    version: String,
    cancelled: &AtomicBool,
) -> Result<GitComparison, GitFailure> {
    let change = prepared
        .entries()
        .get(index as usize)
        .ok_or(GitFailure::Stale)?;
    let before = change
        .before
        .as_ref()
        .map(|entry| load(checkout, side(entry), cancelled))
        .transpose()?;
    if change.after.is_none() {
        prepared
            .verify_deletion(checkout, cancelled)
            .map_err(failure)?;
    }
    let after = change
        .after
        .as_ref()
        .map(|entry| {
            let content = content::read(cancelled, || {
                prepared.after(checkout, entry, cancelled).map_err(failure)
            })?;
            Ok::<_, GitFailure>(GitFileVersion {
                content,
                oid: Some(entry.oid.clone()),
                mode: Some(entry.mode),
                path: entry.path.clone().into(),
            })
        })
        .transpose()?;
    Ok(GitComparison::new(scope, version, before, after, || {
        !cancelled.load(Ordering::Acquire)
    }))
}

impl Table {
    pub(super) fn renamed(&self, index: u32) -> bool {
        self.data
            .get()
            .and_then(|d| d.prepared.entries().get(index as usize))
            .is_some_and(|entry| entry.kind == compare::Kind::Renamed)
    }

    /// The listed files and their shallow boundary, if this is exactly the
    /// comparison that the table was filled with.
    pub(super) fn listed(
        &self,
        graph: &str,
        comparison: &ChangeSource,
    ) -> Option<(&range::Prepared, Shallow)> {
        self.data
            .get()
            .filter(|d| d.graph == graph && &d.comparison == comparison)
            .map(|d| (&d.prepared, d.shallow))
    }

    pub(super) fn page(
        &self,
        pin: &Pin,
        scope: String,
        version: String,
        comparison: ChangeSource,
        cancelled: &AtomicBool,
    ) -> Result<GitCommitPage, GitFailure> {
        checked(pin, cancelled, |checkout| {
            let mut offset = self.offset.try_lock().map_err(|_| GitFailure::Stale)?;
            if self.data.get().is_none() {
                let shallow = Shallow::read(checkout).map_err(|_| GitFailure::Unavailable)?;
                let prepared = range::prepare(checkout, &version, choice(&comparison), cancelled)
                    .map_err(failure)?;
                if matches!(&comparison, ChangeSource::Range(GitRangeChoice::Branch { left, .. })
                    if left != prepared.base())
                {
                    return Err(GitFailure::Stale);
                }
                self.data
                    .set(Data {
                        selection: Uuid::new_v4().to_string(),
                        comparison: comparison.clone(),
                        graph: version.clone(),
                        shallow,
                        prepared,
                    })
                    .map_err(|_| GitFailure::Stale)?;
            }
            let data = self
                .data
                .get()
                .filter(|d| d.comparison == comparison)
                .ok_or(GitFailure::Stale)?;
            let range = match comparison {
                ChangeSource::Parent(r) => r,
                ChangeSource::Range(_) => GitCommitRange {
                    commit: data.prepared.target().into(),
                    parent: Some(data.prepared.base().into()),
                },
            };
            let entries = data.prepared.entries();
            let mut changes = Vec::new();
            // The raw byte name can expand to six JSON characters per byte.
            let mut remaining = 512 * 1024 - 1024;
            for (index, change) in entries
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
                    kind: change.kind.into(),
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
                next: (*offset < entries.len()).then(|| Uuid::new_v4().to_string()),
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
            let previous = {
                let mut slot = self.history.lock().unwrap();
                if cancelled.load(Ordering::Acquire) {
                    return Err(GitFailure::Stale);
                }
                slot.take()
            };
            match request {
                Revision::Export(r) => {
                    let data = self
                        .data
                        .get()
                        .filter(|d| d.selection == r.selection)
                        .ok_or(GitFailure::Stale)?;
                    data.prepared
                        .patch(checkout, cancelled)
                        .map(Observed::Patch)
                        .map_err(failure)
                }
                Revision::Change(r) => {
                    let data = self
                        .data
                        .get()
                        .filter(|d| d.selection == r.selection)
                        .ok_or(GitFailure::Stale)?;
                    file(checkout, &data.prepared, r.index, scope, r.version, cancelled)
                        .map(|pair| Observed::Comparison(Box::new(pair)))
                }
                Revision::Trace(r) => {
                    let repo = checkout.layout();
                    let path = path_bytes(&r.path);
                    let page = match r.mode {
                        GitTraceMode::History => {
                            let mut walk = match previous {
                                Some(walk) if walk.matches(repo, &r.commit, path) => walk,
                                _ => trace::History::open(repo, &r.commit, path, cancelled)
                                    .map_err(trace_failure)?,
                            };
                            let page = walk.page(r.offset, cancelled).map_err(trace_failure)?;
                            let mut slot = self.history.lock().unwrap();
                            if cancelled.load(Ordering::Acquire) {
                                return Err(GitFailure::Stale);
                            }
                            *slot = Some(walk);
                            page
                        }
                        GitTraceMode::Blame => trace::blame(repo, &r.commit, path, r.offset, cancelled)
                            .map_err(trace_failure)?,
                    };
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
                        limited: page.limited.then_some(true),
                    }))
                }
                Revision::File(r) => {
                    let path = path_bytes(&r.path);
                    let entry = tree::file(checkout.selected(), &r.commit, path, cancelled)
                        .map_err(|_| GitFailure::Unavailable)?;
                    Ok(Observed::File(Box::new(GitFile {
                        scope,
                        version: r.version,
                        file: load(
                            checkout,
                            GitCommitSide {
                                path: entry.name.into(),
                                mode: entry.mode,
                                oid: entry.oid,
                            },
                            cancelled,
                        )?,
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
