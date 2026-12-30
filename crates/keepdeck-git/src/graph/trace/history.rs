//! Keep only full OIDs between reads. Git must follow renames from
//! the original commit, so --skip or starting at the last row is unsafe.
use super::{
    is_commit_sha, log, record, run, tree, Error, Layout, Page, MAX_BYTES, PAGE, PAGE_BYTES,
};
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::sync::atomic::{AtomicBool, Ordering};

pub struct History {
    repo: Layout,
    commit: String,
    path: Vec<u8>,
    // Fixed-width hexadecimal IDs separated and terminated by NUL.
    ids: Box<str>,
    complete: bool,
}

impl History {
    pub fn open(repo: &Layout, oid: &str, path: &[u8], stop: &AtomicBool) -> Result<Self, Error> {
        let commit = tree::file_commit(&repo.root, oid, path, stop)?;
        Ok(Self {
            repo: repo.clone(),
            commit,
            path: path.to_owned(),
            ids: Box::default(),
            complete: false,
        })
    }

    pub fn matches(&self, repo: &Layout, oid: &str, path: &[u8]) -> bool {
        &self.repo == repo && self.commit == oid && self.path == path
    }

    fn follow(&self, count: usize, ids_only: bool, stop: &AtomicBool) -> Result<Vec<u8>, Error> {
        let limit = format!("--max-count={count}");
        let mut args = log();
        if ids_only {
            args.retain(|arg| !arg.as_bytes().starts_with(b"--format="));
            args.push("--format=%H".as_ref());
        }
        args.extend([
            OsStr::new("--follow"),
            OsStr::new("--find-renames"),
            limit.as_ref(),
            self.commit.as_ref(),
            "--".as_ref(),
            OsStr::from_bytes(&self.path),
        ]);
        run(&self.repo, &args, stop)
    }

    pub fn page(&mut self, offset: u32, stop: &AtomicBool) -> Result<Page, Error> {
        let stride = self.commit.len() + 1;
        // Reserve one ID to distinguish exact EOF from the size boundary.
        self.read(offset as usize, MAX_BYTES / stride - 1, stop)
    }

    fn read(&mut self, offset: usize, max: usize, stop: &AtomicBool) -> Result<Page, Error> {
        if stop.load(Ordering::Acquire) {
            return Err(Error::Cancelled);
        }
        if offset >= max {
            return Err(Error::Limit);
        }
        let width = self.commit.len();
        let stride = width + 1;
        let known = self.ids.len() / stride;
        if offset == 0 && max > PAGE && known == 0 && !self.complete {
            // Keep the first view a single, short log. Save its lookahead
            // too, so expansion must agree with every row already seen.
            match self.follow(PAGE + 1, false, stop) {
                Ok(bytes) => {
                    let (page, ids) = decode(&bytes, width, PAGE, false)?;
                    self.complete = ids.len() <= PAGE * stride;
                    self.ids = ids.into_boxed_str();
                    return Ok(page);
                }
                // Retry using smaller batches of metadata, never a partial record.
                Err(Error::Limit) => (),
                Err(e) => return Err(e),
            }
        }

        let end = (offset + PAGE).min(max);
        if !self.complete && known <= end {
            // Doubling bounds the total rename walk across forward pages.
            let count = (known.saturating_sub(1) * 2).max(end).min(max) + 1;
            let ids = self.follow(count, true, stop)?;
            if ids.len() > count * stride || ids.len() % stride != 0 {
                return Err(Error::InvalidRecord);
            }
            let ids = String::from_utf8(ids).map_err(|_| Error::InvalidRecord)?;
            if !ids.starts_with(self.ids.as_ref()) {
                return Err(Error::Incomplete);
            }
            for row in ids.as_bytes()[self.ids.len()..].chunks_exact(stride) {
                let oid = std::str::from_utf8(&row[..width]).map_err(|_| Error::InvalidRecord)?;
                if row[width] != 0 || !is_commit_sha(oid) {
                    return Err(Error::InvalidRecord);
                }
            }
            self.complete = ids.len() < count * stride;
            self.ids = ids.into_boxed_str();
        }

        let known = self.ids.len() / stride;
        let start = offset.min(known);
        let mut end = (end + 1).min(known).min(max);
        if start == end {
            return Ok(Page::default());
        }
        loop {
            let ids = &self.ids[start * stride..end * stride];
            let mut args = log();
            args.push("--no-walk=unsorted".as_ref());
            args.extend(ids.split_terminator('\0').map(OsStr::new));
            args.push("--".as_ref());
            let bytes = match run(&self.repo, &args, stop) {
                // Very long subjects can overflow the command even when
                // the displayed fields fit. Only consume successful batches.
                Err(Error::Limit) if end > start + 1 => {
                    end = start + (end - start).div_ceil(2);
                    continue;
                }
                other => other?,
            };
            // If the batch shrank, reserve the last complete row for
            // lookahead. A single row with no room for a second hits
            // the command limit, even if the ID list has more entries.
            let more = end < known;
            let count = if more && end < max && end > start + 1 {
                end - start - 1
            } else {
                PAGE
            };
            let (page, returned) = decode(&bytes, width, count, more)?;
            if returned != ids {
                return Err(Error::Incomplete);
            }
            return Ok(page);
        }
    }
}

// Verify all IDs in order, but retain display fields only up to the
// page budget. A row outside that budget is proof of a continuation.
fn decode(
    mut bytes: &[u8],
    width: usize,
    count: usize,
    more: bool,
) -> Result<(Page, String), Error> {
    let mut page = Page::default();
    let mut ids = String::new();
    let mut remaining = PAGE_BYTES;
    while let Some(row) = record::read(&mut bytes, width)? {
        if ids.len() >= (PAGE + 1) * (width + 1) {
            return Err(Error::InvalidRecord);
        }
        ids.push_str(&row.commit.sha);
        ids.push('\0');
        let size = row.bytes();
        if page.has_more || page.rows.len() == count || size > remaining {
            page.has_more = true;
        } else {
            remaining -= size;
            page.rows.push(row);
        }
    }
    page.limited = more && !page.has_more;
    Ok((page, ids))
}

#[test]
fn history_budget_marks_only_an_actual_extra_commit_as_limited() {
    use crate::{layout, support::git};

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    git(root, &["init", "-qb", "main"], b"");
    for n in ["one", "two", "three"] {
        std::fs::write(root.join("file"), n).unwrap();
        git(root, &["add", "file"], b"");
        git(root, &["commit", "-qm", n], b"");
    }
    let repo = layout::discover(root).unwrap();
    let stop = AtomicBool::new(false);
    for (revision, limited) in [("HEAD^", false), ("HEAD", true)] {
        let oid = git(root, &["rev-parse", revision], b"");
        let mut history = History::open(&repo, &oid, b"file", &stop).unwrap();
        let page = history.read(0, 2, &stop).unwrap();
        assert_eq!(page.rows.len(), 2);
        assert_eq!(page.limited, limited);
        assert!(!page.has_more);
    }
}
