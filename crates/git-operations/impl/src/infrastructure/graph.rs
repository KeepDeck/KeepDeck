use super::{content, Pin};
mod branch;
use crate::domain::history::Branches;
use crate::domain::tag_range::Tags;
use crate::domain::wire::{
    GitFailure, GitGraphPage, GitGraphRow, GitName, GitSearch, GitTagFrom, GitTagRange, GitTagRef,
};
use crate::domain::GRAPH_PAGE_SIZE;
pub(super) use branch::summary;
use keepdeck_git::checkout::Checkout;
use keepdeck_git::graph::{Cancel, Cursor, Error, Filter, Row};
use keepdeck_git::snapshot::{Shallow, Snapshot};
use keepdeck_git::GitError;

fn starts(snapshot: &Snapshot) -> impl Iterator<Item = &str> {
    snapshot
        .refs
        .iter()
        .flatten()
        .filter_map(|r| r.commit.as_deref())
        .chain(snapshot.status.oid.as_deref())
}
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use uuid::Uuid;

pub(super) struct Tips {
    pub(super) version: String,
    starts: Vec<String>,
    tags: Tags,
    branches: Branches,
    head: Option<String>,
    branch: Option<Box<[u8]>>,
    creation: Option<keepdeck_git::refs::BranchCreation>,
    boundary: Shallow,
}

/// Where HEAD and the shallow boundary were in one graph version. Small
/// enough to outlive the tips, which hold every ref.
#[derive(Clone)]
pub(super) struct Place {
    pub(super) graph: String,
    pub(super) branch: Option<Box<[u8]>>,
    /// None on an unborn branch.
    pub(super) head: Option<String>,
    pub(super) shallow: Shallow,
}

impl Tips {
    pub(super) fn place(&self) -> Place {
        Place {
            graph: self.version.clone(),
            branch: self.branch.clone(),
            head: self.head.clone(),
            shallow: self.boundary,
        }
    }
}

// There is only one snapshot probe per pin. Stage its inputs on that worker.
// Only AcceptGraph publishes them, before answering the snapshot request.
pub(super) fn prepare(pin: &Pin, snapshot: &Snapshot) -> Result<(), GitFailure> {
    let version = snapshot.graph_version.as_ref().ok_or(GitFailure::Changed)?;
    if pin
        .prepared
        .lock()
        .unwrap()
        .as_ref()
        .is_some_and(|t| t.version == *version)
    {
        return Ok(());
    }
    let mut tags = Tags::default();
    let mut branches = Branches::default();
    for r in snapshot.refs.iter().flatten() {
        if let Some(commit) = &r.commit {
            tags.insert(&r.name, &r.oid, commit);
            branches.insert(&r.name, commit);
        }
    }
    let tips = Tips {
        version: version.clone(),
        starts: starts(snapshot).map(str::to_owned).collect(),
        tags,
        branches,
        head: snapshot.status.oid.clone(),
        branch: snapshot.status.branch.clone(),
        creation: snapshot.creation.clone(),
        boundary: snapshot.shallow.ok_or(GitFailure::Changed)?,
    };
    *pin.prepared.lock().unwrap() = Some(Arc::new(tips));
    Ok(())
}

// The handler alone owns Walk. A worker can outlive it, but only has
// access to its own slot, never the slot of a subsequent walk.
#[derive(Default)]
pub(super) struct Walk {
    pub(super) shared: Arc<Shared>,
}

#[derive(Default)]
pub(super) struct Shared {
    cancelled: AtomicBool,
    slot: Mutex<Slot>,
    range: OnceLock<GitTagRange>,
}

impl Shared {
    /// Start filling the bounded queue only. The handler retains the Walk
    /// until the snapshot is accepted and a history page is requested.
    pub(super) fn preload(&self, checkout: &Checkout, first: &Snapshot) {
        if self.cancelled.load(Ordering::Acquire) {
            return;
        }
        // Failure to speculate must not prevent the normal on-demand read.
        if let Ok(cursor) = Cursor::open(checkout.selected(), starts(first), None) {
            let mut slot = self.slot.lock().unwrap();
            if matches!(*slot, Slot::Opening) {
                *slot = Slot::Live {
                    cancel: cursor.cancel_handle(),
                    idle: Some(cursor),
                    preloaded: true,
                };
            }
        }
    }
}

