//! Capture only on an explicit review request. A caller supplies an authorized
//! checkout, never file paths, quotations, authors or stored object identities.
mod pair;
#[cfg(test)]
mod tests;

use super::{content, graph::Place, journal, revision, snapshot, Pin};
pub use pair::{branch, Files, Listed, Pair, Unopened};
use crate::domain::{anchor, wire::*, ChangeSource, Observed, Revision};
pub use crate::domain::{
    anchor::Position,
    review::{Action, Answer, Pane, ReviewRequest},
};
use keepdeck_discussions_api::{
    anchor::{Anchor, Comparison, Side},
    Author, Failure, GitComparisonKind, GitProvenance, GitReviewBase, Presentation, Reply, Request,
    Source,
};
use keepdeck_fs::beneath::Kind;
use keepdeck_git::{checkout::Checkout, compare::range, snapshot::Shallow};
use sha2::{Digest, Sha256};
use std::{
    ops::Range,
    rc::Rc,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, OnceLock,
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
        index: Option<u32>,
    },
    /// Commits that the host has recorded. The page cannot name them: they
    /// are read without asking whether a branch still leads there.
    #[serde(skip)]
    Recorded {
        source: Arc<GitProvenance>,
        /// None selects the comparison as a whole, without the text of a file.
        file: Option<Arc<Listed>>,
        /// A new round shows the code of today, not only code that existed.
        latest: bool,
    },
}

pub struct ReviewFile {
    source: Source,
    comparison: Comparison,
    provenance: GitProvenance,
    snapshot: [u8; 32],
    pair: GitComparison,
    // Each side is immutable for this request, across all drafts and replies.
    contents: [OnceLock<[u8; 32]>; 2],
    renamed: bool,
    fixed: Option<Fixed>,
}

/// What a comparison of exact commits still rests on. Their files cannot
/// change, so only this is asked again while a request is carried out.
struct Fixed {
    /// HEAD as the page saw it, whichever commits are compared: a review is
    /// written from one branch, and another at the same commit is not it.
    branch: Option<Box<[u8]>>,
    head: String,
    /// A deepening fetch can move the merge base.
    shallow: Shallow,
    /// Commits that a ref or HEAD has to lead to. A branch comparison needs
    /// none for its own ends: HEAD is one, and the other is its ancestor.
    reached: Vec<String>,
}

impl Fixed {
    /// None for files that can change, and where HEAD names no commit.
    fn new(change: &ChangeSource, place: &Place) -> Option<Self> {
        let head = place.head.clone()?;
        let reached = match change {
            ChangeSource::Parent(r) => vec![r.commit.clone()],
            ChangeSource::Range(
                GitRangeChoice::Direct { left, right } | GitRangeChoice::MergeBase { left, right },
            ) => vec![left.clone(), right.clone()],
            ChangeSource::Range(GitRangeChoice::Branch { left, right, base }) => {
                if *right != head {
                    return None;
                }
                match base {
                    GitHistoryBase::Commit { oid } if oid != left => vec![oid.clone()],
                    _ => Vec::new(),
                }
            }
            ChangeSource::Range(GitRangeChoice::Working { .. }) => return None,
        };
        Some(Self {
            branch: place.branch.clone(),
            head,
            shallow: place.shallow,
            reached,
        })
    }

    fn stands(
        &self,
        checkout: &Checkout,
        source: &GitProvenance,
        cancel: &AtomicBool,
    ) -> Result<bool, GitFailure> {
        let (branch, base) = (self.branch.as_deref(), source.base.as_ref());
        Ok(self.shallow.verify(checkout).is_ok()
            && pair::refs_stand(checkout, branch, &self.head, base, cancel)?
            && self
                .reached
                .iter()
                .all(|id| range::reachable(checkout, id, cancel).is_ok()))
    }
}

