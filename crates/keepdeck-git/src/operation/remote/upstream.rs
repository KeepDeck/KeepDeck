//! Exact local tracking settings. The caller owns the repository and checkout
//! permits. No inference from a short ref name and no network access.
pub mod forget;

use super::{
    branch, config,
    connection::{Contact, Direction},
    contents, control, exists, fingerprint, publish, root, tracking, Checkout, Error, Operation,
    Outcome, Reference, Settings,
};
use crate::{guard, operation::git, refs, snapshot::Snapshot, GitError};
use keepdeck_fs::beneath::{open_dir, Kind};
use std::sync::atomic::AtomicBool;
use Error::*;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Current {
    pub branch: String,
    pub head: String,
    pub target: Target,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Target {
    pub remote: String,
    /// Full refs/heads/* on the server.
    pub merge: String,
    /// Full local refs/remotes/*, even when gone.
    pub reference: String,
    pub oid: Option<String>,
    /// Same evidence as a Fetch contact, without consulting credentials.
    pub destination: String,
}

impl Target {
    /// Compare just the displayed tracking tip. Network and writes still
    /// validate the full tracking namespace against a fresh snapshot.
    pub fn verify_tip(&self, checkout: &Checkout, cancelled: &AtomicBool) -> Result<(), Error> {
        let read = |args: &[&str]| {
            // macOS Git can recompose a ref passed in argv.
            let mut exact = vec!["-c", "core.precomposeunicode=false"];
            exact.extend_from_slice(args);
            guard::read_with_cancel(checkout.selected(), &exact, 65, Some(cancelled))
        };
        match read(&["symbolic-ref", "-q", "--no-recurse", &self.reference]) {
            Err(GitError::Command {
                status: Some(1), ..
            }) => (),
            Ok(_) => return Err(Changed),
            Err(error) => return Err(error.into()),
        }
        if let Some(oid) = &self.oid {
            let current = read(&["show-ref", "--verify", "--hash", &self.reference])?;
            if !current.truncated && current.bytes.strip_suffix(b"\n") == Some(oid.as_bytes()) {
                Ok(())
            } else {
                Err(Changed)
            }
        } else {
            match read(&["show-ref", "--verify", "--quiet", &self.reference]) {
                Err(GitError::Command {
                    status: Some(1), ..
                }) => Ok(()),
                Ok(_) => Err(Changed),
                Err(error) => Err(error.into()),
            }
        }
    }
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub enum Action {
    Set {
        branch: String,
        remote: String,
        merge: String,
    },
    Unset {
        branch: String,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Plan {
    pub before: Option<Target>,
    pub after: Option<Target>,
    pub local_oid: String,
    evidence: u64,
}

impl Plan {
    pub fn evidence(&self) -> String {
        format!("{:016x}", self.evidence)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Purpose {
    ConfigOnly,
    References,
}

struct State<'a> {
    checkout: &'a Checkout,
    settings: Settings,
    refs: &'a [Reference],
    bytes: Vec<u8>,
}

impl<'a> State<'a> {
    fn new(checkout: &'a Checkout, refs: &'a [Reference]) -> Result<Self, Error> {
        root(checkout)?;
        let bytes = contents(checkout)?;
        let settings = Settings::read(checkout)?;
        Ok(Self {
            checkout,
            settings,
            refs,
            bytes,
        })
    }

    fn evidence(&self, version: &str, action: impl std::hash::Hash) -> u64 {
        fingerprint((version, action, &self.checkout.layout().common, &self.bytes))
    }

    fn verify(&self) -> Result<(), Error> {
        if contents(self.checkout)? != self.bytes {
            return Err(Changed);
        }
        root(self.checkout)
    }

    fn target(&self, remote: &str, merge: &str) -> Result<Target, Error> {
        self.resolve(remote, merge, Purpose::References)
    }

    fn resolve(&self, remote: &str, merge: &str, purpose: Purpose) -> Result<Target, Error> {
        let short = merge.strip_prefix("refs/heads/").ok_or(InvalidName)?;
        let dir = self.checkout.selected();
        branch::check_name(dir, short).map_err(|_| InvalidName)?;
        let settings = &self.settings;
        let info = settings.remotes.get(remote).ok_or(Unsupported)?;
        settings.check_namespace(remote)?;
        if !settings.fetched.contains(remote) {
            return Err(Unsupported);
        }
        config::effective(dir, info)?;
        let destination =
            Contact::destination(Direction::Fetch, info.url.as_deref().ok_or(Unsupported)?);
        let reference = format!("refs/remotes/{remote}/{short}");
        // Editing branch config neither inherits nor moves a dangling remote HEAD.
        let entries = match purpose {
            Purpose::ConfigOnly => super::tracking_entries(self.refs, remote)?,
            Purpose::References => tracking(self.checkout, self.refs, remote)?,
        };
        let mut oid = None;
        let mut nested = false;
        for entry in entries {
            if entry.name == reference.as_bytes() {
                if entry.symbolic.is_some() || entry.commit.as_ref() != Some(&entry.oid) {
                    return Err(Unsupported);
                }
                oid = Some(entry.oid);
            } else if purpose == Purpose::ConfigOnly
                && entry
                    .name
                    .strip_prefix(reference.as_bytes())
                    .is_some_and(|tail| tail.starts_with(b"/"))
            {
                nested = true;
            } else if branch::conflicts(&entry.name, reference.as_bytes()) {
                return Err(Unsupported);
            }
        }
        if nested && oid.is_some() {
            return Err(Unsupported);
        }
        // A dangling symref is omitted by for-each-ref, but is not gone.
        if oid.is_none() {
            let common = open_dir(&self.checkout.layout().common).map_err(|_| Changed)?;
            if nested {
                // A loose main/feature leaves a directory at main. Packed
                // descendants need no directory. A file or link still fails.
                exists(&common, &reference, Kind::Dir)?;
            } else if exists(&common, &reference, Kind::File)? {
                return Err(Unsupported);
            }
        }
        Ok(Target {
            remote: remote.into(),
            merge: merge.into(),
            reference,
            oid,
            destination,
        })
    }

    fn local(&self, name: &str, purpose: Purpose) -> Result<(String, Option<Target>), Error> {
        branch::check_name(self.checkout.selected(), name).map_err(|_| InvalidName)?;
        let full = format!("refs/heads/{name}");
        let entry = self
            .refs
            .iter()
            .find(|row| row.name == full.as_bytes())
            .ok_or(Changed)?;
        if entry.symbolic.is_some() || entry.commit.as_ref() != Some(&entry.oid) {
            return Err(Unsupported);
        }
        let row = self.settings.tracking.get(name);
        let target = match (
            row.and_then(|r| r.remote.as_deref()),
            row.and_then(|r| r.merge.as_deref()),
        ) {
            (None, None) => None,
            (Some(remote), Some(merge)) => Some(self.resolve(remote, merge, purpose)?),
            _ => return Err(Unsupported),
        };
        if entry.upstream.as_deref() != target.as_ref().map(|t| t.reference.as_bytes()) {
            return Err(Changed);
        }
        Ok((entry.oid.clone(), target))
    }
}

fn current(checkout: &Checkout, version: &str) -> Result<Snapshot, Error> {
    root(checkout)?;
    let snap = control::current(checkout, version)?;
    if snap.operation != Some(Operation::None) {
        return Err(Busy);
    }
    Ok(snap)
}

/// A server-side deletion must originate at a single, current tracking
/// ref. The fetch destination is not authority for the push endpoint.
pub(super) fn check_tracking(
    checkout: &Checkout,
    version: &str,
    remote: &str,
    merge: &str,
    expected: &str,
) -> Result<(), Error> {
    let snap = current(checkout, version)?;
    let state = State::new(checkout, snap.refs.as_deref().ok_or(Unsupported)?)?;
    let target = state.target(remote, merge)?;
    if target.oid.as_deref() != Some(expected) {
        return Err(Changed);
    }
    state.verify()
}

/// None means an attached, existing branch without an upstream. A missing
/// tracking tip still has a configured target and can be fetched.
pub fn read(checkout: &Checkout, version: &str) -> Result<Option<Current>, Error> {
    let snap = current(checkout, version)?;
    from_snapshot(checkout, &snap)
}

/// Reuse an already verified full observation when listing contact targets.
pub fn from_snapshot(checkout: &Checkout, snap: &Snapshot) -> Result<Option<Current>, Error> {
    if snap.operation != Some(Operation::None) {
        return Err(Busy);
    }
    let branch = std::str::from_utf8(snap.status.branch.as_deref().ok_or(Unsupported)?)
        .map_err(|_| Unsupported)?;
    let state = State::new(checkout, snap.refs.as_deref().ok_or(Unsupported)?)?;
    let (head, target) = state.local(branch, Purpose::References)?;
    if Some(&head) != snap.status.oid.as_ref()
        || git(
            checkout.selected(),
            &["symbolic-ref", "--no-recurse", "HEAD"],
        )? != format!("refs/heads/{branch}\n").as_bytes()
    {
        return Err(Changed);
    }
    state.verify()?;
    Ok(target.map(|target| Current {
        branch: branch.to_owned(),
        head,
        target,
    }))
}

fn inspect(checkout: &Checkout, version: &str, action: &Action) -> Result<(Plan, Vec<u8>), Error> {
    let snap = current(checkout, version)?;
    let state = State::new(checkout, snap.refs.as_deref().ok_or(Unsupported)?)?;
    let (branch, after) = match action {
        Action::Set {
            branch,
            remote,
            merge,
        } => {
            let target = state.resolve(remote, merge, Purpose::ConfigOnly)?;
            if target.oid.is_none() {
                return Err(Changed);
            }
            (branch, Some(target))
        }
        Action::Unset { branch } => (branch, None),
    };
    let (local_oid, before) = state.local(branch, Purpose::ConfigOnly)?;
    if before == after {
        return Err(Changed);
    }
    state.verify()?;
    let evidence = state.evidence(version, action);
    Ok((
        Plan {
            before,
            after,
            local_oid,
            evidence,
        },
        state.bytes,
    ))
}

pub fn preview(checkout: &Checkout, version: &str, action: &Action) -> Result<Plan, Error> {
    Ok(inspect(checkout, version, action)?.0)
}

pub fn run(
    checkout: &Checkout,
    version: &str,
    action: &Action,
    expected: &str,
) -> Result<Outcome, Error> {
    let (plan, bytes) = inspect(checkout, version, action)?;
    if plan.evidence() != expected {
        return Err(Changed);
    }
    let (Action::Set { branch, .. } | Action::Unset { branch }) = action;
    let config = publish::prepare(checkout, &bytes, |edit| {
        let remote = format!("branch.{branch}.remote");
        let merge = format!("branch.{branch}.merge");
        if let Some(target) = &plan.after {
            edit(&[&remote, &target.remote])?;
            edit(&[&merge, &target.merge])
        } else {
            edit(&["--unset", &remote])?;
            edit(&["--unset", &merge])
        }
    })?;
    if preview(checkout, version, action)? != plan || contents(checkout)? != bytes {
        return Err(Changed);
    }
    let publish = || -> Result<(), Error> {
        config.publish()?;
        let refs = refs::read(checkout.selected())?;
        let state = State::new(checkout, &refs)?;
        let (oid, target) = state.local(branch, Purpose::ConfigOnly)?;
        if target != plan.after || oid != plan.local_oid {
            return Err(Changed);
        }
        state.verify()
    };
    Ok(if publish().is_ok() {
        Outcome::Completed
    } else {
        Outcome::Unknown
    })
}