#[derive(Default)]
enum Slot {
    #[default]
    Opening,
    Live {
        cancel: Cancel,
        idle: Option<Cursor>,
        preloaded: bool,
    },
    Closed,
}

impl Drop for Walk {
    fn drop(&mut self) {
        // Path probes can block before a cursor exists or after its last page.
        self.shared.cancelled.store(true, Ordering::Release);
        let old = std::mem::replace(&mut *self.shared.slot.lock().unwrap(), Slot::Closed);
        if let Slot::Live { cancel, .. } = old {
            cancel.cancel();
        }
    }
}

impl Slot {
    fn reopen(&mut self) -> Result<(), GitFailure> {
        if !matches!(self, Self::Live { .. }) {
            return Err(GitFailure::Stale);
        }
        *self = Self::Opening;
        Ok(())
    }

    fn take(&mut self) -> Result<Option<(Cursor, bool)>, GitFailure> {
        match self {
            Self::Opening => Ok(None),
            Self::Live {
                idle, preloaded, ..
            } => {
                let cursor = idle.take().ok_or(GitFailure::Stale)?;
                Ok(Some((cursor, std::mem::take(preloaded))))
            }
            Self::Closed => Err(GitFailure::Stale),
        }
    }

    fn publish(&mut self, cursor: &Cursor) -> Result<(), GitFailure> {
        if !matches!(self, Self::Opening) {
            cursor.cancel_handle().cancel();
            return Err(GitFailure::Stale);
        }
        *self = Self::Live {
            cancel: cursor.cancel_handle(),
            idle: None,
            preloaded: false,
        };
        Ok(())
    }
}

fn verify(checkout: &Checkout, tips: &Tips, cancelled: &AtomicBool) -> Result<(), GitFailure> {
    content::verify(checkout, cancelled)?;
    tips.boundary
        .verify(checkout)
        .map_err(|_| GitFailure::Stale)
}

fn failure(error: Error) -> GitFailure {
    match error {
        Error::Cancelled => GitFailure::Stale,
        _ => GitFailure::Unavailable,
    }
}

fn verify_range(checkout: &Checkout, shared: &Shared) -> Result<(), GitFailure> {
    let Some(range) = shared.range.get() else {
        return Ok(());
    };
    let refs = std::iter::once(&range.to)
        .chain(range.from.as_ref())
        .map(|r| (r.name.bytes(), r.oid.as_str()));
    let result = keepdeck_git::refs::matches(checkout.selected(), refs, &shared.cancelled);
    if shared.cancelled.load(Ordering::Acquire) {
        return Err(GitFailure::Stale);
    }
    match result {
        Ok(true) => Ok(()),
        Ok(false) => Err(GitFailure::Stale),
        Err(_) => Err(GitFailure::Unavailable),
    }
}

fn resolve_range(
    checkout: &Checkout,
    tags: &Tags,
    shared: &Shared,
    to: &GitTagRef,
    from: &GitTagFrom,
) -> Result<GitTagRange, GitFailure> {
    let tip = tags.commit(to)?;
    let from = match from {
        GitTagFrom::Start => None,
        GitTagFrom::Tag { tag } => {
            tags.commit(tag)?;
            Some(tag.clone())
        }
        GitTagFrom::Auto => {
            let mut previous = tags.previous(tip);
            if !previous.complete() {
                let mut cursor = Cursor::open(checkout.selected(), [tip], None).map_err(failure)?;
                shared.slot.lock().unwrap().publish(&cursor)?;
                while !previous.complete() {
                    let page = cursor.next_page(GRAPH_PAGE_SIZE).map_err(failure)?;
                    for row in page.rows {
                        previous.visit(&row.commit.sha, row.parents);
                        if previous.complete() {
                            break;
                        }
                    }
                    if !page.has_more {
                        break;
                    }
                }
                drop(cursor);
                shared.slot.lock().unwrap().reopen()?;
            }
            previous.result()
        }
    };
    Ok(GitTagRange {
        to: to.clone(),
        from,
    })
}

