//! One exact set of index edits. Preview uses a private object store. Apply
//! rebuilds the edits under Git's locks and publishes only the same result.
//! No lock or subprocess while waiting for confirmation.

mod archive;
pub mod discard;
mod edit;
mod evidence;
mod extract;
mod inputs;
mod lock;
mod partial;
pub mod reset;
pub mod stash;

pub(crate) use evidence::state_digest;
pub use evidence::{evidence, evidence_at, Evidence};
pub use extract::Copies;
pub use partial::Partial;

use crate::{
    checkout::Checkout,
    cmd,
    guard::{command, Frozen},
    layout::Layout,
    operation, repo,
    snapshot::SnapshotError,
    status::Stage,
    GitError,
};
use std::collections::HashSet;
use std::io;

pub(crate) use edit::{parse_oid, write_tree, Edit};
pub(crate) use inputs::Inputs;
pub(crate) use lock::{FileLock, Head};
use Error::{Changed, Invalid, TooLarge, Unavailable, Unsupported};

/// One bounded stdin batch. Never offer a successful prefix of a selection.
pub const MAX_PATHS: usize = 4096;
const NAME_BYTES: usize = 1024 * 1024;
// A large checkout's index can be much larger than its working delta.
// Bound scratch disk, Git output and the time spent copying under index.lock.
pub(crate) const INDEX_BYTES: usize = 64 * 1024 * 1024;
const WORK_BYTES: usize = 16 * 1024 * 1024;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Action {
    Stage,
    Unstage,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    Changed,
    Unavailable,
    Invalid,
    Busy,
    TooLarge,
    Unsupported,
    /// Recording failed before the index was replaced.
    Recording,
    /// The rename succeeded but the directory sync failed.
    Uncertain,
}

impl From<SnapshotError> for Error {
    fn from(error: SnapshotError) -> Self {
        match error {
            SnapshotError::Changed => Changed,
            SnapshotError::Unavailable | SnapshotError::ExternalFilter => Unavailable,
        }
    }
}

impl From<io::Error> for Error {
    fn from(_: io::Error) -> Self {
        Unavailable
    }
}

impl From<GitError> for Error {
    fn from(_: GitError) -> Self {
        Unavailable
    }
}

#[derive(Debug, Eq, PartialEq)]
pub struct Change {
    pub path: Vec<u8>,
    pub before: Option<Stage>,
    pub after: Option<Stage>,
}

#[derive(Debug, Eq, PartialEq)]
pub(crate) struct Base {
    pub(crate) layout: Layout,
    pub(crate) branch: Option<Box<[u8]>>,
    pub(crate) oid: Option<String>,
    pub(crate) operation: operation::Operation,
}

impl Base {
    pub(crate) fn read(checkout: &Checkout) -> Result<Self, Error> {
        checkout.verify().map_err(|_| Changed)?;
        let root = checkout.selected();
        Ok(Self {
            layout: checkout.layout().clone(),
            branch: repo::current_branch_bytes(root)?,
            oid: repo::head_commit(root)?,
            operation: operation::read_inside_verification(checkout)?,
        })
    }

    pub(crate) fn verify(&self, checkout: &Checkout) -> Result<(), Error> {
        if Self::read(checkout)? != *self {
            return Err(Changed);
        }
        Ok(())
    }
}

#[derive(Debug)]
pub struct Candidate {
    base: Base,
    config: [u8; 32],
    action: Action,
    inputs: Inputs,
    changes: Vec<Change>,
    partial: Option<Partial>,
}

/// Checkout-relative byte names in the caller's order. A staged rename
/// needs both its old and new names for Unstage. Never infer extra paths.
pub fn prepare(checkout: &Checkout, action: Action, paths: &[Vec<u8>]) -> Result<Candidate, Error> {
    prepare_edit(checkout, action, paths, None)
}

/// One regular file. The caller derives the result from the accepted
/// comparison. Neither a stale input nor a failed conversion may widen
/// a partial edit to the entire working file.
pub fn prepare_partial(
    checkout: &Checkout,
    action: Action,
    path: &[u8],
    partial: Partial,
) -> Result<Candidate, Error> {
    if path.len() > NAME_BYTES {
        return Err(TooLarge);
    }
    partial.validate(action)?;
    prepare_edit(checkout, action, &[path.to_vec()], Some(partial))
}

pub(crate) fn validate_paths(paths: &[Vec<u8>]) -> Result<(), Error> {
    if paths.len() > MAX_PATHS {
        return Err(TooLarge);
    }
    let mut budget = NAME_BYTES;
    let mut names = HashSet::new();
    for path in paths {
        budget = budget.checked_sub(path.len()).ok_or(TooLarge)?;
        if path.contains(&0)
            || path.split(|b| *b == b'/').any(|part| {
                matches!(part, b"" | b"." | b"..") || part.eq_ignore_ascii_case(b".git")
            })
            || !names.insert(path)
        {
            return Err(Invalid);
        }
    }

    Ok(())
}

fn prepare_edit(
    checkout: &Checkout,
    action: Action,
    paths: &[Vec<u8>],
    partial: Option<Partial>,
) -> Result<Candidate, Error> {
    if checkout.selected() != checkout.layout().root {
        return Err(Unsupported);
    }
    if paths.is_empty() {
        return Err(Invalid);
    }
    validate_paths(paths)?;
    let base = Base::read(checkout)?;
    let mut inputs = Inputs::capture(&base.layout, action, paths)?;
    let mut edit = edit::Edit::new(&base, &mut inputs, false)?;
    let changes = edit.build(action, paths, partial.as_ref())?;
    let config = edit.fingerprint();
    base.verify(checkout)?;
    inputs.verify(&base.layout, paths)?;
    Ok(Candidate {
        base,
        config,
        action,
        inputs,
        changes,
        partial,
    })
}

impl Candidate {
    pub fn changes(&self) -> &[Change] {
        &self.changes
    }

    /// Consumes the preview even on conflict. Git coordinates the index and
    /// refs. Other programs can still edit working files at any time, so
    /// compare the inputs again and publish only the approved blob IDs.
    pub fn apply(self, checkout: &Checkout) -> Result<(), Error> {
        self.apply_recorded(checkout, |_| Ok(()))
    }

    /// Record the digest of the synced lock file before publishing it. A
    /// recording failure aborts the edit. Never retry an uncertain result.
    pub fn apply_recorded(
        mut self,
        checkout: &Checkout,
        prepared: impl FnOnce([u8; 32]) -> io::Result<()>,
    ) -> Result<(), Error> {
        if checkout.selected() != self.base.layout.root || checkout.layout() != &self.base.layout {
            return Err(Changed);
        }
        self.base.verify(checkout)?;
        let mut index = FileLock::index(&self.inputs.private)?;
        let mut head = lock::Head::acquire(&self.base)?;
        self.base.verify(checkout)?;
        let paths: Vec<_> = self.changes.iter().map(|c| c.path.clone()).collect();
        self.inputs.verify(&self.base.layout, &paths)?;
        let mut edit = edit::Edit::publishing(&self.base, &mut self.inputs, &head)?;
        if edit.fingerprint() != self.config {
            return Err(Changed);
        }
        if edit.build(self.action, &paths, self.partial.as_ref())? != self.changes {
            return Err(Changed);
        }
        index.write(&edit.index, self.inputs.mode)?;
        let (stamp, digest) = index.digest()?;
        prepared(digest).map_err(|_| Error::Recording)?;
        index.verify(stamp, digest)?;
        self.base.verify(checkout)?;
        self.inputs.verify(&self.base.layout, &paths)?;
        head.verify()?;
        index.publish(stamp)
    }
}
