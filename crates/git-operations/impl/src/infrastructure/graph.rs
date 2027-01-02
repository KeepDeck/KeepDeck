use super::{content, Pin};
mod archive;
mod branch;
pub(super) use archive::Archive;
use crate::domain::history::Branches;
use crate::domain::tag_range::Tags;
use crate::domain::wire::{
    GitFailure, GitGraphPage, GitGraphRecord, GitGraphRow, GitGraphWindowPage, GitName, GitSearch,
    GitTagFrom, GitTagRange, GitTagRef,
};
use crate::domain::GRAPH_PAGE_SIZE;
pub(super) use branch::summary;
use keepdeck_git::checkout::Checkout;
use keepdeck_git::graph::{Cancel, Cursor, Error, Filter, Row};
use keepdeck_git::snapshot::{Shallow, Snapshot};
use keepdeck_git::GitError;
use std::collections::VecDeque;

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

/// A pin keeps only recently delivered page ends, independently of live
/// continuations. Neither a worker's unaccepted result nor a caller's OID
/// can establish a boundary.
#[derive(Default)]
pub(super) struct SoloReceipts {
    identity: Option<SoloIdentity>,
    pages: VecDeque<SoloEnd>,
}

#[derive(PartialEq, Eq)]
struct SoloIdentity {
    name: GitName,
    tip: String,
    shallow: Shallow,
}

struct SoloEnd {
    oid: String,
    parent: Option<String>,
}

impl SoloReceipts {
    pub(super) fn remember(
        &mut self,
        tips: &Tips,
        name: GitName,
        tip: String,
        end: String,
        parent: Option<String>,
    ) {
        const LIMIT: usize = 16;
        let identity = SoloIdentity {
            name,
            tip,
            shallow: tips.boundary,
        };
        if self.identity.as_ref() != Some(&identity) {
            self.identity = Some(identity);
            self.pages.clear();
        }
        self.pages.retain(|page| page.oid != end);
        if self.pages.len() == LIMIT {
            self.pages.pop_front();
        }
        self.pages.push_back(SoloEnd { oid: end, parent });
    }

    fn parent(
        &self,
        tips: &Tips,
        name: &[u8],
        tip: &str,
        after: &str,
    ) -> Result<Option<String>, GitFailure> {
        if !self.identity.as_ref().is_some_and(|identity| {
            identity.name.bytes() == name
                && identity.tip == tip
                && identity.shallow == tips.boundary
        }) {
            return Err(GitFailure::Stale);
        }
        self.pages
            .iter()
            .find(|page| page.oid == after)
            .map(|page| page.parent.clone())
            .ok_or(GitFailure::Stale)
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
            branches.insert(&r.name, commit, r.symbolic.is_none());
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
    BetweenBatches(String),
    Closed,
}

enum Ready {
    Open(Option<String>),
    Live { cursor: Cursor, preloaded: bool },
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