fn start(
    checkout: &Checkout,
    tips: &Tips,
    range: Option<&GitTagRange>,
    query: Option<GitSearch>,
) -> Result<Cursor, GitFailure> {
    let dir = checkout.selected();
    let filter = match query {
        Some(GitSearch::BranchRange { target, filter }) => {
            return Cursor::range_with_text(dir, &target.head, target.base.oid(), filter)
                .map_err(failure);
        }
        Some(GitSearch::TagRange { .. }) => {
            let range = range.ok_or(GitFailure::Stale)?;
            let to = tips.tags.commit(&range.to)?;
            let from = range
                .from
                .as_ref()
                .map(|tag| tips.tags.commit(tag))
                .transpose()?;
            return Cursor::range(dir, to, from).map_err(failure);
        }
        None => None,
        Some(GitSearch::Text { text }) => Some(Filter::Text(text)),
        Some(GitSearch::Message { text }) => Some(Filter::Message(text)),
        Some(GitSearch::Author { text }) => Some(Filter::Author(text)),
        Some(GitSearch::Sha { text }) => Some(Filter::Sha(text)),
        Some(GitSearch::Tip { oid }) => Some(Filter::Tip(oid)),
        Some(GitSearch::Path { path }) => Some(Filter::Path(match path {
            GitName::Text(path) => path.into_bytes(),
            GitName::Raw { bytes } => bytes,
        })),
        Some(GitSearch::Clear) => return Err(GitFailure::Stale),
    };
    Cursor::open(dir, tips.starts.iter().map(String::as_str), filter.as_ref()).map_err(failure)
}

fn consume(
    checkout: &Checkout,
    tips: &Tips,
    shared: &Shared,
    query: Option<GitSearch>,
) -> Result<keepdeck_git::graph::Page, GitFailure> {
    let slot = &shared.slot;
    let open = |query| -> Result<Cursor, GitFailure> {
        let cursor = start(checkout, tips, shared.range.get(), query)?;
        // Release may have arrived during open, before we had a handle.
        slot.lock().unwrap().publish(&cursor)?;
        Ok(cursor)
    };
    let ready = slot.lock().unwrap().take()?;
    let (mut cursor, preloaded) = match ready {
        Some(cursor) => cursor,
        None => (open(query)?, false),
    };
    let page = match cursor.next_page(GRAPH_PAGE_SIZE) {
        // A speculative log can exit after open. Only its first page may
        // restart from the pinned tips, before any rows have been published.
        Err(Error::Git(GitError::Command { .. })) if preloaded => {
            drop(cursor);
            verify(checkout, tips, &shared.cancelled)?;
            slot.lock().unwrap().reopen()?;
            cursor = open(None)?;
            cursor.next_page(GRAPH_PAGE_SIZE).map_err(failure)?
        }
        result => result.map_err(failure)?,
    };
    if page.has_more {
        let mut state = slot.lock().unwrap();
        let Slot::Live { idle, .. } = &mut *state else {
            return Err(GitFailure::Stale);
        };
        *idle = Some(cursor);
    }
    Ok(page)
}

