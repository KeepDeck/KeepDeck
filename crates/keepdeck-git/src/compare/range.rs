//! Directional comparisons. A working tree is rebuilt in scratch space on
//! each read. Its object ID, not just file metadata, must match the preview.
use super::{diff_args, invalid, output, parse, Change, ReadError, Side, COPIES, MAX_BYTES};
use crate::{
    blob, checkout::Checkout, graph, head::is_commit_sha, index, snapshot, status::StatusKind,
    GitError,
};
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Stale,
    Unavailable,
    NoBase,
    MultipleBases,
    Unsupported,
    TooLarge,
}

impl From<GitError> for Error {
    fn from(_: GitError) -> Self {
        Self::Unavailable
    }
}

impl From<ReadError> for Error {
    fn from(error: ReadError) -> Self {
        match error {
            ReadError::TooLarge => Self::TooLarge,
            ReadError::Git(error) => error.into(),
        }
    }
}

impl From<index::Error> for Error {
    fn from(err: index::Error) -> Self {
        match err {
            index::Error::Changed => Self::Stale,
            index::Error::TooLarge => Self::TooLarge,
            index::Error::Unsupported | index::Error::Invalid => Self::Unsupported,
            _ => Self::Unavailable,
        }
    }
}

#[derive(Debug)]
pub enum Choice<'a> {
    Parent {
        commit: &'a str,
        parent: Option<&'a str>,
    },
    Direct {
        left: &'a str,
        right: &'a str,
    },
    MergeBase {
        left: &'a str,
        right: &'a str,
    },
    /// Two commits recorded earlier. No branch has to lead to them any more,
    /// so the caller answers for where the IDs came from.
    Recorded {
        base: &'a str,
        target: &'a str,
    },
    Working {
        left: &'a str,
        version: &'a str,
        untracked: bool,
    },
}

#[derive(Debug)]
struct Working {
    version: String,
    untracked: bool,
}

#[derive(Debug)]
pub struct Prepared {
    graph: String,
    /// Between two commits of the graph, the branch HEAD was on in that version.
    /// None when detached, and for the other choices.
    branch: Option<Box<[u8]>>,
    base: String,
    target: String,
    working: Option<Working>,
    detection: &'static str,
    entries: Vec<Change>,
}

fn current(
    checkout: &Checkout,
    graph: &str,
    cancel: &AtomicBool,
) -> Result<snapshot::Snapshot, Error> {
    if cancel.load(Ordering::Acquire) {
        return Err(Error::Stale);
    }
    let snapshot = snapshot::read_for_index(checkout).map_err(|_| Error::Unavailable)?;
    if snapshot.graph_version.as_deref() != Some(graph) || cancel.load(Ordering::Acquire) {
        return Err(Error::Stale);
    }
    Ok(snapshot)
}

/// Check a caller-supplied commit before exposing its contents outside a graph walk.
pub fn reachable(checkout: &Checkout, id: &str, cancel: &AtomicBool) -> Result<(), Error> {
    let dir = checkout.selected();
    if !is_commit_sha(id)
        || output(
            dir,
            &["rev-parse", "--verify", &format!("{id}^{{commit}}")],
            cancel,
        )? != format!("{id}\n").as_bytes()
    {
        return Err(Error::Unsupported);
    }
    let tips = output(
        dir,
        &[
            "for-each-ref",
            "--count=1",
            "--format=%(objectname)",
            &format!("--contains={id}"),
            "refs/heads",
            "refs/tags",
            "refs/remotes",
        ],
        cancel,
    )?;
    if tips.is_empty() {
        // Detached HEAD need not belong to a branch.
        output(dir, &["merge-base", "--is-ancestor", id, "HEAD"], cancel)?;
    }
    Ok(())
}

/// Whether the object store still has this commit, with or without a ref to it.
pub fn present(checkout: &Checkout, id: &str, cancel: &AtomicBool) -> Result<bool, Error> {
    if !is_commit_sha(id) {
        return Err(Error::Unsupported);
    }
    match output(checkout.selected(), &["cat-file", "-t", id], cancel) {
        Ok(kind) => Ok(kind == b"commit\n"),
        Err(ReadError::Git(GitError::Command {
            status: Some(_), ..
        })) => Ok(false),
        Err(error) => Err(error.into()),
    }
}

