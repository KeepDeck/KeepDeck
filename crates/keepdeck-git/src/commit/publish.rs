//! Publish only the staged tree observed by the caller. The caller holds
//! the checkout lifecycle permit and exclusive repository locks during apply.
mod amend;
mod signing;
use super::requirements_for;
use crate::{
    checkout::Checkout,
    cmd, guard, index,
    operation::Operation,
    snapshot::{self, SnapshotError},
    status::StatusKind,
    GitError,
};
pub use amend::Amend;
pub use signing::SigningKey;
use signing::{Policy, Signed};
use std::ffi::OsStr;
use std::io::{self, Seek, Write};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::process::{Command, Stdio};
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
    Cancelled,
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

fn allowed(checkout: &Checkout, amend: bool, signing: bool) -> Result<bool, Error> {
    let policy = requirements_for(checkout, &AtomicBool::new(false), amend)?;
    if policy.hooks {
        return Err(Error::Hooks);
    }
    if policy.signing && !signing {
        return Err(Error::Signing);
    }
    Ok(policy.signing)
}

pub(crate) fn input(bytes: &[u8]) -> Result<Stdio, Error> {
    let mut file = tempfile::tempfile()?;
    file.write_all(bytes)?;
    file.rewind()?;
    Ok(file.into())
}

#[derive(Eq, PartialEq)]
pub(crate) struct Person {
    pub(crate) name: Vec<u8>,
    pub(crate) email: Vec<u8>,
    pub(crate) date: String,
}

impl Person {
    // Ask Git for the actual identity, including role-specific overrides.
    // The preview fixes the date. Later checks compare only the identity.
    pub(crate) fn read(root: &Path, role: &str) -> Result<Self, Error> {
        let out = guard::read(root, &["var", role], 16 * 1024).map_err(|error| match error {
            GitError::Command { .. } => Error::Identity,
            _ => Unavailable,
        })?;
        let line = out
            .bytes
            .strip_suffix(b"\n")
            .filter(|line| !out.truncated && !line.contains(&b'\n'))
            .ok_or(Error::Identity)?;
        Self::parse(line)
    }

    pub(crate) fn parse(line: &[u8]) -> Result<Self, Error> {
        if line.len() > 16 * 1024 || line.contains(&0) {
            return Err(Error::Identity);
        }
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
        let date = line
            .get(end + 1..)
            .and_then(|s| s.strip_prefix(b" "))
            .and_then(|s| std::str::from_utf8(s).ok())
            .ok_or(Error::Identity)?;
        let (seconds, offset) = date.split_once(' ').ok_or(Error::Identity)?;
        if seconds.parse::<u64>().is_err()
            || offset.len() != 5
            || !matches!(offset.as_bytes()[0], b'+' | b'-')
            || !offset.as_bytes()[1..].iter().all(u8::is_ascii_digit)
        {
            return Err(Error::Identity);
        }
        Ok(Self {
            name: name.to_vec(),
            email: email.to_vec(),
            date: date.into(),
        })
    }