pub(super) fn read(
    pin: &Pin,
    tips: &Tips,
    shared: &Shared,
    scope: String,
    query: Option<GitSearch>,
) -> Result<GitGraphPage, GitFailure> {
    if shared.cancelled.load(Ordering::Acquire) {
        return Err(GitFailure::Stale);
    }
    let checkout = pin.checkout.get().ok_or(GitFailure::Revoked)?;
    verify(checkout, tips, &shared.cancelled)?;
    let first = shared.range.get().is_none();
    let result = (|| {
        if let Some(GitSearch::BranchRange { target, .. }) = &query {
            let target = target.clone();
            let opening = matches!(*shared.slot.lock().unwrap(), Slot::Opening);
            return branch::checked(checkout, tips, &target, &shared.cancelled, opening, || {
                consume(checkout, tips, shared, query)
            });
        }
        if let (true, Some(GitSearch::TagRange { to, from })) = (first, &query) {
            let range = resolve_range(checkout, &tips.tags, shared, to, from)?;
            shared.range.set(range).map_err(|_| GitFailure::Stale)?;
        }
        verify_range(checkout, shared)?;
        let page = consume(checkout, tips, shared, query);
        verify_range(checkout, shared)?;
        page
    })();
    // A changed checkout takes precedence even if resolving a tag failed.
    verify(checkout, tips, &shared.cancelled)?;
    let page = result?;
    Ok(GitGraphPage {
        scope,
        version: tips.version.clone(),
        tag_range: if first {
            shared.range.get().cloned()
        } else {
            None
        },
        rows: page.rows.into_iter().map(Into::into).collect(),
        next: page.has_more.then(|| Uuid::new_v4().to_string()),
    })
}