/// The one commit where two lines of history part.
pub fn common(
    checkout: &Checkout,
    left: &str,
    right: &str,
    cancel: &AtomicBool,
) -> Result<String, Error> {
    match graph::merge_base(checkout.selected(), left, right, cancel) {
        Ok(graph::MergeBase::Unique(id)) => Ok(id),
        Ok(graph::MergeBase::None) => Err(Error::NoBase),
        Ok(graph::MergeBase::Multiple) => Err(Error::MultipleBases),
        Err(_) => Err(Error::Unavailable),
    }
}

/// Establish ancestry between exact commits without consulting a moving ref.
pub fn descends(
    checkout: &Checkout,
    older: &str,
    newer: &str,
    cancel: &AtomicBool,
) -> Option<bool> {
    if !is_commit_sha(older) || !is_commit_sha(newer) {
        return None;
    }
    match graph::merge_base(checkout.selected(), older, newer, cancel).ok()? {
        graph::MergeBase::Unique(id) => Some(id == older),
        graph::MergeBase::Multiple => Some(false),
        graph::MergeBase::None => None,
    }
}

impl Working {
    fn with_tree<T>(
        &self,
        checkout: &Checkout,
        snapshot: &snapshot::Snapshot,
        expected: Option<&str>,
        cancel: &AtomicBool,
        read: impl FnOnce(&index::Edit<'_>, &str) -> Result<T, Error>,
    ) -> Result<T, Error> {
        if snapshot.version != self.version {
            return Err(Error::Stale);
        }
        if snapshot.status.submodules_unchecked {
            return Err(Error::Unsupported);
        }
        let mut paths = Vec::new();
        for entry in &snapshot.status.entries {
            match &entry.kind {
                StatusKind::Unmerged(_) => return Err(Error::Unsupported),
                StatusKind::Untracked if !self.untracked => continue,
                StatusKind::Untracked => (),
                _ if entry.unstaged == '.' => continue,
                StatusKind::RenameOrCopy { code: 'R', .. } if entry.unstaged == 'R' => {
                    // The destination is an intent-to-add. Stage the missing
                    // source as well, or the scratch tree would keep a copy.
                    paths.push(entry.orig_path.as_deref().ok_or(Error::Unsupported)?.to_vec());
                }
                _ if matches!(entry.unstaged, 'M' | 'D' | 'T' | 'A') => (),
                _ => return Err(Error::Unsupported),
            }
            paths.push(entry.path.to_vec());
        }
        index::validate_paths(&paths)?;
        let base = index::Base::read(checkout)?;
        let mut inputs = index::Inputs::capture(&base.layout, index::Action::Stage, &paths)?;
        let mut edit = index::Edit::new(&base, &mut inputs, false)?;
        if paths.is_empty() {
            edit.standalone()?;
        } else {
            edit.build(index::Action::Stage, &paths, None)?;
        }
        let tree = index::parse_oid(edit.git(&["write-tree"], &[], 65)?)?;
        if expected.is_some_and(|id| id != tree) || cancel.load(Ordering::Acquire) {
            return Err(Error::Stale);
        }
        let result = read(&edit, &tree)?;
        base.verify(checkout)?;
        inputs.verify(&base.layout, &paths)?;
        if cancel.load(Ordering::Acquire) {
            return Err(Error::Stale);
        }
        Ok(result)
    }
}

pub fn prepare(
    checkout: &Checkout,
    graph: &str,
    choice: Choice<'_>,
    cancel: &AtomicBool,
) -> Result<Prepared, Error> {
    let dir = checkout.selected();
    let mut working = None;
    let mut branch = None;
    let (base, target, detection, entries) = match choice {
        Choice::Parent { commit, parent } => {
            let (base, detection, entries) = super::parent_diff(dir, commit, parent, cancel)?;
            (base, commit.into(), detection, entries)
        }
        Choice::Direct { left, right } | Choice::MergeBase { left, right } => {
            branch = current(checkout, graph, cancel)?.status.branch;
            reachable(checkout, left, cancel)?;
            reachable(checkout, right, cancel)?;
            let base = if matches!(choice, Choice::MergeBase { .. }) {
                common(checkout, left, right, cancel)?
            } else {
                left.into()
            };
            let bytes = super::raw(dir, &base, right, COPIES, cancel)?;
            (
                base,
                right.into(),
                COPIES,
                parse(&bytes, right.len(), cancel)?,
            )
        }
        Choice::Recorded { base, target } => {
            let bytes = super::raw(dir, base, target, COPIES, cancel)?;
            let entries = parse(&bytes, target.len(), cancel)?;
            (base.into(), target.into(), COPIES, entries)
        }
        Choice::Working {
            left,
            version,
            untracked,
        } => {
            let snapshot = current(checkout, graph, cancel)?;
            reachable(checkout, left, cancel)?;
            let wip = Working {
                version: version.into(),
                untracked,
            };
            let (target, entries) =
                wip.with_tree(checkout, &snapshot, None, cancel, |edit, tree| {
                    let raw = edit.git(&diff_args(left, tree, COPIES, false), &[], MAX_BYTES)?;
                    Ok((tree.to_owned(), parse(&raw, left.len(), cancel)?))
                })?;
            working = Some(wip);
            (left.into(), target, COPIES, entries)
        }
    };
    Ok(Prepared {
        graph: graph.into(),
        branch,
        base,
        target,
        working,
        detection,
        entries,
    })
}

impl Prepared {
    pub fn branch(&self) -> Option<&[u8]> {
        self.branch.as_deref()
    }
    pub fn base(&self) -> &str {
        &self.base
    }
    pub fn target(&self) -> &str {
        &self.target
    }
    pub fn entries(&self) -> &[Change] {
        &self.entries
    }

