//! Local changes to a remote. The caller holds the shared repository and
//! checkout permits. Nothing here contacts a remote or acquires an object.
mod config;
pub mod connection;
mod publish;
pub mod submodule;
pub mod upstream;

use super::control::{self, Outcome};
use super::{branch, exists, fingerprint, marker, Operation};
use crate::{checkout::Checkout, index, refs::Reference, GitError};
use config::Settings;
use keepdeck_fs::beneath::{open_dir, Kind};
use std::fmt;
use std::sync::atomic::AtomicBool;
use Error::*;

#[derive(Clone, Eq, PartialEq, Hash)]
pub enum Action {
    Add {
        name: String,
        url: String,
        push: Option<String>,
    },
    Rename {
        name: String,
        new_name: String,
    },
    SetUrl {
        name: String,
        url: String,
        push: Option<String>,
    },
    Remove {
        name: String,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    Changed,
    Busy,
    Unsupported,
    Unavailable,
    InvalidName,
    InvalidUrl,
    Exists,
}

impl From<GitError> for Error {
    fn from(_: GitError) -> Self {
        Unavailable
    }
}

impl From<control::Error> for Error {
    fn from(error: control::Error) -> Self {
        match error {
            control::Error::Changed => Changed,
            control::Error::Busy => Busy,
            control::Error::Unavailable => Unavailable,
            _ => Unsupported,
        }
    }
}

impl From<index::Error> for Error {
    fn from(error: index::Error) -> Self {
        match error {
            index::Error::Changed => Changed,
            index::Error::Busy => Busy,
            _ => Unavailable,
        }
    }
}

#[derive(Clone, Eq, PartialEq)]
pub struct Remote {
    pub name: String,
    /// Absent for a configuration that cannot safely be displayed.
    pub url: Option<String>,
    /// An explicit push destination. Otherwise Git uses the fetch URL.
    pub push: Option<String>,
}

#[derive(Clone, Eq, PartialEq)]
pub struct Plan {
    pub branches: Vec<String>,
    pub refs: Vec<String>,
    pub old_url: Option<String>,
    pub old_push: Option<String>,
    evidence: u64,
}

// Debug output can reach a host log, including for rejected actions.
impl fmt::Debug for Action {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Remote action")
    }
}
impl fmt::Debug for Remote {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Remote")
    }
}
impl fmt::Debug for Plan {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Remote plan")
    }
}

impl Plan {
    pub fn evidence(&self) -> String {
        format!("{:016x}", self.evidence)
    }
}

impl Action {
    fn name(&self) -> &str {
        match self {
            Self::Add { name, .. }
            | Self::Rename { name, .. }
            | Self::SetUrl { name, .. }
            | Self::Remove { name } => name,
        }
    }

    fn destination(&self) -> Option<&str> {
        match self {
            Self::Add { name, .. } => Some(name),
            Self::Rename { new_name, .. } => Some(new_name),
            _ => None,
        }
    }

    fn clears(&self, plan: &Plan) -> bool {
        match self {
            Self::Remove { .. } => true,
            Self::SetUrl { url, .. } => Some(url) != plan.old_url.as_ref(),
            _ => false,
        }
    }

    fn moves_tracking(&self, plan: &Plan) -> bool {
        self.clears(plan) || matches!(self, Self::Rename { .. })
    }

    fn validate(&self) -> Result<(), Error> {
        if !config::valid_name(self.name())
            || self.destination().is_some_and(|n| !config::valid_name(n))
        {
            return Err(InvalidName);
        }
        if let Self::Add { url, push, .. } | Self::SetUrl { url, push, .. } = self {
            if !config::valid_url(url) || push.as_deref().is_some_and(|u| !config::valid_url(u)) {
                return Err(InvalidUrl);
            }
        }
        Ok(())
    }
}

fn root(checkout: &Checkout) -> Result<(), Error> {
    root_with_cancel(checkout, None)
}

fn root_with_cancel(checkout: &Checkout, cancelled: Option<&AtomicBool>) -> Result<(), Error> {
    if checkout.selected() != checkout.layout().root {
        return Err(Unsupported);
    }
    checkout.verify_with_cancel(cancelled).map_err(|_| Changed)
}

/// An unfetched remote need not have a single ref. An orphan tracking
/// namespace is not a configured remote.
pub fn list(checkout: &Checkout) -> Result<Vec<Remote>, Error> {
    root(checkout)?;
    let result = match Settings::read(checkout) {
        Ok(settings) => settings.remotes.into_values().collect(),
        Err(Unsupported) => config::names(checkout.selected(), None)?
            .into_iter()
            .map(|name| Remote {
                name,
                url: None,
                push: None,
            })
            .collect(),
        Err(error) => return Err(error),
    };
    root(checkout)?;
    Ok(result)
}

const MAX_CONFIG: u64 = 2 * 1024 * 1024;

fn contents(checkout: &Checkout) -> Result<Vec<u8>, Error> {
    let dir = open_dir(&checkout.layout().common).map_err(|_| Changed)?;
    marker(&dir, "config", MAX_CONFIG)?.ok_or(Unavailable)
}

struct Inputs {
    plan: Plan,
    settings: Settings,
    bytes: Vec<u8>,
    tracking: Vec<Reference>,
}