impl From<Row> for GitGraphRow {
    fn from(row: Row) -> Self {
        Self {
            oid: row.commit.sha,
            parents: row.parents,
            author: row.commit.author,
            timestamp: row.commit.timestamp,
            subject: row.commit.subject,
            author_truncated: row.author_truncated,
            subject_truncated: row.subject_truncated,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::infrastructure::{snapshot, tests::git};
    use std::path::Path;

    #[test]
    fn tag_ranges_pin_direct_ids_and_recheck_both_ends_across_pages() {
        use std::fmt::Write;
        for format in ["sha1", "sha256"] {
            let tmp = tempfile::tempdir().unwrap();
            let dir = tmp.path();
            let run = |args: &[&str]| git(dir, args, b"");
            run(&[
                "init",
                "-q",
                "-b",
                "main",
                &format!("--object-format={format}"),
            ]);
            let mut commits = String::new();
            for i in 0..=GRAPH_PAGE_SIZE + 1 {
                writeln!(
                    commits,
                    "commit refs/heads/main\ncommitter Test <t@example.invalid> {} +0000\ndata 0\n",
                    1700000000 + i
                )
                .unwrap();
            }
            git(dir, &["fast-import", "--quiet"], commits.as_bytes());
            let root = run(&["rev-list", "--max-parents=0", "HEAD"]);
            run(&["tag", "-am", "base", "old", &root]);
            run(&["tag", "-am", "top", "release/new"]);
            run(&["tag", "alias"]);
            run(&["tag", "tree", "HEAD^{tree}"]);
            let tag = |name: &str| GitTagRef {
                name: GitName::Text(name.to_owned()),
                oid: run(&["rev-parse", name]),
            };
            let old = tag("refs/tags/old");
            let new = tag("refs/tags/release/new");
            let pin = Pin::default();
            pin.checkout.set(Checkout::open(dir).unwrap()).unwrap();
            snapshot::read(&pin, None, "scope".into(), true, None).unwrap();
            let tips = pin.prepared.lock().unwrap().clone().unwrap();
            let page = |shared: &Shared, to: &GitTagRef, from| {
                read(
                    &pin,
                    &tips,
                    shared,
                    "scope".into(),
                    Some(GitSearch::TagRange {
                        to: to.clone(),
                        from,
                    }),
                )
            };
            let auto = |shared: &Shared| page(shared, &new, GitTagFrom::Auto);
            let walk = Walk::default();
            let first = auto(&walk.shared).unwrap();
            assert_eq!(first.rows.len(), GRAPH_PAGE_SIZE);
            assert!(first.next.is_some());
            assert_eq!(
                first.tag_range,
                Some(GitTagRange {
                    to: new.clone(),
                    from: Some(old.clone())
                })
            );
            let end = auto(&walk.shared).unwrap();
            assert_eq!(end.rows.len(), 1);
            assert_eq!(end.rows[0].parents, std::slice::from_ref(&root));
            assert!(end.next.is_none() && end.tag_range.is_none());

            let once = |to: &GitTagRef, from| page(&Walk::default().shared, to, from);
            let equal = once(
                &new,
                GitTagFrom::Tag {
                    tag: tag("refs/tags/alias"),
                },
            )
            .unwrap();
            assert!(equal.rows.is_empty() && equal.tag_range.unwrap().from.is_some());
            let earliest = once(&old, GitTagFrom::Auto).unwrap();
            assert_eq!(earliest.rows[0].oid, root);
            assert_eq!(earliest.tag_range.unwrap().from, None);
            assert_eq!(
                once(&new, GitTagFrom::Start)
                    .unwrap()
                    .tag_range
                    .unwrap()
                    .from,
                None
            );
            let forged = GitTagRef {
                name: new.name.clone(),
                oid: run(&["rev-parse", "HEAD"]),
            };
            for bad in [forged, tag("refs/heads/main"), tag("refs/tags/tree")] {
                assert_eq!(once(&bad, GitTagFrom::Start), Err(GitFailure::Stale));
                assert_eq!(
                    once(&new, GitTagFrom::Tag { tag: bad }),
                    Err(GitFailure::Stale)
                );
            }
            for name in ["refs/tags/old", "refs/tags/release/new"] {
                let walk = Walk::default();
                assert!(auto(&walk.shared).unwrap().next.is_some());
                let oid = run(&["rev-parse", name]);
                run(&["update-ref", name, "HEAD~1"]);
                assert_eq!(auto(&walk.shared), Err(GitFailure::Stale));
                run(&["update-ref", name, &oid]);
            }
        }
    }

    #[test]
    fn history_and_tip_search_share_only_commit_targets_of_pinned_refs() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        git(dir, &["init", "-q", "-b", "main"], b"");
        let tree = git(dir, &["mktree"], b"");
        let main = git(dir, &["commit-tree", &tree], b"main");
        let tagged = git(dir, &["commit-tree", &tree], b"only via tag");
        git(dir, &["update-ref", "HEAD", &main], b"");
        git(dir, &["tag", "-am", "inner", "inner", &tagged], b"");
        git(dir, &["tag", "-am", "outer", "outer", "inner"], b"");
        let outer = git(dir, &["rev-parse", "outer"], b"");
        git(dir, &["tag", "-d", "inner"], b"");
        git(dir, &["tag", "tree", &tree], b"");
        let missing = git(dir, &["hash-object", "-w", "--stdin"], b"lost");
        git(dir, &["tag", "missing", &missing], b"");
        let objects = dir.join(".git/objects");
        std::fs::remove_file(objects.join(&missing[..2]).join(&missing[2..])).unwrap();

        let pin = Pin::default();
        pin.checkout.set(Checkout::open(dir).unwrap()).unwrap();
        let state = snapshot::read(&pin, None, "scope".into(), true, None).unwrap();
        let repo = state.repository.unwrap();
        let reference = |name: &str| {
            let name = GitName::Text(format!("refs/tags/{name}"));
            repo.refs.iter().find(|r| r.name == name).unwrap()
        };
        assert_eq!(reference("outer").oid, outer);
        assert_eq!(reference("outer").commit.as_ref(), Some(&tagged));
        assert_eq!(reference("tree").oid, tree);
        assert!(reference("tree").commit.is_none());
        assert_eq!(reference("missing").oid, missing);
        assert!(reference("missing").commit.is_none());

        let tips = pin.prepared.lock().unwrap().clone().unwrap();
        let page = |query| read(&pin, &tips, &Shared::default(), "scope".into(), query);
        let history = page(None).unwrap();
        assert_eq!(history.rows.len(), 2);
        assert!(history.rows.iter().any(|row| row.oid == main));
        assert!(history.rows.iter().any(|row| row.oid == tagged));
        let tip = |oid| page(Some(GitSearch::Tip { oid }));
        for oid in [main, tagged] {
            let hit = tip(oid.clone()).unwrap();
            assert_eq!(hit.rows.len(), 1);
            assert_eq!(hit.rows[0].oid, oid);
        }
        // Tag object IDs remain visible for copying, never as graph tips.
        for oid in [tree, missing, outer] {
            assert_eq!(tip(oid), Err(GitFailure::Unavailable));
        }
    }

    #[test]
    fn only_a_shallow_snapshot_primes_the_same_history_as_a_cold_walk() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        git(dir, &["init", "-q", "-b", "main"], b"");
        let tree = git(dir, &["mktree"], b"");
        let parent = git(dir, &["commit-tree", &tree], b"old");
        let tip = git(dir, &["commit-tree", &tree, "-p", &parent], b"tip");
        git(dir, &["update-ref", "HEAD", &tip], b"");
        git(dir, &["tag", "-am", "base", "base", &parent], b"");

        let pin = Pin::default();
        pin.checkout.set(Checkout::open(dir).unwrap()).unwrap();
        let walk = Walk::default();
        let load = || snapshot::read(&pin, None, "scope".into(), true, Some(&walk.shared)).unwrap();
        load();
        assert!(matches!(*walk.shared.slot.lock().unwrap(), Slot::Opening));
        std::fs::write(dir.join(".git/shallow"), format!("{tip}\n")).unwrap();
        load();
        let tips = pin.prepared.lock().unwrap().clone().unwrap();
        assert!(matches!(
            *walk.shared.slot.lock().unwrap(),
            Slot::Live { idle: Some(_), .. }
        ));
        let page = |shared| read(&pin, &tips, shared, "scope".into(), None).unwrap();
        let early = page(&walk.shared);
        assert_eq!(early, page(&Shared::default()));
        assert_eq!(early.rows.len(), 2);
        assert!(early.rows.iter().all(|row| row.parents.is_empty()));
    }