    /// A deleted path has no after blob to read. Its absence still belongs
    /// to the exact working tree that supplied the comparison.
    pub fn verify_deletion(&self, checkout: &Checkout, cancel: &AtomicBool) -> Result<(), Error> {
        if let Some(wip) = &self.working {
            let snapshot = current(checkout, &self.graph, cancel)?;
            wip.with_tree(checkout, &snapshot, Some(&self.target), cancel, |_, _| Ok(()))?;
        }
        Ok(())
    }

    pub fn after(
        &self,
        checkout: &Checkout,
        side: &Side,
        cancel: &AtomicBool,
    ) -> Result<blob::Body, Error> {
        let Some(wip) = &self.working else {
            return Ok(blob::read_oid(
                checkout.selected(),
                &side.oid,
                side.mode,
                cancel,
            )?);
        };
        let snapshot = current(checkout, &self.graph, cancel)?;
        wip.with_tree(
            checkout,
            &snapshot,
            Some(&self.target),
            cancel,
            |edit, _| {
                Ok(blob::read_with(&side.oid, side.mode, |arg, limit| {
                    edit.git(&["cat-file", arg, &side.oid], &[], limit)
                        .map_err(|_| invalid())
                })?)
            },
        )
    }

    /// Return all bytes or fail. No export path ever crosses the Git command line.
    pub fn patch(&self, checkout: &Checkout, cancel: &AtomicBool) -> Result<Vec<u8>, Error> {
        let snapshot = current(checkout, &self.graph, cancel)?;
        let args = diff_args(&self.base, &self.target, self.detection, true);
        let bytes = if let Some(wip) = &self.working {
            wip.with_tree(
                checkout,
                &snapshot,
                Some(&self.target),
                cancel,
                |edit, _| Ok(edit.git(&args, &[], MAX_BYTES)?),
            )?
        } else {
            reachable(checkout, &self.target, cancel)?;
            output(checkout.selected(), &args, cancel)?
        };
        if bytes.is_empty() {
            return Err(Error::Unsupported);
        }
        let latest = current(checkout, &self.graph, cancel)?;
        if self
            .working
            .as_ref()
            .is_some_and(|w| w.version != latest.version)
        {
            return Err(Error::Stale);
        }
        Ok(bytes)
    }
}

/// Publish a complete patch to a user-selected new file only.
pub fn save_patch(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let parent = path.parent().ok_or(std::io::ErrorKind::InvalidInput)?;
    let mut file = tempfile::NamedTempFile::new_in(parent)?;
    file.write_all(bytes)?;
    file.as_file().sync_all()?;
    file.persist_noclobber(path)?;
    Ok(())
}
