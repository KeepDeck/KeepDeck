//! Publish only the staged tree observed by the caller. The caller holds
//! the checkout lifecycle permit and exclusive repository locks during apply.
use super::requirements;
use crate::{
    checkout::Checkout,
    cmd, guard, index,
    operation::Operation,
    snapshot::{self, SnapshotError},
    status::StatusKind,
    GitError,
};
use std::ffi::OsStr;
use std::io::{self, Seek, Write};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::sync::atomic::AtomicBool;

pub const MAX_MESSAGE_BYTES: usize = 64 * 1024;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    Changed,
    Unavailable,
    Unsupported,
    Invalid,
    Busy,
    Identity,
    Hooks,
    Signing,
    /// The caller could not durably record the prepared update.
    Recording,
    /// Publication was requested but not confirmed. Never retry automatically.
    Uncertain,
}

use Error::{Changed, Unavailable, Unsupported};

impl From<index::Error> for Error {
    fn from(error: index::Error) -> Self {
        match error {
            index::Error::Changed => Changed,
            index::Error::Busy => Self::Busy,
            index::Error::TooLarge | index::Error::Unsupported => Unsupported,
            index::Error::Uncertain => Self::Uncertain,
            _ => Unavailable,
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

fn allowed(checkout: &Checkout) -> Result<(), Error> {
    let policy = requirements(checkout, &AtomicBool::new(false))?;
    if policy.hooks {
        return Err(Error::Hooks);
    }
    if policy.signing {
        return Err(Error::Signing);
    }
    Ok(())
}

#[derive(Eq, PartialEq)]
struct Person {
    name: Vec<u8>,
    email: Vec<u8>,
}

impl Person {
    // Ask Git for the actual identity, including role-specific overrides.
    // Time is assigned at publication and is not part of the approval.
    fn read(root: &Path, role: &str) -> Result<Self, Error> {
        let out = guard::read(root, &["var", role], 16 * 1024).map_err(|error| match error {
            GitError::Command { .. } => Error::Identity,
            _ => Unavailable,
        })?;
        let line = out
            .bytes
            .strip_suffix(b"\n")
            .filter(|line| !out.truncated && !line.contains(&b'\n'))
            .ok_or(Error::Identity)?;
        let start = line
            .iter()
            .position(|b| *b == b'<')
            .ok_or(Error::Identity)?;
        let name = line[..start]
            .strip_suffix(b" ")
            .filter(|name| !name.is_empty())
            .ok_or(Error::Identity)?;
        let end = line
            .iter()
            .position(|b| *b == b'>')
            .ok_or(Error::Identity)?;
        let email = line
            .get(start + 1..end)
            .filter(|email| !email.is_empty())
            .ok_or(Error::Identity)?;
        Ok(Self {
            name: name.to_vec(),
            email: email.to_vec(),
        })
    }
}

/// Facts for recovery, before Git is asked to commit the ref transaction.
/// Matching the expected state alone does not identify its writer.
pub struct Prepared {
    pub before: index::Evidence,
    pub after: index::Evidence,
    pub oid: String,
    pub tree: String,
}

/// A one-use plan. Neither identities nor message text are diagnostic data.
pub struct Candidate {
    base: index::Base,
    inputs: index::Inputs,
    tree: String,
    author: Person,
    committer: Person,
    message: String,
}

/// Bind the visible status to the exact index bytes before writing any objects
/// to the repository. No locks or running helpers survive preparation.
pub fn prepare(checkout: &Checkout, version: &str, message: &str) -> Result<Candidate, Error> {
    if message.len() > MAX_MESSAGE_BYTES || message.contains('\0') || message.trim().is_empty() {
        return Err(Error::Invalid);
    }
    if checkout.selected() != checkout.layout().root {
        return Err(Unsupported);
    }
    let base = index::Base::read(checkout)?;
    if base.operation != Operation::None {
        return Err(Unsupported);
    }
    allowed(checkout)?;
    let mut inputs = index::Inputs::index_only(&base.layout)?;
    let seen = snapshot::read_for_index(checkout).map_err(|error| match error {
        SnapshotError::Changed => Changed,
        SnapshotError::Unavailable => Unavailable,
    })?;
    if seen.version != version || seen.status.oid != base.oid || seen.status.branch != base.branch {
        return Err(Changed);
    }
    let entries = &seen.status.entries;
    if seen.operation != Some(Operation::None)
        || entries
            .iter()
            .any(|entry| matches!(entry.kind, StatusKind::Unmerged(_)))
    {
        return Err(Unsupported);
    }

    let tree = index::write_tree(&base, &mut inputs, false)?;
    let author = Person::read(&base.layout.root, "GIT_AUTHOR_IDENT")?;
    let committer = Person::read(&base.layout.root, "GIT_COMMITTER_IDENT")?;
    base.verify(checkout)?;
    inputs.verify(&base.layout, &[])?;
    Ok(Candidate {
        base,
        inputs,
        tree,
        author,
        committer,
        message: message.to_owned(),
    })
}

impl Candidate {
    fn verify(&mut self, checkout: &Checkout) -> Result<(), Error> {
        self.base.verify(checkout)?;
        let root = &self.base.layout.root;
        if self.author != Person::read(root, "GIT_AUTHOR_IDENT")?
            || self.committer != Person::read(root, "GIT_COMMITTER_IDENT")?
        {
            return Err(Changed);
        }
        allowed(checkout)?;
        self.inputs.verify(&self.base.layout, &[])?;
        Ok(())
    }

    fn create_object(&self) -> Result<String, Error> {
        let mut input = tempfile::tempfile()?;
        input.write_all(self.message.as_bytes())?;
        input.rewind()?;
        let mut args = vec![
            "-c",
            "i18n.commitEncoding=UTF-8",
            "commit-tree",
            &self.tree,
            "--no-gpg-sign",
        ];
        if let Some(parent) = self.base.oid.as_deref() {
            args.extend(["-p", parent]);
        }
        args.extend(["-F", "-"]);
        let (mut git, shown) = guard::command(&self.base.layout.root, &args);
        for (role, person) in [("AUTHOR", &self.author), ("COMMITTER", &self.committer)] {
            git.env(format!("GIT_{role}_NAME"), OsStr::from_bytes(&person.name))
                .env(
                    format!("GIT_{role}_EMAIL"),
                    OsStr::from_bytes(&person.email),
                );
        }
        let out = cmd::run_interruptible(
            git,
            input.into(),
            shown,
            Some(65),
            Some(cmd::GIT_TIMEOUT),
            None,
        )?;
        if out.truncated {
            return Err(Unavailable);
        }
        Ok(index::parse_oid(out.bytes)?)
    }

    /// Keep the real index untouched, including the stat cache. A failed
    /// compare-and-swap can leave unreachable objects but never a second try.
    /// The caller must persist the update before returning success from
    /// `prepared`. An error aborts the transaction with the old ref intact.
    pub fn apply(
        mut self,
        checkout: &Checkout,
        prepared: impl FnOnce(Prepared) -> io::Result<()>,
    ) -> Result<String, Error> {
        if checkout.selected() != self.base.layout.root || checkout.layout() != &self.base.layout {
            return Err(Changed);
        }
        checkout.verify().map_err(|_| Changed)?;
        let index = index::FileLock::index(&self.inputs.private)?;
        self.verify(checkout)?;
        if index::write_tree(&self.base, &mut self.inputs, true)? != self.tree {
            return Err(Changed);
        }
        let oid = self.create_object()?;
        let digest = self.inputs.index_digest()?;
        let head = index::Head::update(&self.base, &oid)?;
        // update-ref prepared the expected old OID (or creation). Check the
        // symbolic target too: a sibling branch can point at the same commit.
        self.verify(checkout)?;
        index.owned()?;
        prepared(Prepared {
            before: self.base.evidence(digest),
            after: self.base.committed(&oid, digest),
            oid: oid.clone(),
            tree: self.tree.clone(),
        })
        .map_err(|_| Error::Recording)?;
        // Durable recording can take time. Even with both locks held,
        // the checkout, policy or index may have been replaced meanwhile.
        self.verify(checkout)?;
        index.owned()?;
        head.commit()?;
        Ok(oid)
    }
}
