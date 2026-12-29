use crate::domain::wire::{GitFailure, GitTreeEntry, GitTreeKind};
use keepdeck_git::checkout::Checkout;
use keepdeck_git::tree::{self, Kind, Listing};
use std::iter::Peekable;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

const PAGE_ROWS: usize = 128;
const PAGE_BYTES: usize = 512 * 1024;

#[derive(Debug)]
pub(super) struct Page {
    pub(super) commit: String,
    pub(super) tree: String,
    pub(super) entries: Vec<GitTreeEntry>,
    pub(super) has_more: bool,
}

#[derive(Default)]
pub(super) struct Walk(Arc<Shared>);

#[derive(Default)]
struct Shared {
    cancelled: AtomicBool,
    slot: Mutex<Slot>,
}

#[derive(Default)]
enum Slot {
    #[default]
    Fresh,
    Open(Box<Cursor>),
    Closed,
}

struct Cursor {
    root: PathBuf,
    requested: String,
    path: Vec<u8>,
    commit: String,
    tree: String,
    entries: Peekable<Listing>,
}

pub(super) struct Reader(Arc<Shared>);

impl Walk {
    pub(super) fn reader(&self) -> Reader {
        Reader(self.0.clone())
    }
}

impl Drop for Walk {
    fn drop(&mut self) {
        // Only workers touch the slot. Revocation never waits for Git.
        self.0.cancelled.store(true, Ordering::Release);
    }
}

impl Reader {
    fn active(&self) -> Result<(), GitFailure> {
        if self.0.cancelled.load(Ordering::Acquire) {
            return Err(GitFailure::Stale);
        }
        Ok(())
    }

    pub(super) fn read(
        self,
        checkout: &Checkout,
        commit: &str,
        path: &[u8],
    ) -> Result<Page, GitFailure> {
        self.active()?;
        let root = checkout.selected();
        if root != checkout.layout().root {
            return Err(GitFailure::NotCheckout);
        }
        let mut slot = self.0.slot.try_lock().map_err(|_| GitFailure::Stale)?;
        match &*slot {
            Slot::Fresh => (),
            Slot::Open(c) if c.root == root && c.requested == commit && c.path == path => (),
            _ => return Err(GitFailure::Stale),
        }
        checkout.verify().map_err(|_| GitFailure::Changed)?;
        let result = slot
            .cursor(root, commit, path, &self.0.cancelled)
            .and_then(|cursor| cursor.page(&self));
        if !matches!(&result, Ok(page) if page.has_more) {
            *slot = Slot::Closed;
        }
        self.active()?;
        checkout.verify().map_err(|_| GitFailure::Changed)?;
        self.active()?;
        result
    }
}

impl Slot {
    fn cursor(
        &mut self,
        root: &Path,
        commit: &str,
        path: &[u8],
        cancelled: &AtomicBool,
    ) -> Result<&mut Cursor, GitFailure> {
        if matches!(self, Slot::Fresh) {
            let listing =
                tree::open(root, commit, path, cancelled).map_err(|_| GitFailure::Unavailable)?;
            *self = Slot::Open(Box::new(Cursor {
                root: root.into(),
                requested: commit.into(),
                path: path.into(),
                commit: listing.commit.clone(),
                tree: listing.tree.clone(),
                entries: listing.peekable(),
            }));
        }
        match self {
            Slot::Open(cursor) => Ok(cursor),
            _ => Err(GitFailure::Stale),
        }
    }
}

impl Cursor {
    fn page(&mut self, reader: &Reader) -> Result<Page, GitFailure> {
        let mut entries = Vec::new();
        // Leave room for the page envelope. A byte of path costs at most
        // six bytes escaped in JSON, or four as a raw decimal array item.
        let mut remaining = PAGE_BYTES - 1024;
        while entries.len() < PAGE_ROWS {
            reader.active()?;
            let Some(next) = self.entries.peek() else {
                break;
            };
            let entry = next.as_ref().map_err(|_| GitFailure::Unavailable)?;
            let len = self.path.len() + usize::from(!self.path.is_empty()) + entry.name.len();
            let cost = len * 6 + entry.oid.len() + 128;
            if cost > remaining {
                if entries.is_empty() {
                    return Err(GitFailure::Unavailable);
                }
                break;
            }
            remaining -= cost;
            let entry = self
                .entries
                .next()
                .expect("peeked entry")
                .map_err(|_| GitFailure::Unavailable)?;
            let mut path = Vec::with_capacity(len);
            if !self.path.is_empty() {
                path.extend_from_slice(&self.path);
                path.push(b'/');
            }
            path.extend_from_slice(&entry.name);
            entries.push(GitTreeEntry {
                path: path.into(),
                mode: entry.mode,
                kind: match entry.kind {
                    Kind::Blob => GitTreeKind::Blob,
                    Kind::Tree => GitTreeKind::Tree,
                    Kind::Commit => GitTreeKind::Commit,
                },
                oid: entry.oid,
                size: entry.size,
            });
        }
        Ok(Page {
            commit: self.commit.clone(),
            tree: self.tree.clone(),
            entries,
            has_more: self.entries.peek().is_some(),
        })
    }
}

#[cfg(test)]
mod tests;