fn tracking_entries(refs: &[Reference], name: &str) -> Result<Vec<Reference>, Error> {
    let prefix = format!("refs/remotes/{name}/");
    let head = format!("{prefix}HEAD");
    let mut result = Vec::new();
    for entry in refs {
        if !entry.name.starts_with(prefix.as_bytes()) {
            if branch::conflicts(&entry.name, prefix.trim_end_matches('/').as_bytes()) {
                return Err(Unsupported);
            }
            continue;
        }
        if let Some(target) = &entry.symbolic {
            if entry.name != head.as_bytes() || !target.starts_with(prefix.as_bytes()) {
                return Err(Unsupported);
            }
        }
        result.push(entry.clone());
    }
    Ok(result)
}

fn tracking(checkout: &Checkout, refs: &[Reference], name: &str) -> Result<Vec<Reference>, Error> {
    let result = tracking_entries(refs, name)?;
    let head = format!("refs/remotes/{name}/HEAD");
    // for-each-ref omits dangling HEADs. Neither inherit one under a
    // different name nor leave one behind when retiring this namespace.
    let common = open_dir(&checkout.layout().common).map_err(|_| Changed)?;
    if !result.iter().any(|entry| entry.name == head.as_bytes())
        && exists(&common, &head, Kind::File)?
    {
        return Err(Unsupported);
    }
    Ok(result)
}

fn inspect(checkout: &Checkout, version: &str, action: &Action) -> Result<Inputs, Error> {
    action.validate()?;
    root(checkout)?;
    let bytes = contents(checkout)?;
    let settings = Settings::read(checkout)?;
    let snap = control::current(checkout, version)?;
    if snap.operation != Some(Operation::None) {
        return Err(Busy);
    }
    let refs = snap.refs.ok_or(Unsupported)?;
    let name = action.name();
    let old = settings.remotes.get(name);
    let common = open_dir(&checkout.layout().common).map_err(|_| Changed)?;
    for candidate in [Some(name), action.destination()].into_iter().flatten() {
        if exists(&common, &format!("remotes/{candidate}"), Kind::File)?
            || exists(&common, &format!("branches/{candidate}"), Kind::File)?
        {
            return Err(Unsupported);
        }
    }
    if let Some(new) = action.destination() {
        let namespace = format!("refs/remotes/{new}");
        if settings
            .remotes
            .keys()
            .any(|other| branch::conflicts(other.as_bytes(), new.as_bytes()))
            || refs
                .iter()
                .any(|r| branch::conflicts(&r.name, namespace.as_bytes()))
            || !settings.affected(new).is_empty()
            || settings.default.as_deref() == Some(new)
        {
            return Err(Exists);
        }
        if new != name {
            tracking(checkout, &refs, new)?;
        }
    }
    if !matches!(action, Action::Add { .. }) {
        config::effective(checkout.selected(), old.ok_or(Changed)?)?;
    }
    settings.check_namespace(name)?;
    let tracking = tracking(checkout, &refs, name)?;
    if !tracking.is_empty() && !settings.fetched.contains(name) {
        return Err(Unsupported);
    }
    let mut branches = settings.affected(name);
    if matches!(action, Action::SetUrl { url, .. } if Some(url) == old.and_then(|r| r.url.as_ref()))
    {
        // A push-only edit cannot affect branches whose fetch remote
        // is overridden for pushes by pushRemote or remote.pushDefault.
        branches.retain(|branch| {
            let row = &settings.tracking[branch];
            row.push
                .as_ref()
                .or(settings.default.as_ref())
                .or(row.remote.as_ref())
                .is_some_and(|target| target == name)
        });
    }
    if settings.default.as_deref() == Some(name) {
        for branch in refs
            .iter()
            .filter_map(|r| r.name.strip_prefix(b"refs/heads/"))
        {
            let branch = std::str::from_utf8(branch).map_err(|_| Unsupported)?;
            if settings
                .tracking
                .get(branch)
                .is_none_or(|row| row.push.is_none())
            {
                branches.push(branch.to_owned());
            }
        }
        branches.sort();
        branches.dedup();
    }
    if branches.len() > 1024 || tracking.len() > 4096 {
        return Err(Unsupported);
    }
    let mut plan = Plan {
        branches,
        refs: Vec::new(),
        old_url: old.and_then(|r| r.url.clone()),
        old_push: old.and_then(|r| r.push.clone()),
        evidence: fingerprint((
            version,
            action,
            &checkout.layout().common,
            &bytes,
            &tracking,
        )),
    };
    if action.moves_tracking(&plan) {
        plan.refs = tracking
            .iter()
            .map(|r| String::from_utf8(r.name.clone()).map_err(|_| Unsupported))
            .collect::<Result<_, _>>()?;
    }
    if contents(checkout)? != bytes {
        return Err(Changed);
    }
    root(checkout)?;
    Ok(Inputs {
        plan,
        settings,
        bytes,
        tracking,
    })
}

pub fn preview(checkout: &Checkout, version: &str, action: &Action) -> Result<Plan, Error> {
    Ok(inspect(checkout, version, action)?.plan)
}

pub fn run(
    checkout: &Checkout,
    version: &str,
    action: &Action,
    expected: &str,
) -> Result<Outcome, Error> {
    let input = inspect(checkout, version, action)?;
    if input.plan.evidence() != expected {
        return Err(Changed);
    }
    publish::apply(checkout, version, action, &input)
}
