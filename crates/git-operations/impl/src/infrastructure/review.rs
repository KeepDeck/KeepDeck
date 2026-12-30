//! Capture only on an explicit review request. A caller supplies an authorized
//! checkout, never file paths, quotations, authors or stored object identities.
#[cfg(test)]
mod tests;

use super::{journal, revision, snapshot, Pin};
use crate::domain::{anchor, wire::*, ChangeSource, Observed, Revision};
pub use crate::domain::{
    anchor::Position,
    review::{Action, Answer, Pane, ReviewRequest},
};
use keepdeck_discussions_api::{
    anchor::{Anchor, Comparison, Side},
    Author, Failure, Presentation, Reply, Request, Source,
};
use keepdeck_fs::beneath::Kind;
use keepdeck_git::checkout::Checkout;
use sha2::{Digest, Sha256};
use std::{
    ops::Range,
    sync::{
        atomic::{AtomicBool, Ordering},
        OnceLock,
    },
};

#[derive(Clone, serde::Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum Selection {
    Local(GitLocalRequest),
    Commit {
        graph: String,
        range: GitCommitRange,
        index: u32,
    },
    Range {
        graph: String,
        choice: GitRangeChoice,
        index: u32,
    },
}

pub struct ReviewFile {
    source: Source,
    comparison: Comparison,
    snapshot: [u8; 32],
    pair: GitComparison,
    // Each side is immutable for this request, across all drafts and replies.
    contents: [OnceLock<[u8; 32]>; 2],
    renamed: bool,
}

fn hex(hash: [u8; 32]) -> String {
    use std::fmt::Write;
    let mut out = String::with_capacity(64);
    for b in hash {
        write!(out, "{b:02x}").unwrap();
    }
    out
}

pub(super) fn worktree_id(checkout: &Checkout) -> Result<String, GitFailure> {
    journal::identity(checkout).map(hex).map_err(|_| GitFailure::NotCheckout)
}

/// Stable review scope for a root checkout, even without an open diff.
/// The caller verifies the pinned checkout around the lookup and checks
/// authorization independently. This identity grants no file access.
pub fn identify(checkout: &Checkout) -> Result<Source, GitFailure> {
    let worktree = worktree_id(checkout)?;
    let repository =
        journal::fingerprint(&[&checkout.layout().common]).map_err(|_| GitFailure::Unavailable)?;
    Ok(Source::Git {
        repository: hex(repository),
        worktree,
    })
}

fn hash(source: &Comparison) -> Result<Sha256, GitFailure> {
    let mut hash = Sha256::new();
    hash.update(b"keepdeck/git-review/v1\0");
    serde_json::to_writer(&mut hash, source).map_err(|_| GitFailure::Unavailable)?;
    Ok(hash)
}

fn pinned(checkout: Checkout) -> Result<(Pin, GitSnapshot), GitFailure> {
    let pin = Pin::default();
    pin.checkout.set(checkout).map_err(|_| GitFailure::Stale)?;
    let state = snapshot::read(&pin, None, String::new(), true, None)?;
    Ok((pin, state))
}

/// Resolve file indexes through the same status observation as the viewer.
/// The owner filters the snapshot before projecting it to the caller.
pub fn changes(checkout: Checkout) -> Result<GitSnapshot, GitFailure> {
    let (pin, state) = pinned(checkout)?;
    pin.checkout
        .get()
        .ok_or(GitFailure::Revoked)?
        .verify()
        .map_err(|_| GitFailure::Changed)?;
    Ok(state)
}

