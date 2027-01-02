//! Read two commits as they are named, whatever HEAD, the branches or the
//! files do meanwhile. A lost object is an answer, never another version.
use super::*;
use crate::domain::pair::{self, Closed, Entry};
use crate::domain::reading::Name;
use crate::infrastructure::content;
use keepdeck_git::compare::{
    list::{List, Listing},
    shelf::Shelf,
    Change, Kind as Changed, Side,
};

/// Two recorded commits. The same record always makes the same snapshot.
pub struct Pair {
    source: Arc<GitProvenance>,
    comparison: Comparison,
    snapshot: [u8; 32],
}

/// The changed files of one pair.
pub struct Files {
    snapshot: [u8; 32],
    list: Arc<List>,
}

/// One of them, with the objects on its two sides. It opens only in the pair
/// that listed it, and needs the list no more.
#[derive(Debug)]
pub struct Listed {
    snapshot: [u8; 32],
    index: u32,
    change: Change,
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

/// The commits are still in the object store. The files they change are not
/// looked for.
fn present(
    checkout: &Checkout,
    source: &GitProvenance,
    cancel: &AtomicBool,
) -> Result<bool, GitFailure> {
    for id in source.before.iter().chain(&source.after) {
        if !range::present(checkout, id, cancel).map_err(revision::failure)? {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Open what a review is about from what was recorded of it: a file that was
/// listed, or the comparison itself without any text.
pub(super) fn reopen(
    checkout: &Checkout,
    source: Arc<GitProvenance>,
    file: Option<&Listed>,
    latest: bool,
    cancel: &AtomicBool,
) -> Result<ReviewFile, GitFailure> {
    let pair = Pair::new(source).map_err(|_| GitFailure::Unavailable)?;
    content::checked(checkout, cancel, || {
        if latest && !stands(checkout, &pair.source, cancel)? {
            return Err(GitFailure::Stale);
        }
        if !present(checkout, &pair.source, cancel)? {
            return Err(GitFailure::Unavailable);
        }
        pair.review(checkout, file, cancel)
    })
}

/// Whether an open file is still what `reopen` would give. Its text belongs
/// to exact objects, so it is not read again.
pub(super) fn renews(
    checkout: &Checkout,
    file: &ReviewFile,
    source: &GitProvenance,
    latest: bool,
    cancel: &AtomicBool,
) -> Result<bool, GitFailure> {
    content::checked(checkout, cancel, || {
        Ok(file.provenance == *source
            && identify(checkout)? == file.source
            && (!latest || stands(checkout, source, cancel)?)
            && present(checkout, source, cancel)?)
    })
}

impl Pair {
    /// Known by what was recorded alone. Git is not asked.
    pub fn new(source: Arc<GitProvenance>) -> Result<Self, Closed> {
        let comparison = pair::comparison(&source).ok_or(Closed::NotCommits)?;
        let snapshot = seal(&comparison, &source).map_err(|_| Closed::NotCommits)?;
        Ok(Self {
            source,
            comparison,
            snapshot,
        })
    }

    pub fn source(&self) -> &Arc<GitProvenance> {
        &self.source
    }

    pub fn presentation(&self) -> Presentation {
        Presentation::Git {
            snapshot: hex(self.snapshot),
        }
    }

    /// Name a lost commit, whether or not its files are still listed.
    pub fn check(&self, checkout: &Checkout, cancel: &AtomicBool) -> Result<(), Unopened> {
        let found = content::checked(checkout, cancel, || present(checkout, &self.source, cancel))?;
        found.then_some(()).ok_or(Closed::CommitMissing.into())
    }

    /// The changed files, from the shelf or from Git. `make` is called before
    /// Git is asked, and can refuse that.
    pub fn files(
        &self,
        shelf: &Shelf,
        stop: &dyn Fn() -> bool,
        cancel: &AtomicBool,
        make: impl FnOnce() -> Result<Checkout, Unopened>,
    ) -> Result<Files, Unopened> {
        let list = shelf.read(self.snapshot, stop, || {
            let checkout = make()?;
            self.check(&checkout, cancel)?;
            content::checked(&checkout, cancel, || Ok(self.listing(&checkout, cancel)))?
        })?;
        Ok(Files {
            snapshot: self.snapshot,
            list,
        })
    }

    /// Neither kind looks at the refs.
    fn listing(&self, checkout: &Checkout, cancel: &AtomicBool) -> Result<Listing, Unopened> {
        let (before, after) = (self.source.before.as_deref(), self.source.after.as_deref());
        let after = after.ok_or(Closed::NotCommits)?;
        Ok(match (&self.comparison, before) {
            (Comparison::Commit { .. }, parent) => {
                Listing::commit(checkout, after, parent, cancel)?
            }
            (_, Some(base)) => Listing::between(checkout, base, after, cancel)?,
            _ => return Err(Closed::NotCommits.into()),
        })
    }

    /// For an explicit request: try again what the disk has failed to keep.
    pub fn start_anew(&self, shelf: &Shelf) {
        shelf.start_anew(&self.snapshot);
    }

    /// Read both sides of a file from the objects that the list names.
    pub fn file(
        &self,
        checkout: &Checkout,
        file: &Listed,
        cancel: &AtomicBool,
    ) -> Result<ReviewFile, GitFailure> {
        content::checked(checkout, cancel, || {
            self.review(checkout, Some(file), cancel)
        })
    }

    fn review(
        &self,
        checkout: &Checkout,
        file: Option<&Listed>,
        cancel: &AtomicBool,
    ) -> Result<ReviewFile, GitFailure> {
        if file.is_some_and(|file| file.snapshot != self.snapshot) {
            return Err(GitFailure::Stale);
        }
        let pair = match file {
            Some(Listed { change, .. }) => {
                let read = |side: &Option<Side>| {
                    let side = side.as_ref().map(revision::side);
                    side.map(|side| revision::load(checkout, side, cancel))
                        .transpose()
                };
                let (before, after) = (read(&change.before)?, read(&change.after)?);
                let (scope, version) = Default::default();
                GitComparison::new(scope, version, before, after, || {
                    !cancel.load(Ordering::Acquire)
                })
            }
            None => no_file(String::new()),
        };
        Ok(ReviewFile {
            source: identify(checkout)?,
            comparison: self.comparison.clone(),
            provenance: (*self.source).clone(),
            snapshot: self.snapshot,
            pair,
            contents: Default::default(),
            renamed: file.is_some_and(|file| file.change.kind == Changed::Renamed),
            fixed: None,
        })
    }
}

impl Files {
    pub fn len(&self) -> usize {
        self.list.len()
    }

    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    /// None past the last file.
    pub fn get(&self, index: u32) -> Result<Option<Listed>, GitFailure> {
        self.rows(index, 1).next().transpose()
    }

    pub fn page(&self, from: u32) -> Result<Vec<GitCommitChange>, GitFailure> {
        revision::change_page(self.rows(from, crate::domain::GRAPH_PAGE_SIZE).map(|row| {
            row.map(|file| revision::commit_change(file.index, &file.change))
        }))
    }

    /// At most `count` files, each read only when it is asked for.
    pub fn rows(
        &self,
        from: u32,
        count: usize,
    ) -> impl Iterator<Item = Result<Listed, GitFailure>> + '_ {
        let rows = self.list.rows(from as usize, count);
        (from..).zip(rows).map(|(index, change)| {
            Ok(Listed {
                snapshot: self.snapshot,
                index,
                change: change.map_err(revision::failure)?,
            })
        })
    }
}

impl Listed {
    /// The bytes it keeps in memory.
    pub fn size(&self) -> usize {
        let sides = self.change.before.iter().chain(&self.change.after);
        let kept = sides.map(|side| side.path.capacity() + side.oid.capacity());
        size_of::<Self>() + kept.sum::<usize>()
    }

    pub fn entry(&self) -> Entry {
        let Change {
            kind,
            before,
            after,
            ..
        } = &self.change;
        let path = |side: &Side| Name::from(&GitName::from(side.path.clone()));
        let moved = matches!(kind, Changed::Renamed | Changed::Copied);
        let name = after.as_ref().or(before.as_ref());
        Entry {
            index: self.index,
            change: (*kind).into(),
            name: name.map(path).expect("a change has a side"),
            from: before.as_ref().filter(|_| moved).map(path),
        }
    }
}
