//! A single walk from fixed object IDs. The caller owns checkout access,
//! invalidation and idle expiry. No revision expressions cross this boundary.

mod record;
mod stream;
mod summary;
#[cfg(test)]
mod tests;
mod text;
#[cfg(unix)]
pub mod trace;

#[cfg(unix)]
use crate::snapshot::Shallow;
use crate::{cmd, guard, head::is_commit_sha, Commit, GitError};
use std::collections::{HashSet, VecDeque};
use std::ffi::OsString;
use std::path::Path;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Instant;
#[cfg(unix)]
pub(crate) use summary::{all_reachable, counts, merge_base};
pub use summary::{branch_summary, contains_commit, BranchSummary, MergeBase};

pub const MAX_ROWS: usize = 256;
pub const FIRST_PARENT_BATCH: usize = 512;
const PAGE_BYTES: usize = 512 * 1024;
const START_BYTES: usize = 16 * 1024 * 1024;
const QUEUE: usize = 8;
const FORMAT: &str = "--format=%H%x00%P%x00%an%x00%at%x00%s";
const METADATA_FORMAT: &str = "--format=%H%x00%x00%an%x00%at%x00%s";
const ARGS: &[&str] = &[
    "--literal-pathspecs",
    "log",
    "--topo-order",
    "-z",
    "--no-decorate",
    "--no-notes",
    "--no-color",
    "--no-show-signature",
    "--no-patch",
    "--no-ext-diff",
    "--no-textconv",
    // i18n.logOutputEncoding can introduce NULs inside fields.
    "--encoding=UTF-8",
    FORMAT,
];

/// Select rows without changing the walk's starting points or parent IDs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Filter {
    /// Literal author, email or message match, or a commit ID prefix.
    Text(String),
    /// Git's case-insensitive literal search over the full message.
    Message(String),
    /// The author header includes the email address.
    Author(String),
    /// A hexadecimal prefix, including a complete object ID.
    Sha(String),
    /// Resolve a pinned starting point, peeling tags to their commit.
    Tip(String),
    /// Literal file or directory relative to the selected directory.
    Path(Vec<u8>),
}

enum Selection {
    Sha(String),
    Text(text::Query),
}

