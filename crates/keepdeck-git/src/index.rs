//! One exact set of index edits. Preview uses a private object store. Apply
//! rebuilds the edits under Git's locks and publishes only the same result.
//! No lock, subprocess or working-tree snapshot in memory while waiting.

mod edit;
mod inputs;
mod lock;

use crate::{checkout::Checkout, cmd, layout::Layout, operation, repo, status::Stage, GitError};
use std::collections::HashSet;
use std::io;
use std::path::Path;
use std::process::Command;

use inputs::Inputs;
use Error::{Changed, Invalid, TooLarge, Unavailable, Unsupported};

/// One bounded stdin batch. Never offer a successful prefix of a selection.
pub const MAX_PATHS: usize = 4096;
const NAME_BYTES: usize = 1024 * 1024;
// A large checkout's index can be much larger than its working delta.
// Bound scratch disk, Git output and the time spent copying under index.lock.
const INDEX_BYTES: usize = 64 * 1024 * 1024;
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
struct Base {
    layout: Layout,
    branch: Option<Box<[u8]>>,
    oid: Option<String>,
    operation: operation::Operation,
}

impl Base {
    fn read(checkout: &Checkout) -> Result<Self, Error> {
        checkout.verify().map_err(|_| Changed)?;
        let root = checkout.selected();
        Ok(Self {
            layout: checkout.layout().clone(),
            branch: repo::current_branch_bytes(root)?,
            oid: repo::head_commit(root)?,
            operation: operation::read_inside_verification(checkout)?,
        })
    }

    fn verify(&self, checkout: &Checkout) -> Result<(), Error> {
        if Self::read(checkout)? != *self {
            return Err(Changed);
        }
        Ok(())
    }
}

#[derive(Debug)]
pub struct Candidate {
    base: Base,
    action: Action,
    inputs: Inputs,
    changes: Vec<Change>,
}

/// Checkout-relative byte names in the caller's order. A staged rename
/// needs both its old and new names for Unstage. Never infer extra paths.
pub fn prepare(checkout: &Checkout, action: Action, paths: &[Vec<u8>]) -> Result<Candidate, Error> {
    if checkout.selected() != checkout.layout().root {
        return Err(Unsupported);
    }
    if paths.is_empty() {
        return Err(Invalid);
    }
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

    let base = Base::read(checkout)?;
    let mut inputs = Inputs::capture(&base.layout, action, paths)?;
    let mut edit = edit::Edit::new(&base, &mut inputs, false)?;
    let changes = edit.build(action, paths)?;
    base.verify(checkout)?;
    inputs.verify(&base.layout, paths)?;
    Ok(Candidate {
        base,
        action,
        inputs,
        changes,
    })
}

impl Candidate {
    pub fn changes(&self) -> &[Change] {
        &self.changes
    }

    /// Consumes the preview even on conflict. Git coordinates the index and
    /// refs. Other programs can still edit working files at any time, so
    /// compare the inputs again and publish only the approved blob IDs.
    pub fn apply(mut self, checkout: &Checkout) -> Result<(), Error> {
        if checkout.selected() != self.base.layout.root || checkout.layout() != &self.base.layout {
            return Err(Changed);
        }
        self.base.verify(checkout)?;
        let mut index = lock::Index::acquire(&self.base.layout)?;
        let mut head = lock::Head::acquire(&self.base)?;
        self.base.verify(checkout)?;
        let paths: Vec<_> = self.changes.iter().map(|c| c.path.clone()).collect();
        self.inputs.verify(&self.base.layout, &paths)?;
        let mut edit = edit::Edit::new(&self.base, &mut self.inputs, true)?;
        if edit.build(self.action, &paths)? != self.changes {
            return Err(Changed);
        }
        index.write(&edit.index, self.inputs.mode)?;
        self.base.verify(checkout)?;
        self.inputs.verify(&self.base.layout, &paths)?;
        head.verify()?;
        index.publish()
    }
}

// Git must not run a post-index-change or reference-transaction hook for
// scratch files or a verify-only transaction. Keep object lookups local.
fn command(dir: &Path, args: &[&str]) -> (Command, Vec<String>) {
    let (mut git, shown) = cmd::git_command(
        dir,
        [
            "--no-optional-locks",
            "--no-replace-objects",
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "core.fsmonitor=false",
            "-c",
            "core.splitIndex=false",
        ]
        .into_iter()
        .chain(args.iter().copied()),
    );
    git.env("GIT_ALLOW_PROTOCOL", "")
        .env("GIT_NO_LAZY_FETCH", "1")
        .env_remove("GIT_ICASE_PATHSPECS")
        .env_remove("GIT_LITERAL_PATHSPECS")
        .env_remove("GIT_GLOB_PATHSPECS")
        .env_remove("GIT_NOGLOB_PATHSPECS");
    (git, shown)
}