/// The stored identity of a comparison, and where its two sides came from.
fn describe(
    change: ChangeSource,
    before: Option<String>,
    after: String,
    branch: Option<&[u8]>,
) -> Result<(Comparison, GitProvenance), GitFailure> {
    let (comparison, kind, base) = match change {
        ChangeSource::Parent(r) => (
            Comparison::Commit {
                parent: r.parent,
                commit: r.commit,
            },
            GitComparisonKind::Commit,
            None,
        ),
        ChangeSource::Range(GitRangeChoice::Direct { left, right }) => (
            Comparison::Direct { left, right },
            GitComparisonKind::Direct,
            None,
        ),
        ChangeSource::Range(GitRangeChoice::MergeBase { left, right }) => (
            Comparison::MergeBase {
                left: left.clone(),
                right,
                base: before.clone().ok_or(GitFailure::RangeNoBase)?,
            },
            GitComparisonKind::MergeBase,
            Some(GitReviewBase {
                oid: left,
                reference: None,
            }),
        ),
        ChangeSource::Range(GitRangeChoice::Branch { left, right, base }) => (
            Comparison::Direct { left, right },
            GitComparisonKind::Branch,
            Some(match base {
                GitHistoryBase::Commit { oid } => GitReviewBase {
                    oid,
                    reference: None,
                },
                GitHistoryBase::Ref { oid, name } => GitReviewBase {
                    oid,
                    reference: Some(name.bytes().to_vec()),
                },
            }),
        ),
        ChangeSource::Range(GitRangeChoice::Working {
            left, untracked, ..
        }) => (
            Comparison::AgainstWorking { left, untracked },
            if untracked {
                GitComparisonKind::AgainstWorkingWithUntracked
            } else {
                GitComparisonKind::AgainstWorking
            },
            None,
        ),
    };
    let provenance = GitProvenance {
        kind,
        before,
        after: Some(after),
        base,
        branch: branch.map(<[u8]>::to_vec),
    };
    Ok((comparison, provenance))
}

