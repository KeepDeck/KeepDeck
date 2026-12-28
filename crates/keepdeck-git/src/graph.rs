//! A single walk from fixed object IDs. The caller owns checkout access,
//! invalidation and idle expiry. No revision expressions cross this boundary.

mod record;
mod stream;
#[cfg(test)]
mod tests;

use crate::{cmd, head::is_commit_sha, Commit, GitError};
use std::collections::{HashSet, VecDeque};
use std::path::Path;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Instant;

pub const MAX_ROWS: usize = 256;
const PAGE_BYTES: usize = 512 * 1024;
const START_BYTES: usize = 16 * 1024 * 1024;
const QUEUE: usize = 8;
const ARGS: &[&str] = &[
    "--no-optional-locks",
    "--no-replace-objects",
    "log",
    "--topo-order",
    "-z",
    "--no-decorate",
    "--no-notes",
    "--no-color",
    "--no-show-signature",
    "--no-patch",
    // i18n.logOutputEncoding can introduce NULs inside fields.
    "--encoding=UTF-8",
    "--format=%H%x00%P%x00%an%x00%at%x00%s",
    "--stdin",
];

#[derive(Debug)]
pub enum Error {
    Cancelled,
    Incomplete,
    InvalidRecord,
    Limit,
    Git(GitError),
}

impl From<GitError> for Error {
    fn from(error: GitError) -> Self {
        Self::Git(error)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub commit: Commit,
    pub parents: Vec<String>,
    pub author_truncated: bool,
    pub subject_truncated: bool,
}

#[derive(Debug)]
pub struct Page {
    pub rows: Vec<Row>,
    pub has_more: bool,
}

#[derive(Default)]
struct State {
    rows: VecDeque<Row>,
    cancelled: bool,
    // Closing stdout alone says nothing about the exit status.
    output: Option<Result<(), Error>>,
    end: Option<Result<(), Error>>,
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    changed: Condvar,
}

/// Can be retained by the caller while another thread owns the cursor.
#[derive(Clone)]
pub struct Cancel(Arc<Shared>);

impl Cancel {
    /// Wake both sides of the queue and the process owner. Does not wait
    /// for the Git process or either pipe.
    pub fn cancel(&self) {
        let mut state = self.0.state.lock().unwrap();
        state.cancelled = true;
        state.rows.clear();
        self.0.changed.notify_all();
    }
}

pub struct Cursor {
    shared: Arc<Shared>,
}

impl Cursor {
    /// Supply full OIDs from the selected checkout's refs and HEAD.
    /// Empty input must bypass Git, as log would default to HEAD.
    pub fn open<'a>(repo: &Path, starts: impl IntoIterator<Item = &'a str>) -> Result<Self, Error> {
        let mut seen = HashSet::new();
        let mut input = Vec::new();
        let mut width = None;
        for oid in starts {
            if !is_commit_sha(oid) || oid.len() != *width.get_or_insert(oid.len()) {
                return Err(Error::InvalidRecord);
            }
            if seen.insert(oid) {
                if input.len() + oid.len() + 1 > START_BYTES {
                    return Err(Error::Limit);
                }
                input.extend_from_slice(oid.as_bytes());
                input.push(b'\n');
            }
        }
        let Some(width) = width else {
            let shared = Arc::new(Shared::default());
            shared.state.lock().unwrap().end = Some(Ok(()));
            return Ok(Self { shared });
        };
        let (command, args) = cmd::git_command(repo, ARGS);
        stream::start(command, args, input, width)
    }

    pub fn cancel_handle(&self) -> Cancel {
        Cancel(self.shared.clone())
    }

    /// Blocks for up to GIT_TIMEOUT. A page may be shorter than the
    /// requested limit at the byte bound. Discard the cursor on any error.
    pub fn next_page(&mut self, limit: usize) -> Result<Page, Error> {
        self.page(limit, cmd::GIT_TIMEOUT)
    }

    fn page(&mut self, limit: usize, timeout: std::time::Duration) -> Result<Page, Error> {
        let result = self.read_page(limit, timeout);
        if result.is_err() {
            self.cancel_handle().cancel();
        }
        result
    }

    fn read_page(&self, limit: usize, timeout: std::time::Duration) -> Result<Page, Error> {
        if !(1..=MAX_ROWS).contains(&limit) {
            return Err(Error::Limit);
        }
        let started = Instant::now();
        let mut rows = Vec::with_capacity(limit);
        let mut bytes = 0;
        let mut state = self.shared.state.lock().unwrap();
        loop {
            if state.cancelled {
                return Err(Error::Cancelled);
            }
            if matches!(state.end, Some(Err(_))) {
                return Err(state.end.take().unwrap().unwrap_err());
            }
            let left = timeout.saturating_sub(started.elapsed());
            if left.is_zero() {
                return Err(stream::timeout(
                    ARGS.iter().map(|s| s.to_string()).collect(),
                    started,
                ));
            }
            // Leave the lookahead in the queue, including at a byte boundary.
            if let Some(next) = state.rows.front() {
                bytes += next.bytes();
                if rows.len() == limit || bytes > PAGE_BYTES {
                    return Ok(Page {
                        rows,
                        has_more: true,
                    });
                }
                rows.push(state.rows.pop_front().unwrap());
                self.shared.changed.notify_all();
            } else if state.end.is_some() {
                return Ok(Page {
                    rows,
                    has_more: false,
                });
            } else {
                state = self.shared.changed.wait_timeout(state, left).unwrap().0;
            }
        }
    }
}

impl Drop for Cursor {
    fn drop(&mut self) {
        self.cancel_handle().cancel();
    }
}
