use super::{content, Pin};
use crate::domain::wire::{GitFailure, GitGraphPage, GitGraphRow, GitName, GitSearch};
use crate::domain::GRAPH_PAGE_SIZE;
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
use std::sync::{Arc, Mutex};
use uuid::Uuid;

pub(super) struct Tips {
    pub(super) version: String,
    starts: Vec<String>,
    boundary: Shallow,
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
    let tips = Tips {
        version: version.clone(),
        starts: starts(snapshot).map(str::to_owned).collect(),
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

fn consume(
    checkout: &Checkout,
    tips: &Tips,
    shared: &Shared,
    query: Option<GitSearch>,
) -> Result<keepdeck_git::graph::Page, GitFailure> {
    let slot = &shared.slot;
    let open = |filter: Option<&Filter>| -> Result<Cursor, GitFailure> {
        let cursor = Cursor::open(
            checkout.selected(),
            tips.starts.iter().map(String::as_str),
            filter,
        )
        .map_err(failure)?;
        // Release may have arrived during open, before we had a handle.
        slot.lock().unwrap().publish(&cursor)?;
        Ok(cursor)
    };
    let ready = slot.lock().unwrap().take()?;
    let (mut cursor, preloaded) = match ready {
        Some(cursor) => cursor,
        None => {
            let filter = match query {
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
            (open(filter.as_ref())?, false)
        }
    };
    let page = match cursor.next_page(GRAPH_PAGE_SIZE) {
        // A speculative log can exit after open. Only its first page may
        // restart from the pinned tips, before any rows have been published.
        Err(Error::Git(GitError::Command { .. })) if preloaded => {
            drop(cursor);
            verify(checkout, tips, &shared.cancelled)?;
            {
                let mut state = slot.lock().unwrap();
                if !matches!(*state, Slot::Live { .. }) {
                    return Err(GitFailure::Stale);
                }
                *state = Slot::Opening;
            }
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
    let result = consume(checkout, tips, shared, query);
    verify(checkout, tips, &shared.cancelled)?;
    let page = result?;
    Ok(GitGraphPage {
        scope,
        version: tips.version.clone(),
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