impl ReviewFile {
    /// Resolve again at save time. Versions are process-local guards only.
    /// The stored comparison uses immutable object IDs and actual WIP bytes.
    pub fn open(
        checkout: Checkout,
        selection: Selection,
        cancel: &AtomicBool,
    ) -> Result<Self, GitFailure> {
        if cancel.load(Ordering::Acquire) {
            return Err(GitFailure::Stale);
        }
        let source = identify(&checkout)?;
        let (pin, state) = pinned(checkout)?;
        let checkout = pin.checkout.get().ok_or(GitFailure::Revoked)?;
        let file = match selection {
            Selection::Local(req) => Self::local(&pin, source, &state, req, cancel)?,
            Selection::Commit {
                graph,
                range,
                index,
            } => {
                keepdeck_git::compare::range::reachable(checkout, &range.commit, cancel)
                    .map_err(|_| GitFailure::Stale)?;
                Self::revision(
                    &pin,
                    source,
                    graph,
                    ChangeSource::Parent(range),
                    index,
                    cancel,
                )?
            }
            Selection::Range {
                graph,
                choice,
                index,
            } => Self::revision(
                &pin,
                source,
                graph,
                ChangeSource::Range(choice),
                index,
                cancel,
            )?,
        };
        let latest =
            keepdeck_git::snapshot::read_for_index(checkout).map_err(|_| GitFailure::Changed)?;
        let graph = state
            .repository
            .ok_or(GitFailure::NotCheckout)?
            .graph_version;
        if cancel.load(Ordering::Acquire)
            || latest.version != state.version
            || latest.graph_version.as_ref() != Some(&graph)
            || (!matches!(
                file.comparison,
                Comparison::Staged { .. } | Comparison::Working { .. }
            ) && file.pair.version != graph)
            || identify(checkout)? != file.source
        {
            return Err(GitFailure::Stale);
        }
        Ok(file)
    }

    fn local(
        pin: &Pin,
        source: Source,
        state: &GitSnapshot,
        req: GitLocalRequest,
        cancel: &AtomicBool,
    ) -> Result<Self, GitFailure> {
        let checkout = pin.checkout.get().ok_or(GitFailure::Revoked)?;
        let head = match &state.head {
            GitHead::Unborn { .. } => None,
            GitHead::Branch { oid, .. } | GitHead::Detached { oid } => Some(oid.clone()),
        };
        let staged = match req.view {
            GitLocalView::Staged => true,
            GitLocalView::Working => false,
            _ => return Err(GitFailure::RangeUnsupported),
        };
        let comparison = if staged {
            Comparison::Staged { head }
        } else {
            Comparison::Working { head }
        };
        let local = pin.local.lock().unwrap().clone().ok_or(GitFailure::Stale)?;
        let change = local
            .changes
            .get(req.index as usize)
            .ok_or(GitFailure::Stale)?;
        let renamed = if staged {
            change.staged
        } else {
            change.unstaged
        } == 'R';
        let pair = local.read(pin, String::new(), req, cancel)?;
        let mut hash = hash(&comparison)?;
        if local.changes.len() > 4096 {
            return Err(GitFailure::RangeTooLarge);
        }
        for row in local.changes.iter() {
            let GitDetail::Tracked {
                head,
                index,
                movement,
                ..
            } = &row.detail
            else {
                if matches!(row.detail, GitDetail::Unmerged { .. }) {
                    return Err(GitFailure::RangeUnsupported);
                }
                if !staged {
                    serde_json::to_writer(&mut hash, row).map_err(|_| GitFailure::Unavailable)?;
                }
                continue;
            };
            // Unstaged edits must not invalidate a review of the index alone.
            if staged {
                if row.staged != '.' {
                    serde_json::to_writer(
                        &mut hash,
                        &(&row.path, row.staged, head, index, movement),
                    )
                    .map_err(|_| GitFailure::Unavailable)?;
                }
            } else {
                serde_json::to_writer(&mut hash, row).map_err(|_| GitFailure::Unavailable)?;
            }
        }
        if !staged {
            let mut budget = 64 * 1024 * 1024u64;
            for file in &local.files {
                if cancel.load(Ordering::Acquire) {
                    return Err(GitFailure::Stale);
                }
                let stat = file.stat();
                if !matches!(stat.kind, Kind::File | Kind::Link) {
                    return Err(GitFailure::RangeUnsupported);
                }
                budget = budget
                    .checked_sub(stat.len)
                    .ok_or(GitFailure::RangeTooLarge)?;
                hash.update((file.index as u64).to_le_bytes());
                // Keep the original framing for regular files. This marker
                // is outside the budget and cannot be a regular file size.
                if stat.kind == Kind::Link {
                    hash.update(u64::MAX.to_le_bytes());
                }
                hash.update(stat.len.to_le_bytes());
                file.stream(checkout, cancel, |part| hash.update(part))
                    .map_err(|_| {
                        if cancel.load(Ordering::Acquire) {
                            GitFailure::Stale
                        } else {
                            GitFailure::Changed
                        }
                    })?;
            }
        }
        Ok(Self {
            source,
            comparison,
            snapshot: hash.finalize().into(),
            pair,
            contents: Default::default(),
            renamed,
        })
    }

