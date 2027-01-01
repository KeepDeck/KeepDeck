//! Read two commits as they are named, whatever HEAD, the branches or the
//! files do meanwhile. A lost object is an answer, never another version.
use super::*;
use crate::domain::pair::{self, Closed, Entry};
use crate::infrastructure::content;
use keepdeck_git::compare::{
    range::{self, Choice},
    Change, Kind as Changed,
};
use std::mem::size_of;

pub struct Pair {
    source: Source,
    provenance: Arc<GitProvenance>,
    comparison: Comparison,
    snapshot: [u8; 32],
    prepared: range::Prepared,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Unopened {
    Closed(Closed),
    Git(GitFailure),
}

impl From<Closed> for Unopened {
    fn from(why: Closed) -> Self {
        Self::Closed(why)
    }
}

impl From<GitFailure> for Unopened {
    fn from(why: GitFailure) -> Self {
        Self::Git(why)
    }
}

impl From<range::Error> for Unopened {
    fn from(why: range::Error) -> Self {
        match why {
            range::Error::NoBase => Closed::NoCommonBase.into(),
            range::Error::MultipleBases => Closed::MultipleBases.into(),
            other => revision::failure(other).into(),
        }
    }
}

/// What the checkout has of its own against `base`: the full name of a branch
/// or the full ID of a commit. The same choice as Branch changes on the page.
pub fn branch(
    checkout: Checkout,
    base: &str,
    cancel: &AtomicBool,
) -> Result<GitProvenance, Unopened> {
    let (pin, state) = pinned(checkout)?;
    let checkout = pin.checkout.get().ok_or(GitFailure::Revoked)?;
    let (tip, branch) = match &state.head {
        GitHead::Branch { oid, branch } => (oid, Some(branch.bytes().to_vec())),
        GitHead::Detached { oid } => (oid, None),
        GitHead::Unborn { .. } => return Err(Closed::NoCommonBase.into()),
    };
    let base = if base.starts_with("refs/heads/") || base.starts_with("refs/remotes/") {
        let refs = &state
            .repository
            .as_ref()
            .ok_or(GitFailure::NotCheckout)?
            .refs;
        let named = |name: &[u8]| refs.iter().find(|r| r.name.bytes() == name);
        // An alias such as origin/HEAD stands for the branch it points to.
        let found = named(base.as_bytes()).and_then(|r| match &r.symbolic {
            Some(target) => named(target.bytes()),
            None => Some(r),
        });
        let found = found.ok_or(Closed::BaseMissing)?;
        GitReviewBase {
            oid: found.oid.clone(),
            reference: Some(found.name.bytes().to_vec()),
        }
    } else {
        match range::reachable(checkout, base, cancel) {
            Err(range::Error::Stale) => return Err(GitFailure::Stale.into()),
            Err(_) => return Err(Closed::BaseMissing.into()),
            Ok(()) => GitReviewBase {
                oid: base.to_owned(),
                reference: None,
            },
        }
    };
    let before = range::common(checkout, &base.oid, tip, cancel)?;
    Ok(GitProvenance {
        kind: GitComparisonKind::Branch,
        before: Some(before),
        after: Some(tip.clone()),
        base: Some(base),
        branch,
    })
}

/// Whether a branch comparison is still what the page would show for it. Two
/// commits recorded in any other way do not depend on HEAD.
fn stands(
    checkout: &Checkout,
    source: &GitProvenance,
    cancel: &AtomicBool,
) -> Result<bool, GitFailure> {
    if source.kind != GitComparisonKind::Branch {
        return Ok(true);
    }
    let (Some(head), Some(base)) = (&source.after, &source.base) else {
        return Ok(false);
    };
    refs_stand(checkout, source.branch.as_deref(), head, Some(base), cancel)
}

/// Whether HEAD is on this branch, or detached, at this commit, and a named
/// base where it was. No other ref is read.
pub(super) fn refs_stand(
    checkout: &Checkout,
    branch: Option<&[u8]>,
    head: &str,
    base: Option<&GitReviewBase>,
    cancel: &AtomicBool,
) -> Result<bool, GitFailure> {
    use keepdeck_git::{refs, repo};
    let mut named = vec![(b"HEAD".as_slice(), head)];
    if let Some((name, oid)) = base.and_then(|base| Some((base.reference.as_ref()?, &base.oid))) {
        if !(name.starts_with(b"refs/heads/") || name.starts_with(b"refs/remotes/")) {
            return Ok(false);
        }
        named.push((name, oid));
    }
    let dir = checkout.selected();
    let current = repo::current_branch_with_cancel(dir, Some(cancel))
        .map_err(|_| GitFailure::Unavailable)?;
    Ok(current.as_deref() == branch
        && refs::matches(dir, named, cancel).map_err(|_| GitFailure::Unavailable)?)
}

/// What the recorded commits are and which snapshot they make. Both are still
/// in the object store, but the files they change are not looked for.
fn recorded(
    checkout: &Checkout,
    provenance: &GitProvenance,
    cancel: &AtomicBool,
) -> Result<(Comparison, [u8; 32]), Unopened> {
    let comparison = pair::comparison(provenance).ok_or(Closed::NotCommits)?;
    let after = provenance.after.as_deref().ok_or(Closed::NotCommits)?;
    for id in provenance.before.as_deref().into_iter().chain([after]) {
        if !range::present(checkout, id, cancel)? {
            return Err(Closed::CommitMissing.into());
        }
    }
    let snapshot = seal(&comparison, provenance)?;
    Ok((comparison, snapshot))
}

impl Pair {
    pub fn open(
        checkout: &Checkout,
        provenance: Arc<GitProvenance>,
        cancel: &AtomicBool,
    ) -> Result<Self, Unopened> {
        let (comparison, snapshot) = recorded(checkout, &provenance, cancel)?;
        let after = provenance.after.as_deref().ok_or(Closed::NotCommits)?;
        let before = provenance.before.as_deref();
        let choice = match (&comparison, before) {
            (Comparison::Commit { .. }, parent) => Choice::Parent {
                commit: after,
                parent,
            },
            (_, Some(base)) => Choice::Recorded {
                base,
                target: after,
            },
            _ => return Err(Closed::NotCommits.into()),
        };
        // Neither choice looks at the refs, so there is no graph to name.
        let prepared = content::checked(checkout, cancel, || {
            range::prepare(checkout, "", choice, cancel).map_err(revision::failure)
        })?;
        Ok(Self {
            source: identify(checkout)?,
            snapshot,
            comparison,
            provenance,
            prepared,
        })
    }