    #[test]
    fn only_a_failed_preload_restarts_from_the_accepted_tips() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        git(dir, &["init", "-q", "-b", "main"], b"");
        let tree = git(dir, &["mktree"], b"");
        let tip = git(dir, &["commit-tree", &tree], b"tip");
        git(dir, &["update-ref", "HEAD", &tip], b"");
        std::fs::write(dir.join(".git/shallow"), format!("{tip}\n")).unwrap();
        let pin = Pin::default();
        pin.checkout.set(Checkout::open(dir).unwrap()).unwrap();
        snapshot::read(&pin, None, "scope".into(), true, None).unwrap();
        let tips = pin.prepared.lock().unwrap().clone().unwrap();

        // A well-formed missing object makes log exit after a successful open.
        let missing = "f".repeat(tip.len());
        let failed = |preloaded| {
            let walk = Walk::default();
            let cursor = Cursor::open(dir, [missing.as_str()], None).unwrap();
            *walk.shared.slot.lock().unwrap() = Slot::Live {
                cancel: cursor.cancel_handle(),
                idle: Some(cursor),
                preloaded,
            };
            walk
        };
        let page = |walk: &Walk| read(&pin, &tips, &walk.shared, "scope".into(), None);
        assert_eq!(page(&failed(false)), Err(GitFailure::Unavailable));
        let recovered = page(&failed(true)).unwrap();
        assert_eq!(recovered.rows.len(), 1);
        assert_eq!(recovered.rows[0].oid, tip);
        let expired = failed(true);
        std::fs::remove_file(dir.join(".git/shallow")).unwrap();
        assert_eq!(page(&expired), Err(GitFailure::Stale));
    }

    #[test]
    fn release_cancels_the_cursor_on_either_side_of_handle_publication() {
        // An empty cursor normally returns a clean EOF. Its cancellation
        // signal is observable without scheduling a reader or sleeping.
        let open = || Cursor::open(Path::new("."), [], None).unwrap();
        let first = Walk::default();
        let worker = first.shared.clone();
        let mut late = open();
        drop(first);
        let fresh = Walk::default();
        let mut active = open();
        fresh.shared.slot.lock().unwrap().publish(&active).unwrap();
        assert_eq!(
            worker.slot.lock().unwrap().publish(&late),
            Err(GitFailure::Stale)
        );
        assert!(matches!(late.next_page(1), Err(Error::Cancelled)));
        assert!(active.next_page(1).unwrap().rows.is_empty());
        drop(fresh);
        assert!(matches!(active.next_page(1), Err(Error::Cancelled)));
    }
}