// Keep revision input on stdin. Combined text and SHA matches are selected
// from a single walk, including when a full query happens to name a tip.
fn arguments(
    filter: Option<&Filter>,
    width: usize,
) -> Result<(Vec<OsString>, Option<Selection>), Error> {
    let mut args: Vec<_> = ARGS
        .iter()
        .map(|&arg| {
            if arg == FORMAT && matches!(filter, Some(Filter::Text(_))) {
                format!("{FORMAT}%x00%an%x00%ae%x00%B").into()
            } else {
                OsString::from(arg)
            }
        })
        .collect();
    let mut selection = None;
    match filter {
        None | Some(Filter::Tip(_)) => (),
        Some(Filter::Text(text) | Filter::Message(text) | Filter::Author(text)) => {
            if text.len() > 4096 {
                return Err(Error::Limit);
            }
            if text.is_empty() || text.contains(['\0', '\n', '\r']) {
                return Err(Error::InvalidRecord);
            }
            if matches!(filter, Some(Filter::Text(_))) {
                args.push("--no-mailmap".into());
                selection = Some(Selection::Text(text::Query::new(text, width)?));
            } else {
                let flag = if matches!(filter, Some(Filter::Message(_))) {
                    "--grep"
                } else {
                    // %an displays the recorded name even when log.mailmap is on.
                    args.push("--no-mailmap".into());
                    "--author"
                };
                args.extend(["-F".into(), "-i".into(), format!("{flag}={text}").into()]);
            }
        }
        Some(Filter::Sha(sha)) => {
            if sha.is_empty() || sha.len() > width || !sha.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err(Error::InvalidRecord);
            }
            selection = Some(Selection::Sha(sha.to_ascii_lowercase()));
        }
        Some(Filter::Path(path)) => {
            if path.len() > 16 * 1024 {
                return Err(Error::Limit);
            }
            if path.contains(&0)
                || path
                    .split(|b| *b == b'/')
                    .any(|p| matches!(p, b"" | b"." | b".."))
            {
                return Err(Error::InvalidRecord);
            }
            // --parents would rewrite %P to other matches. Keep the actual
            // parents, including on merges that touch just one side.
            args.extend(
                [
                    "--full-history",
                    "--no-follow",
                    "--no-renames",
                    "--stdin",
                    "--",
                ]
                .map(OsString::from),
            );
            #[cfg(unix)]
            {
                use std::os::unix::ffi::OsStrExt;
                args.push(std::ffi::OsStr::from_bytes(path).into());
            }
            #[cfg(not(unix))]
            args.push(
                std::str::from_utf8(path)
                    .map_err(|_| Error::InvalidRecord)?
                    .into(),
            );
            return Ok((args, None));
        }
    }
    args.push("--stdin".into());
    Ok((args, selection))
}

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
    pub fn open<'a>(
        repo: &Path,
        starts: impl IntoIterator<Item = &'a str>,
        filter: Option<&Filter>,
    ) -> Result<Self, Error> {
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
        let (mut args, selection) = arguments(filter, width.unwrap_or(64))?;
        // Only a pinned tip is already known to be reachable. For an exact
        // SHA keep the output filter too: a tag's own ID is not a commit ID.
        let tip = match filter {
            Some(Filter::Tip(oid)) if seen.contains(oid.as_str()) => Some(oid),
            Some(Filter::Tip(_)) => return Err(Error::InvalidRecord),
            _ => match &selection {
                Some(Selection::Sha(oid)) if seen.contains(oid.as_str()) => Some(oid),
                _ => None,
            },
        };
        if let Some(oid) = tip {
            input.clear();
            input.extend_from_slice(oid.as_bytes());
            input.push(b'\n');
            args.push("--no-walk=unsorted".into());
        }
        let Some(width) = width else {
            let shared = Arc::new(Shared::default());
            shared.state.lock().unwrap().end = Some(Ok(()));
            return Ok(Self { shared });
        };
        Self::start(repo, args, input, width, selection)
    }

    /// Read only metadata for previously observed commits, in their supplied
    /// order. The caller verifies the boundary and supplies the saved parents.
    pub fn ordered_metadata<'a>(
        repo: &Path,
        ids: impl IntoIterator<Item = &'a str>,
    ) -> Result<Self, Error> {
        let mut input = Vec::new();
        let mut width = None;
        for (index, oid) in ids.into_iter().enumerate() {
            if index >= MAX_ROWS
                || !is_commit_sha(oid)
                || oid.len() != *width.get_or_insert(oid.len())
            {
                return Err(Error::InvalidRecord);
            }
            input.extend_from_slice(oid.as_bytes());
            input.push(b'\n');
        }
        let width = width.ok_or(Error::InvalidRecord)?;
        // The archived page already owns its topology. Bypass the repository
        // shallow file so this exact-object read stays bounded by the page.
        let args = ["--shallow-file", ""]
            .into_iter()
            .chain(
                ARGS.iter()
                    .copied()
                    .filter(|&arg| arg != "--topo-order" && arg != FORMAT),
            )
            .chain([
                "--no-walk=unsorted",
                "--no-mailmap",
                "--stdin",
                METADATA_FORMAT,
            ])
            .map(OsString::from)
            .collect();
        Self::start(repo, args, input, width, None)
    }

    /// Walk commits reachable from `to` except those reachable from `from`.
    /// Only complete, same-format object IDs can become revision input.
    pub fn range(repo: &Path, to: &str, from: Option<&str>) -> Result<Self, Error> {
        let Some(from) = from else {
            return Self::open(repo, [to], None);
        };
        Self::range_with_text(repo, to, from, None)
    }

    /// Walk one bounded block of the first-parent chain, retaining the
    /// complete parent list in each row. Resume at the last row's first parent.
    #[cfg(unix)]
    pub fn first_parent(repo: &Path, tip: &str, shallow: Shallow) -> Result<Self, Error> {
        if !is_commit_sha(tip) {
            return Err(Error::InvalidRecord);
        }
        // Git rereads the shallow file for each block. Allow at least as
        // many commits as shallow entries, using the accepted file's size
        // and the OID width. The queue and page limits still apply.
        let boundaries = shallow.file_len().div_ceil((tip.len() + 1) as u64);
        let batch =
            i32::try_from(boundaries.max(FIRST_PARENT_BATCH as u64)).map_err(|_| Error::Limit)?;
        let args = ARGS
            .iter()
            .copied()
            .filter(|&arg| arg != "--topo-order")
            .map(OsString::from)
            .chain([
                OsString::from("--first-parent"),
                format!("--max-count={batch}").into(),
                OsString::from("--stdin"),
            ])
            .collect();
        Self::start(repo, args, format!("{tip}\n").into_bytes(), tip.len(), None)
    }

    /// Apply the regular text matcher to the fixed walk. Even a query
    /// naming an exact tip cannot change the positive or negative revision.
    pub fn range_with_text(
        repo: &Path,
        to: &str,
        from: &str,
        text: Option<String>,
    ) -> Result<Self, Error> {
        summary::check_pair(from, to)?;
        let (args, selection) = arguments(text.map(Filter::Text).as_ref(), to.len())?;
        let input = format!("{to}\n^{from}\n").into_bytes();
        Self::start(repo, args, input, to.len(), selection)
    }

    fn start(
        repo: &Path,
        args: Vec<OsString>,
        input: Vec<u8>,
        width: usize,
        selection: Option<Selection>,
    ) -> Result<Self, Error> {
        let (command, args) = guard::command_os(repo, args.iter().map(OsString::as_os_str));
        stream::start(command, args, input, width, selection)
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