    pub(super) fn reopen(
        checkout: &Checkout,
        source: Arc<GitProvenance>,
        index: Option<u32>,
        latest: bool,
        cancel: &AtomicBool,
    ) -> Result<ReviewFile, GitFailure> {
        if latest && !content::checked(checkout, cancel, || stands(checkout, &source, cancel))? {
            return Err(GitFailure::Stale);
        }
        let opened = match index {
            Some(index) => Self::open(checkout, source, cancel)
                .and_then(|pair| Ok(pair.file(checkout, index, cancel)?)),
            None => Self::whole(checkout, &source, cancel),
        };
        opened.map_err(|why| match why {
            Unopened::Closed(_) => GitFailure::Unavailable,
            Unopened::Git(why) => why,
        })
    }

    /// The comparison itself, without any text. Reviews ask for it around each
    /// read and write, so it must not cost a look through all changed files.
    fn whole(
        checkout: &Checkout,
        provenance: &GitProvenance,
        cancel: &AtomicBool,
    ) -> Result<ReviewFile, Unopened> {
        let (comparison, snapshot) = content::checked(checkout, cancel, || {
            Ok(recorded(checkout, provenance, cancel))
        })??;
        Ok(ReviewFile {
            source: identify(checkout)?,
            comparison,
            provenance: provenance.clone(),
            snapshot,
            pair: no_file(String::new()),
            contents: Default::default(),
            renamed: false,
            fixed: None,
        })
    }

    pub fn file(
        &self,
        checkout: &Checkout,
        index: u32,
        cancel: &AtomicBool,
    ) -> Result<ReviewFile, GitFailure> {
        let pair = content::checked(checkout, cancel, || {
            let (scope, version) = Default::default();
            revision::file(checkout, &self.prepared, index, scope, version, cancel)
        })?;
        let change = self.prepared.entries().get(index as usize);
        Ok(ReviewFile {
            source: self.source.clone(),
            comparison: self.comparison.clone(),
            provenance: (*self.provenance).clone(),
            snapshot: self.snapshot,
            pair,
            contents: Default::default(),
            renamed: change.is_some_and(|change| change.kind == Changed::Renamed),
            fixed: None,
        })
    }

    pub fn presentation(&self) -> Presentation {
        Presentation::Git {
            snapshot: hex(self.snapshot),
        }
    }

    pub fn len(&self) -> usize {
        self.prepared.entries().len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn entries(&self, from: usize) -> impl Iterator<Item = Entry> + '_ {
        let changes = self.prepared.entries().iter().enumerate().skip(from);
        changes.filter_map(|(index, change)| {
            let path = |side: &keepdeck_git::compare::Side| GitName::from(side.path.clone());
            let name = change.after.as_ref().or(change.before.as_ref()).map(path)?;
            let from = match change.kind {
                Changed::Renamed | Changed::Copied => change.before.as_ref().map(path),
                _ => None,
            };
            Some(Entry {
                index: index as u32,
                change: change.kind.into(),
                name: (&name).into(),
                from: from.as_ref().map(Into::into),
            })
        })
    }

    /// The bytes it keeps in memory.
    pub fn size(&self) -> usize {
        let sides = |change: &Change| {
            let sides = change.before.iter().chain(&change.after);
            sides
                .map(|side| side.path.capacity() + side.oid.capacity())
                .sum::<usize>()
        };
        let entries = self.prepared.entries().iter();
        size_of::<Self>()
            + entries
                .map(|change| size_of::<Change>() + sides(change))
                .sum::<usize>()
    }
}