    fn revision(
        pin: &Pin,
        source: Source,
        graph: String,
        change: ChangeSource,
        index: u32,
        cancel: &AtomicBool,
    ) -> Result<Self, GitFailure> {
        let table = revision::Table::default();
        let page = table.page(pin, String::new(), graph.clone(), change.clone(), cancel)?;
        let comparison = match change {
            ChangeSource::Parent(r) => Comparison::Commit {
                parent: r.parent,
                commit: r.commit,
            },
            ChangeSource::Range(GitRangeChoice::Direct { left, right }) => {
                Comparison::Direct { left, right }
            }
            ChangeSource::Range(GitRangeChoice::MergeBase { left, right }) => {
                Comparison::MergeBase {
                    left,
                    right,
                    base: page.range.parent.ok_or(GitFailure::RangeNoBase)?,
                }
            }
            ChangeSource::Range(GitRangeChoice::Working {
                left, untracked, ..
            }) => Comparison::AgainstWorking { left, untracked },
        };
        let mut hash = hash(&comparison)?;
        hash.update(page.range.commit.as_bytes());
        let Observed::Comparison(pair) = table.read(
            pin,
            String::new(),
            Revision::Change(GitCommitRequest {
                version: graph,
                attempt: 1,
                selection: page.selection,
                index,
            }),
            cancel,
        )?
        else {
            return Err(GitFailure::Unavailable);
        };
        Ok(Self {
            source,
            comparison,
            snapshot: hash.finalize().into(),
            pair: *pair,
            contents: Default::default(),
            renamed: table.renamed(index),
        })
    }

    pub fn source(&self) -> &Source {
        &self.source
    }
    pub fn presentation(&self) -> Presentation {
        Presentation::Git {
            snapshot: hex(self.snapshot),
        }
    }
    pub fn request(&self, expected: Option<&str>, action: ReviewRequest) -> Result<Request, Failure> {
        action.resolve(expected, &hex(self.snapshot), |side, lines| {
            self.capture(&self.presentation(), side, lines)
                .map_err(|_| Failure::Invalid)
        })
    }

    /// The caller supplies its admitted subject outside the action payload.
    pub fn answer(&self, reply: Reply, reader: &Author) -> Result<Answer, Failure> {
        Answer::project(Some(hex(self.snapshot)), reply, reader, |anchor, side| {
            self.locate(self.source(), anchor, side)
        })
    }

    fn digest(&self, side: Side, text: &str) -> [u8; 32] {
        let index = usize::from(side == Side::After);
        *self.contents[index].get_or_init(|| Sha256::digest(text).into())
    }

    pub fn file(&self) -> &GitComparison {
        &self.pair
    }

    pub fn capture(
        &self,
        expected: &Presentation,
        side: Side,
        lines: Range<u32>,
    ) -> Result<Anchor, GitFailure> {
        if expected != &self.presentation() {
            return Err(GitFailure::Stale);
        }
        anchor::capture(
            &self.pair,
            self.comparison.clone(),
            self.snapshot,
            side,
            lines,
            |which, text| self.digest(which, text),
        )
    }

    pub fn locate(&self, source: &Source, anchor: &Anchor, side: Side) -> Position {
        let Anchor::GitV1(original) = anchor else {
            return Position::Unavailable;
        };
        if source != &self.source {
            return Position::Unavailable;
        }
        let current = match side {
            Side::Before => &self.pair.before,
            Side::After => &self.pair.after,
        };
        let Some(current) = current else {
            return Position::Unavailable;
        };
        let old = if self.renamed && side == Side::After {
            self.pair.before.as_ref().map(|f| &f.path)
        } else {
            None
        };
        anchor::locate(original, current, old, |text| self.digest(side, text))
    }
}