    fn take(&mut self) -> Result<Ready, GitFailure> {
        match self {
            Self::Opening => Ok(Ready::Open(None)),
            Self::Live {
                idle, preloaded, ..
            } => Ok(Ready::Live {
                cursor: idle.take().ok_or(GitFailure::Stale)?,
                preloaded: std::mem::take(preloaded),
            }),
            Self::BetweenBatches(next) => {
                let next = std::mem::take(next);
                *self = Self::Opening;
                Ok(Ready::Open(Some(next)))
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

fn verify_range(checkout: &Checkout, range: Option<&GitTagRange>, cancelled: &AtomicBool) -> Result<(), GitFailure> {
    let Some(range) = range else {
        return Ok(());
    };
    let refs = std::iter::once(&range.to)
        .chain(range.from.as_ref())
        .map(|r| (r.name.bytes(), r.oid.as_str()));
    let result = keepdeck_git::refs::matches(checkout.selected(), refs, cancelled);
    if cancelled.load(Ordering::Acquire) {
        return Err(GitFailure::Stale);
    }
    match result {
        Ok(true) => Ok(()),
        Ok(false) => Err(GitFailure::Stale),
        Err(_) => Err(GitFailure::Unavailable),
    }
}

fn verify_solo(
    checkout: &Checkout,
    cancelled: &AtomicBool,
    name: &[u8],
    oid: &str,
) -> Result<(), GitFailure> {
    let result =
        keepdeck_git::refs::matches_direct(checkout.selected(), name, oid, cancelled);
    if cancelled.load(Ordering::Acquire) {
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
    resume: Option<&str>,
) -> Result<Cursor, GitFailure> {
    let dir = checkout.selected();
    let filter = match query {
        Some(GitSearch::BranchRange { target, filter }) => {
            return Cursor::range_with_text(dir, &target.head, target.base.oid(), filter)
                .map_err(failure);
        }
        Some(GitSearch::BranchSolo { oid, .. }) => {
            return Cursor::first_parent(dir, resume.unwrap_or(&oid), tips.boundary)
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
    let solo = matches!(query, Some(GitSearch::BranchSolo { .. }));
    let open = |query, resume: Option<String>| -> Result<Cursor, GitFailure> {
        let cursor = start(checkout, tips, shared.range.get(), query, resume.as_deref())?;
        // Release may have arrived during open, before we had a handle.
        slot.lock().unwrap().publish(&cursor)?;
        Ok(cursor)
    };
    let ready = slot.lock().unwrap().take()?;
    let (mut cursor, preloaded) = match ready {
        Ready::Live { cursor, preloaded } => (cursor, preloaded),
        Ready::Open(resume) => (open(query, resume)?, false),
    };
    let mut page = match cursor.next_page(GRAPH_PAGE_SIZE) {
        // A speculative log can exit after open. Only its first page may
        // restart from the pinned tips, before any rows have been published.
        Err(Error::Git(GitError::Command { .. })) if preloaded => {
            drop(cursor);
            verify(checkout, tips, &shared.cancelled)?;
            slot.lock().unwrap().reopen()?;
            cursor = open(None, None)?;
            cursor.next_page(GRAPH_PAGE_SIZE).map_err(failure)?
        }
        result => result.map_err(failure)?,
    };
    let next = page
        .rows
        .last()
        .filter(|_| solo && !page.has_more)
        .and_then(|row| row.parents.first());
    if page.has_more || next.is_some() {
        let mut state = slot.lock().unwrap();
        let Slot::Live { idle, .. } = &mut *state else {
            return Err(GitFailure::Stale);
        };
        if let Some(next) = next {
            *state = Slot::BetweenBatches(next.clone());
            page.has_more = true;
        } else {
            *idle = Some(cursor);
        }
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
        if let Some(GitSearch::BranchSolo { name, oid, after }) = &query {
            let name = tips.branches.solo(name, oid)?;
            verify_solo(checkout, &shared.cancelled, name, oid)?;
            let resumed = {
                let mut slot = shared.slot.lock().unwrap();
                if let (Slot::Opening, Some(after)) = (&*slot, after) {
                    let parent = pin.solo.lock().unwrap().parent(tips, name, oid, after)?;
                    let has_more = parent.is_some();
                    *slot = parent.map(Slot::BetweenBatches).unwrap_or(Slot::Closed);
                    Some(keepdeck_git::graph::Page {
                        rows: vec![],
                        has_more,
                    })
                } else {
                    None
                }
            };
            let oid = oid.clone();
            let page = match resumed {
                Some(page) => Ok(page),
                None => consume(checkout, tips, shared, query),
            };
            verify_solo(checkout, &shared.cancelled, name, &oid)?;
            return page;
        }
        if let (true, Some(GitSearch::TagRange { to, from })) = (first, &query) {
            let range = resolve_range(checkout, &tips.tags, shared, to, from)?;
            shared.range.set(range).map_err(|_| GitFailure::Stale)?;
        }
        verify_range(checkout, shared.range.get(), &shared.cancelled)?;
        let page = consume(checkout, tips, shared, query);
        verify_range(checkout, shared.range.get(), &shared.cancelled)?;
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

pub(super) fn record(archive: &Archive, record: GitGraphRecord, page: &GitGraphPage) {
    if let Some(range) = &page.tag_range {
        let _ = archive.range.set(range.clone());
    }
    archive.record(record, &page.rows);
}

pub(super) fn read_window(
    pin: &Pin,
    tips: &Tips,
    archive: &Archive,
    scope: String,
    index: u32,
) -> Result<Option<GitGraphWindowPage>, GitFailure> {
    let checkout = pin.checkout.get().ok_or(GitFailure::Revoked)?;
    let cancelled = &archive.cancelled;
    verify(checkout, tips, cancelled)?;
    let Some((start, stored)) = archive.read(index) else {
        return Ok(None);
    };
    let read = || {
        let ids = stored.rows.iter().map(|row| row.oid.as_str());
        let mut cursor = Cursor::ordered_metadata(checkout.selected(), ids).map_err(failure)?;
        archive.start_replay(cursor.cancel_handle())?;
        let rows = cursor.next_page(stored.rows.len()).map_err(failure);
        archive.finish_replay();
        let rows = rows?;
        if rows.has_more || rows.rows.len() != stored.rows.len() {
            return Err(GitFailure::Unavailable);
        }
        rows.rows
            .into_iter()
            .zip(stored.rows)
            .map(|(row, saved)| {
                if row.commit.sha != saved.oid {
                    return Err(GitFailure::Unavailable);
                }
                Ok(GitGraphRow {
                    parents: saved.parents,
                    ..row.into()
                })
            })
            .collect()
    };
    let result = match &archive.query {
        Some(GitSearch::BranchRange { target, .. }) => {
            branch::checked(checkout, tips, target, cancelled, false, read)
        }
        Some(GitSearch::BranchSolo { name, oid, .. }) => {
            let name = tips.branches.solo(name, oid)?;
            verify_solo(checkout, cancelled, name, oid)?;
            let result = read();
            verify_solo(checkout, cancelled, name, oid)?;
            result
        }
        _ => {
            verify_range(checkout, archive.range.get(), cancelled)?;
            let result = read();
            verify_range(checkout, archive.range.get(), cancelled)?;
            result
        }
    };
    verify(checkout, tips, cancelled)?;
    Ok(Some(GitGraphWindowPage {
        scope,
        version: tips.version.clone(),
        start,
        lanes: stored.lanes,
        rows: result?,
    }))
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
    fn solo_resumes_after_a_merge_at_the_batch_boundary_and_rejects_a_moved_tip() {
        use keepdeck_git::graph::FIRST_PARENT_BATCH;
        use std::fmt::Write;

        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let run = |args: &[&str]| git(dir, args, b"");
        run(&["init", "-q", "-b", "main"]);
        let tree = run(&["mktree"]);
        let root = git(dir, &["commit-tree", &tree], b"root");
        let first = git(dir, &["commit-tree", &tree, "-p", &root], b"first parent");
        let side = git(dir, &["commit-tree", &tree, "-p", &root], b"side parent");
        let merge = git(
            dir,
            &["commit-tree", &tree, "-p", &first, "-p", &side],
            b"merge",
        );
        run(&["update-ref", "HEAD", &side]);
        let mut commits = String::new();
        for i in 1..FIRST_PARENT_BATCH {
            write!(
                commits,
                "commit refs/heads/solo\ncommitter Test <t@example.invalid> {} +0000\ndata 0\n",
                1700000000 + i
            )
            .unwrap();
            if i == 1 {
                writeln!(commits, "from {merge}").unwrap();
            }
            commits.push('\n');
        }
        git(dir, &["fast-import", "--quiet"], commits.as_bytes());
        let tip = run(&["rev-parse", "refs/heads/solo"]);
        let pin = Pin::default();
        pin.checkout.set(Checkout::open(dir).unwrap()).unwrap();
        let observe = || {
            snapshot::read(&pin, None, "scope".into(), true, None).unwrap();
            pin.prepared.lock().unwrap().clone().unwrap()
        };
        let tips = observe();
        let name = GitName::Text("refs/heads/solo".into());
        let request = |walk: &Walk, tips: &Tips, after: Option<&str>| {
            read(
                &pin,
                tips,
                &walk.shared,
                "scope".into(),
                Some(GitSearch::BranchSolo {
                    name: name.clone(),
                    oid: tip.clone(),
                    after: after.map(str::to_owned),
                }),
            )
        };
        let page = |walk: &Walk, tips: &Tips| request(walk, tips, None);
        let batch = |walk: &Walk, tips: &Tips| {
            let mut rows = Vec::new();
            loop {
                let page = page(walk, tips).unwrap();
                rows.extend(page.rows);
                if rows.len() >= FIRST_PARENT_BATCH || page.next.is_none() {
                    return (rows, page.next.is_some());
                }
            }
        };
        let walk = Walk::default();
        let (rows, more) = batch(&walk, &tips);
        assert!(rows.len() == FIRST_PARENT_BATCH && more);
        let last = rows.last().unwrap();
        assert_eq!(last.oid, merge);
        assert_eq!(last.parents, [first.clone(), side.clone()]);
        assert!(rows.iter().all(|row| row.oid != side));
        let end = page(&walk, &tips).unwrap();
        assert_eq!(
            end.rows.iter().map(|row| &row.oid).collect::<Vec<_>>(),
            [&first, &root]
        );
        assert!(end.next.is_none());
        assert_eq!(run(&["rev-parse", "HEAD"]), side);

        let remember = |tips: &Tips, end: &str, parent| {
            pin.solo
                .lock()
                .unwrap()
                .remember(tips, name.clone(), tip.clone(), end.into(), parent);
        };
        assert_eq!(
            request(&Walk::default(), &tips, Some(&merge)),
            Err(GitFailure::Stale)
        );
        remember(&tips, &merge, Some(first.clone()));
        let mut current = tips.clone();
        for tag in ["unrelated-1", "unrelated-2", "unrelated-3"] {
            run(&["tag", tag, &side]);
            let refreshed = observe();
            assert_ne!(refreshed.version, current.version);
            current = refreshed;
            let resumed = Walk::default();
            let confirmation = request(&resumed, &current, Some(&merge)).unwrap();
            assert_eq!(confirmation.version, current.version);
            assert!(confirmation.rows.is_empty() && confirmation.next.is_some());
            assert!(
                matches!(&*resumed.shared.slot.lock().unwrap(), Slot::BetweenBatches(parent) if parent == &first)
            );
            assert_eq!(pin.solo.lock().unwrap().pages.len(), 1);
            let continued = page(&resumed, &current).unwrap();
            assert_eq!(continued.rows, end.rows);
            assert!(continued.next.is_none());
        }
        remember(&current, &root, None);
        run(&["update-ref", "HEAD", &root]);
        let refreshed = observe();
        assert_ne!(refreshed.version, current.version);
        let eof = request(&Walk::default(), &refreshed, Some(&root)).unwrap();
        assert!(eof.rows.is_empty() && eof.next.is_none());

        let moved = Walk::default();
        assert!(page(&moved, &tips).unwrap().next.is_some());
        run(&["update-ref", "refs/heads/solo", &merge]);
        assert_eq!(page(&moved, &tips), Err(GitFailure::Stale));
        run(&["update-ref", "refs/heads/solo", &tip]);

        let linked = Walk::default();
        assert!(page(&linked, &tips).unwrap().next.is_some());
        run(&["update-ref", "refs/heads/alias-target", &tip]);
        run(&["symbolic-ref", "refs/heads/solo", "refs/heads/alias-target"]);
        assert_eq!(page(&linked, &tips), Err(GitFailure::Stale));
        run(&["update-ref", "--no-deref", "refs/heads/solo", &tip]);

        std::fs::write(dir.join(".git/shallow"), format!("{merge}\n")).unwrap();
        let shallow = Walk::default();
        let boundary = observe();
        assert_eq!(
            request(&Walk::default(), &boundary, Some(&merge)),
            Err(GitFailure::Stale)
        );
        let (rows, more) = batch(&shallow, &boundary);
        let last = rows.last().unwrap();
        assert_eq!(last.oid, merge);
        assert!(last.parents.is_empty() && !more);

        // A wide shallow file should not force another Git process at row
        // 512. The next page still ends at the recorded first-parent boundary.
        let unrelated = commits
            .replace("commit refs/heads/solo", "commit refs/heads/unrelated")
            .replace("committer Test", "committer Unrelated");
        git(dir, &["fast-import", "--quiet"], unrelated.as_bytes());
        let unrelated = run(&["rev-list", "refs/heads/unrelated", &format!("^{merge}")]);
        let mut boundaries: Vec<_> = unrelated.lines().chain([first.as_str(), &side]).collect();
        boundaries.sort_unstable();
        std::fs::write(
            dir.join(".git/shallow"),
            format!("{}\n", boundaries.join("\n")),
        )
        .unwrap();
        let wide = Walk::default();
        let tips = observe();
        let (rows, more) = batch(&wide, &tips);
        assert!(rows.len() == FIRST_PARENT_BATCH && more);
        assert!(matches!(
            *wide.shared.slot.lock().unwrap(),
            Slot::Live { .. }
        ));
        let end = page(&wide, &tips).unwrap();
        assert_eq!(end.rows.len(), 1);
        assert_eq!(end.rows[0].oid, first);
        assert!(end.rows[0].parents.is_empty() && end.next.is_none());
    }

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