    fn verify(&self, root: &Path, role: &str) -> Result<(), Error> {
        let current = Self::read(root, role)?;
        if current.name != self.name || current.email != self.email {
            return Err(Changed);
        }
        Ok(())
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
    inputs: index::Inputs,
    plan: Plan,
    signed: Option<Signed>,
}

struct Plan {
    base: index::Base,
    version: String,
    tree: String,
    amend: Option<Amend>,
    signing: Option<(SigningKey, Policy)>,
    author: Person,
    committer: Person,
    message: String,
}

/// Held only by the native owner of the pinned checkout. Do not retain
/// the open index copy between preview and a one-use confirmation.
pub struct Approval {
    plan: Plan,
    digest: Option<[u8; 32]>,
}

impl Approval {
    pub fn resume(self, checkout: &Checkout) -> Result<Candidate, Error> {
        self.plan.base.verify(checkout)?;
        let mut inputs = index::Inputs::index_only(&self.plan.base.layout)?;
        if inputs.index_digest()? != self.digest
            || snapshot::read_for_index(checkout)
                .map_err(|_| Changed)?
                .version
                != self.plan.version
        {
            return Err(Changed);
        }
        let mut candidate = Candidate {
            plan: self.plan,
            inputs,
            signed: None,
        };
        candidate.verify(checkout)?;
        Ok(candidate)
    }
}

/// Bind the visible status to the exact index bytes before writing any objects
/// to the repository. No locks or running helpers survive preparation.
pub fn prepare(checkout: &Checkout, version: &str, message: &str) -> Result<Candidate, Error> {
    prepare_plan(checkout, version, message, false, None)
}

pub fn prepare_amend(
    checkout: &Checkout,
    version: &str,
    message: &str,
) -> Result<Candidate, Error> {
    prepare_plan(checkout, version, message, true, None)
}

pub fn prepare_signed(
    checkout: &Checkout,
    version: &str,
    message: &str,
    amend: bool,
    key: SigningKey,
) -> Result<Candidate, Error> {
    prepare_plan(checkout, version, message, amend, Some(key))
}

fn prepare_plan(
    checkout: &Checkout,
    version: &str,
    message: &str,
    amend: bool,
    key: Option<SigningKey>,
) -> Result<Candidate, Error> {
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
    let required = allowed(checkout, amend, key.is_some())?;
    let signing = match key {
        Some(key) => {
            let policy = Policy::read(&base.layout.root, required, &key)?;
            Some((key, policy))
        }
        None => None,
    };
    let mut inputs = index::Inputs::index_only(&base.layout)?;
    let seen = snapshot::read_for_index(checkout).map_err(|error| match error {
        SnapshotError::Changed => Changed,
        SnapshotError::Unavailable | SnapshotError::ExternalFilter => Unavailable,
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

    let tree = index::write_tree(&base, &mut inputs, false, amend)?;
    let (amend, author) = if amend {
        let (info, author) =
            Amend::read(&base.layout.root, base.oid.as_deref().ok_or(Unsupported)?)?;
        (Some(info), author)
    } else {
        (None, Person::read(&base.layout.root, "GIT_AUTHOR_IDENT")?)
    };
    let committer = Person::read(&base.layout.root, "GIT_COMMITTER_IDENT")?;
    base.verify(checkout)?;
    inputs.verify(&base.layout, &[])?;
    let plan = Plan {
        base,
        version: version.into(),
        tree,
        amend,
        signing,
        author,
        committer,
        message: message.to_owned(),
    };
    Ok(Candidate {
        inputs,
        plan,
        signed: None,
    })
}

impl Candidate {
    pub fn tree(&self) -> &str {
        &self.plan.tree
    }

    pub fn amend(&self) -> Option<&Amend> {
        self.plan.amend.as_ref()
    }

    pub fn into_approval(mut self) -> Result<Approval, Error> {
        if self.signed.is_some() {
            return Err(Error::Signing);
        }
        Ok(Approval {
            plan: self.plan,
            digest: self.inputs.index_digest()?,
        })
    }

    fn verify(&mut self, checkout: &Checkout) -> Result<(), Error> {
        let plan = &self.plan;
        plan.base.verify(checkout)?;
        let root = &plan.base.layout.root;
        if let Some(amend) = &plan.amend {
            amend.verify(root)?;
        } else {
            plan.author.verify(root, "GIT_AUTHOR_IDENT")?;
        }
        plan.committer.verify(root, "GIT_COMMITTER_IDENT")?;
        let required = allowed(checkout, plan.amend.is_some(), plan.signing.is_some())?;
        if let Some((key, expected)) = &plan.signing {
            if Policy::read(root, required, key)? != *expected {
                return Err(Changed);
            }
        }
        self.inputs.verify(&plan.base.layout, &[])?;
        Ok(())
    }
}

impl Plan {
    fn parents(&self) -> &[String] {
        self.amend
            .as_ref()
            .map_or(self.base.oid.as_slice(), |amend| &amend.parents)
    }

    fn commit_tree(&self, git: &mut Command, sign: bool) {
        git.args([
            "-c",
            "i18n.commitEncoding=UTF-8",
            "commit-tree",
            &self.tree,
            if sign { "-S" } else { "--no-gpg-sign" },
        ]);
        for parent in self.parents() {
            git.args(["-p", parent]);
        }
        git.args(["-F", "-"]);
        for (role, person) in [("AUTHOR", &self.author), ("COMMITTER", &self.committer)] {
            git.env(format!("GIT_{role}_NAME"), OsStr::from_bytes(&person.name))
                .env(format!("GIT_{role}_DATE"), format!("@{}", person.date))
                .env(
                    format!("GIT_{role}_EMAIL"),
                    OsStr::from_bytes(&person.email),
                );
        }
    }

    fn create_object(&self) -> Result<String, Error> {
        let (mut git, shown) = guard::command(&self.base.layout.root, &[]);
        self.commit_tree(&mut git, false);
        let out = cmd::run_interruptible(
            git,
            input(self.message.as_bytes())?,
            shown,
            Some(65),
            Some(cmd::GIT_TIMEOUT),
            None,
        )?;
        if out.truncated {
            return Err(Unavailable);
        }
        let oid = index::parse_oid(out.bytes)?;
        if self.base.oid.as_deref() == Some(&oid) {
            return Err(Unsupported);
        }
        let raw = guard::read(
            &self.base.layout.root,
            &["cat-file", "commit", &oid],
            guard::TEXT_MAX_BYTES,
        )?;
        if raw.truncated || raw.bytes != self.contents()? {
            return Err(Changed);
        }
        Ok(oid)
    }

    fn contents(&self) -> Result<Vec<u8>, Error> {
        let mut bytes = Vec::new();
        writeln!(bytes, "tree {}", self.tree)?;
        for parent in self.parents() {
            writeln!(bytes, "parent {parent}")?;
        }
        for (role, person) in [("author", &self.author), ("committer", &self.committer)] {
            write!(bytes, "{role} ")?;
            bytes.extend_from_slice(&person.name);
            bytes.extend_from_slice(b" <");
            bytes.extend_from_slice(&person.email);
            writeln!(bytes, "> {}", person.date)?;
        }
        bytes.push(b'\n');
        bytes.extend_from_slice(self.message.as_bytes());
        Ok(bytes)
    }
}

impl Candidate {
    /// Keep the real index untouched, including the stat cache. A failed
    /// compare-and-swap can leave unreachable objects but never a second try.
    /// The caller must persist the update before returning success from
    /// `prepared`. An error aborts the transaction with the old ref intact.
    pub fn apply(
        self,
        checkout: &Checkout,
        prepared: impl FnOnce(Prepared) -> io::Result<()>,
    ) -> Result<String, Error> {
        self.apply_cancellable(checkout, &AtomicBool::new(false), prepared)
    }

    pub fn apply_cancellable(
        mut self,
        checkout: &Checkout,
        cancelled: &AtomicBool,
        prepared: impl FnOnce(Prepared) -> io::Result<()>,
    ) -> Result<String, Error> {
        signing::check(cancelled)?;
        if self.plan.signing.is_some() != self.signed.is_some() {
            return Err(Error::Signing);
        }
        if checkout.selected() != self.plan.base.layout.root
            || checkout.layout() != &self.plan.base.layout
        {
            return Err(Changed);
        }
        checkout.verify().map_err(|_| Changed)?;
        let index = index::FileLock::index(&self.inputs.private)?;
        self.verify(checkout)?;
        if index::write_tree(
            &self.plan.base,
            &mut self.inputs,
            true,
            self.plan.amend.is_some(),
        )? != self.plan.tree
        {
            return Err(Changed);
        }
        signing::check(cancelled)?;
        let oid = match &self.signed {
            Some(signed) => signed.import(&self.plan, cancelled)?,
            None => self.plan.create_object()?,
        };
        let digest = self.inputs.index_digest()?;
        let head = index::Head::update(&self.plan.base, &oid)?;
        // update-ref prepared the expected old OID (or creation). Check the
        // symbolic target too: a sibling branch can point at the same commit.
        self.verify(checkout)?;
        index.owned()?;
        signing::check(cancelled)?;
        prepared(Prepared {
            before: self.plan.base.evidence(digest),
            after: self.plan.base.committed(&oid, digest),
            oid: oid.clone(),
            tree: self.plan.tree.clone(),
        })
        .map_err(|_| Error::Recording)?;
        // Durable recording can take time. Even with both locks held,
        // the checkout, policy or index may have been replaced meanwhile.
        self.verify(checkout)?;
        index.owned()?;
        signing::check(cancelled)?;
        head.commit()?;
        Ok(oid)
    }
}