/// A comparison as a whole, without the text of a file.
fn no_file(version: String) -> GitComparison {
    GitComparison {
        scope: String::new(),
        version,
        before: None,
        after: None,
        edits: None,
    }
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

/// The snapshot of a comparison whose two sides are immutable.
fn seal(comparison: &Comparison, provenance: &GitProvenance) -> Result<[u8; 32], GitFailure> {
    let mut hash = hash(comparison)?;
    if provenance.kind == GitComparisonKind::Branch {
        hash.update(b"branch\0");
        serde_json::to_writer(&mut hash, provenance).map_err(|_| GitFailure::Unavailable)?;
    }
    let after = provenance.after.as_deref();
    hash.update(after.ok_or(GitFailure::Unavailable)?.as_bytes());
    Ok(hash.finalize().into())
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
        if let Selection::Recorded {
            source,
            file,
            latest,
        } = selection
        {
            return pair::reopen(&checkout, source, file.as_deref(), latest, cancel);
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
                    Some(index),
                    cancel,
                    None,
                )?
            }
            Selection::Range {
                graph,
                choice,
                index,
            } => {
                if index.is_none() && !matches!(&choice, GitRangeChoice::Branch { .. }) {
                    return Err(GitFailure::RangeUnsupported);
                }
                let branch = match &choice {
                    GitRangeChoice::Branch { right, base, .. } => {
                        let name = match &state.head {
                            GitHead::Branch { branch, oid } if oid == right => Some(branch.bytes()),
                            GitHead::Detached { oid } if oid == right => None,
                            _ => return Err(GitFailure::Stale),
                        };
                        if let GitHistoryBase::Ref { name, oid } = base {
                            let name = name.bytes();
                            if !(name.starts_with(b"refs/heads/")
                                || name.starts_with(b"refs/remotes/"))
                                || !keepdeck_git::refs::matches(
                                    checkout.selected(),
                                    [(name, oid.as_str())],
                                    cancel,
                                )
                                .map_err(|_| GitFailure::Unavailable)?
                            {
                                return Err(GitFailure::Stale);
                            }
                        }
                        name
                    }
                    GitRangeChoice::Working { .. } => match &state.head {
                        GitHead::Branch { branch, .. } | GitHead::Unborn { branch } => {
                            Some(branch.bytes())
                        }
                        GitHead::Detached { .. } => None,
                    },
                    _ => None,
                };
                Self::revision(
                    &pin,
                    source,
                    graph,
                    ChangeSource::Range(choice),
                    index,
                    cancel,
                    branch,
                )?
            }
            Selection::Recorded { .. } => return Err(GitFailure::Stale),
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
        let (head, branch) = match &state.head {
            GitHead::Unborn { branch } => (None, Some(branch.bytes().to_vec())),
            GitHead::Branch { oid, branch } => (Some(oid.clone()), Some(branch.bytes().to_vec())),
            GitHead::Detached { oid } => (Some(oid.clone()), None),
        };
        let staged = match req.view {
            GitLocalView::Staged => true,
            GitLocalView::Working => false,
            _ => return Err(GitFailure::RangeUnsupported),
        };
        let provenance = GitProvenance {
            kind: if staged {
                GitComparisonKind::Staged
            } else {
                GitComparisonKind::Working
            },
            before: head.clone(),
            after: None,
            base: None,
            branch,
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
            provenance,
            snapshot: hash.finalize().into(),
            pair,
            contents: Default::default(),
            renamed,
            fixed: None,
        })
    }

    fn revision(
        pin: &Pin,
        source: Source,
        graph: String,
        change: ChangeSource,
        index: Option<u32>,
        cancel: &AtomicBool,
        branch: Option<&[u8]>,
    ) -> Result<Self, GitFailure> {
        // The caller confirms this version again once everything is read.
        let tips = pin.prepared.lock().unwrap().clone();
        let tips = tips
            .filter(|tips| tips.version == graph)
            .ok_or(GitFailure::Stale)?;
        let table = revision::Table::default();
        let page = table.page(pin, String::new(), &tips, change.clone(), cancel)?;
        let fixed = Fixed::new(&change, &tips.place());
        let (comparison, provenance) =
            describe(change, page.range.parent, page.range.commit, branch)?;
        let snapshot = seal(&comparison, &provenance)?;
        let pair = if let Some(index) = index {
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
            *pair
        } else {
            no_file(graph)
        };
        Ok(Self {
            source,
            comparison,
            provenance,
            snapshot,
            pair,
            contents: Default::default(),
            renamed: index.is_some_and(|index| table.renamed(index)),
            fixed,
        })
    }

    /// A file of the comparison that the page has listed. None when the table
    /// holds another one or the repository has moved on: a full read answers
    /// for those.
    pub(super) fn listed(
        checkout: &Checkout,
        table: &revision::Table,
        selection: &Selection,
        cancel: &AtomicBool,
    ) -> Option<Self> {
        let (graph, change, index) = match selection {
            Selection::Commit {
                graph,
                range,
                index,
            } => (graph, ChangeSource::Parent(range.clone()), Some(*index)),
            Selection::Range {
                graph,
                choice,
                index,
            } if index.is_some() || matches!(choice, GitRangeChoice::Branch { .. }) => {
                (graph, ChangeSource::Range(choice.clone()), *index)
            }
            _ => return None,
        };
        let (prepared, place) = table.listed(graph, &change)?;
        let fixed = Fixed::new(&change, place)?;
        content::checked(checkout, cancel, || {
            let source = identify(checkout)?;
            let (before, branch) = match &change {
                ChangeSource::Parent(r) => (r.parent.clone(), None),
                ChangeSource::Range(GitRangeChoice::Branch { .. }) => {
                    (Some(prepared.base().to_owned()), place.branch.as_deref())
                }
                ChangeSource::Range(_) => (Some(prepared.base().to_owned()), None),
            };
            let after = prepared.target().to_owned();
            let (comparison, provenance) = describe(change, before, after, branch)?;
            if !fixed.stands(checkout, &provenance, cancel)? {
                return Err(GitFailure::Stale);
            }
            let pair = match index {
                Some(index) => {
                    let scope = String::new();
                    revision::file(checkout, prepared, index, scope, graph.clone(), cancel)?
                }
                None => no_file(graph.clone()),
            };
            Ok(Self {
                source,
                snapshot: seal(&comparison, &provenance)?,
                comparison,
                provenance,
                pair,
                contents: Default::default(),
                renamed: index.is_some_and(|index| table.renamed(index)),
                fixed: Some(fixed),
            })
        })
        .ok()
    }

    /// The file as it is now, for a request that has it open. Exact commits
    /// keep their text, so only what they rest on is checked. Anything that
    /// can change is opened again.
    pub fn renew(
        self: Rc<Self>,
        checkout: &Checkout,
        selection: &Selection,
        cancel: &AtomicBool,
    ) -> Result<Rc<Self>, GitFailure> {
        let stands = match selection {
            Selection::Recorded { source, latest, .. } => {
                pair::renews(checkout, &self, source, *latest, cancel)?
            }
            _ if self.fixed.is_none() => return Self::reopen(checkout, selection, cancel),
            _ => self.stands(checkout, cancel)?,
        };
        if stands {
            Ok(self)
        } else {
            Err(GitFailure::Stale)
        }
    }

    /// Open a selection in a checkout that the caller keeps pinned.
    pub fn reopen(
        checkout: &Checkout,
        selection: &Selection,
        cancel: &AtomicBool,
    ) -> Result<Rc<Self>, GitFailure> {
        content::checked(checkout, cancel, || {
            let fresh = Checkout::open(checkout.selected()).map_err(|_| GitFailure::Changed)?;
            Self::open(fresh, selection.clone(), cancel).map(Rc::new)
        })
    }

    fn stands(&self, checkout: &Checkout, cancel: &AtomicBool) -> Result<bool, GitFailure> {
        let Some(fixed) = &self.fixed else {
            return Ok(false);
        };
        content::checked(checkout, cancel, || {
            Ok(identify(checkout)? == self.source
                && fixed.stands(checkout, &self.provenance, cancel)?)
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

    pub fn provenance(&self) -> &GitProvenance {
        &self.provenance
    }
    pub fn request(
        &self,
        expected: Option<&str>,
        action: ReviewRequest,
    ) -> Result<Request, Failure> {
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

    /// What it read, for an owner that goes on after the checkout moves.
    pub fn into_comparison(self) -> GitComparison {
        self.pair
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
