//! Move just the checkout named by a stage-zero gitlink. Never use
//! "submodule update" with repository-selected commands or transports.
use super::{branch, config};
use crate::{
    checkout::Checkout,
    guard, index,
    operation::{self, control::Outcome, Operation},
    snapshot,
    submodule::{self, Error as ReadError},
    GitError,
};
use keepdeck_fs::beneath::open_dir;
use std::collections::BTreeMap;
use Error::*;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Error {
    Changed,
    Busy,
    Dirty,
    Unsupported,
    Unavailable,
    Missing,
    Transport(connection::Error),
}

impl From<GitError> for Error {
    fn from(_: GitError) -> Self {
        Unavailable
    }
}
impl From<index::Error> for Error {
    fn from(error: index::Error) -> Self {
        match error {
            index::Error::Busy => Busy,
            index::Error::Changed => Changed,
            _ => Unsupported,
        }
    }
}
impl From<ReadError> for Error {
    fn from(error: ReadError) -> Self {
        match error {
            ReadError::Changed => Changed,
            ReadError::Unavailable => Unavailable,
            _ => Unsupported,
        }
    }
}
impl From<branch::Error> for Error {
    fn from(error: branch::Error) -> Self {
        match error {
            branch::Error::Changed => Changed,
            branch::Error::Dirty => Dirty,
            branch::Error::Busy => Busy,
            branch::Error::Unavailable => Unavailable,
            _ => Unsupported,
        }
    }
}

#[derive(Clone, Eq, PartialEq)]
pub struct Selection {
    pub path: Vec<u8>,
    pub index: String,
    pub current: Option<String>,
}

#[derive(Eq, PartialEq)]
struct Registration {
    name: String,
    url: String,
    registered: bool,
    fingerprint: u64,
}

fn config_rows(c: &Checkout, args: &[&str]) -> Result<Vec<u8>, Error> {
    let output = guard::read(c.selected(), args, 1024 * 1024)?;
    if output.truncated {
        return Err(Unsupported);
    }
    Ok(output.bytes)
}

fn settings<'a>(raw: &'a [u8], name: &str) -> Result<BTreeMap<&'a str, &'a str>, Error> {
    let mut result = BTreeMap::new();
    let prefix = format!("submodule.{name}.");
    for row in std::str::from_utf8(raw)
        .map_err(|_| Unsupported)?
        .split_terminator('\0')
    {
        let (key, value) = row.split_once('\n').unwrap_or((row, ""));
        if let Some(key) = key.strip_prefix(&prefix) {
            if result.insert(key, value).is_some() {
                return Err(Unsupported);
            }
        }
    }
    if result.get("update").is_some_and(|s| *s != "checkout") {
        return Err(Unsupported);
    }
    Ok(result)
}

// Git init resolves a relative declaration against the current branch's
// fetch remote, treating the repository name as a directory. Only compare
// this result with an existing registration. It never authorizes contact.
fn registered_relative(
    c: &Checkout,
    branch: Option<&[u8]>,
    declared: &str,
    registered: &str,
) -> Result<bool, Error> {
    if !declared.starts_with("../") && !declared.starts_with("./") {
        return Ok(false);
    }
    let settings = config::Settings::read(c)?;
    let remote = branch
        .map(std::str::from_utf8)
        .transpose()
        .map_err(|_| Unsupported)?
        .and_then(|name| settings.tracking.get(name))
        .and_then(|info| info.remote.as_deref())
        .unwrap_or("origin");
    let base = settings
        .remotes
        .get(remote)
        .and_then(|info| info.url.as_deref())
        .ok_or(Unsupported)?;
    let base = base.strip_suffix('/').unwrap_or(base);
    let path = if base.starts_with("git@") {
        base.split_once(':')
    } else {
        base.split_once("://")
            .and_then(|(_, rest)| rest.split_once('/'))
    };
    let (_, mut path) = path.ok_or(Unsupported)?;
    let prefix = &base[..base.len() - path.len()];
    let mut tail = declared;
    while let Some((part, rest)) = tail.split_once('/') {
        match part {
            "." => (),
            ".." if !path.is_empty() => path = path.rsplit_once('/').map_or("", |(dir, _)| dir),
            ".." => return Err(Unsupported),
            _ => break,
        }
        tail = rest;
    }
    let separator = if path.is_empty() { "" } else { "/" };
    let resolved = format!("{prefix}{path}{separator}{tail}");
    Ok(!tail.is_empty() && config::valid_url(&resolved) && registered == resolved)
}

fn registration(
    c: &Checkout,
    path: &[u8],
    branch: Option<&[u8]>,
) -> Result<Option<Registration>, Error> {
    let root = open_dir(c.selected()).map_err(|_| Changed)?;
    let Some(file) = operation::marker(&root, ".gitmodules", 1024 * 1024)? else {
        return Ok(None);
    };
    let staged = config_rows(c, &["cat-file", "blob", ":.gitmodules"])?;
    if staged != file {
        return Err(Changed);
    }
    let modules = config_rows(
        c,
        &[
            "config",
            "--no-includes",
            "--blob=:.gitmodules",
            "-z",
            "--list",
        ],
    )?;
    let mut names = std::str::from_utf8(&modules)
        .map_err(|_| Unsupported)?
        .split_terminator('\0')
        .filter_map(|row| {
            let (k, v) = row.split_once('\n')?;
            let name = k.strip_prefix("submodule.")?.strip_suffix(".path")?;
            (v.as_bytes() == path).then_some(name)
        });
    let name = names.next().ok_or(Unsupported)?;
    if !config::valid_name(name) || names.next().is_some() {
        return Err(Unsupported);
    }
    let declared = settings(&modules, name)?;
    let url = *declared.get("url").ok_or(Unsupported)?;
    let config = config_rows(c, &["config", "--includes", "-z", "--list"])?;
    let local = settings(&config, name)?;
    if let Some(&registered) = local.get("url") {
        if registered != url && !registered_relative(c, branch, url, registered)? {
            return Err(Unsupported);
        }
    }
    if local.get("active").is_some_and(|v| *v != "true") {
        return Err(Unsupported);
    }
    Ok(Some(Registration {
        name: name.into(),
        url: url.into(),
        registered: local.contains_key("url"),
        fingerprint: operation::fingerprint((&config, &modules)),
    }))
}

pub struct Plan {
    version: String,
    selection: Selection,
    registration: Option<Registration>,
    child: Checkout,
    child_version: String,
}

fn parent(
    c: &Checkout,
    version: &str,
    selection: &Selection,
) -> Result<Option<Registration>, Error> {
    if c.selected() != c.layout().root {
        return Err(Unsupported);
    }
    index::validate_paths(std::slice::from_ref(&selection.path))?;
    let snap = submodule::current(c, version)?;
    if snap.operation != Some(Operation::None)
        || snap
            .status
            .entries
            .iter()
            .any(|e| matches!(e.kind, crate::status::StatusKind::Unmerged(_)))
    {
        return Err(Busy);
    }
    let links = submodule::links(c, None)?;
    if links.get(&selection.path).and_then(|slots| slots[0].as_ref()) != Some(&selection.index) {
        return Err(Changed);
    }
    registration(c, &selection.path, snap.status.branch.as_deref())
}

fn clean(child: &Checkout, expected: Option<&str>) -> Result<String, Error> {
    let observed = snapshot::read_for_index(child).map_err(|_| Changed)?;
    if observed.status.oid.as_deref() != expected {
        return Err(Changed);
    }
    if observed.status.oid.is_none() {
        return Err(Unsupported);
    }
    if !observed.status.entries.is_empty() {
        return Err(Dirty);
    }
    if observed.operation != Some(Operation::None) || observed.status.submodules_unchecked {
        return Err(Unsupported);
    }
    Ok(observed.version)
}

pub fn preview(c: &Checkout, version: &str, selection: Selection) -> Result<Plan, Error> {
    let plan = pin(c, version, selection)?;
    if !plan.available() {
        return Err(Missing);
    }
    Ok(plan)
}

fn pin(c: &Checkout, version: &str, selection: Selection) -> Result<Plan, Error> {
    let registration = parent(c, version, &selection)?;
    let child = submodule::child(c, &selection.path)?.ok_or(Changed)?;
    let child_version = clean(&child, selection.current.as_deref())?;
    // Matching the indexed commit does not authorize detaching its branch.
    if selection.current.as_ref() == Some(&selection.index) {
        return Err(Unsupported);
    }
    if selection
        .current
        .as_ref()
        .is_none_or(|oid| oid.len() != selection.index.len())
    {
        return Err(Unsupported);
    }
    Ok(Plan {
        version: version.into(),
        selection,
        registration,
        child,
        child_version,
    })
}

impl Plan {
    fn available(&self) -> bool {
        operation::git(
            self.child.selected(),
            &["cat-file", "-t", &self.selection.index],
        )
        .is_ok_and(|v| v == b"commit\n")
    }

    pub fn checkout(&self) -> &Checkout {
        &self.child
    }

    /// The caller holds both repository permits. A new child HEAD must
    /// invalidate the plan even if parent status still reports SC..
    pub fn publish(self, c: &Checkout) -> Result<Outcome, Error> {
        let private = open_dir(&c.layout().private).map_err(|_| Changed)?;
        let lock = index::FileLock::index(&private)?;
        let base = index::Base::read(c)?;
        let mut head = index::Head::acquire(&base)?;
        if parent(c, &self.version, &self.selection)? != self.registration {
            return Err(Changed);
        }
        self.verify_child(c)?;
        head.verify()?;
        lock.owned()?;
        self.detach()
    }

    fn verify_child(&self, c: &Checkout) -> Result<(), Error> {
        let current = submodule::child(c, &self.selection.path)?.ok_or(Changed)?;
        self.child.verify().map_err(|_| Changed)?;
        if current.layout() != self.child.layout()
            || clean(&self.child, self.selection.current.as_deref())? != self.child_version
        {
            return Err(Changed);
        }
        Ok(())
    }

    fn detach(&self) -> Result<Outcome, Error> {
        Ok(branch::detach_gitlink(
            &self.child,
            &self.child_version,
            &self.selection.index,
        )?)
    }
}

use super::connection::{self, fetch::GitlinkPack, Access, Contact, Direction};
use std::sync::atomic::{AtomicBool, Ordering};
mod init;
#[cfg(test)]
mod tests;

impl From<connection::Error> for Error {
    fn from(error: connection::Error) -> Self {
        Self::Transport(error)
    }
}

impl From<super::Error> for Error {
    fn from(error: super::Error) -> Self {
        match error {
            super::Error::Changed => Changed,
            super::Error::Busy => Busy,
            super::Error::Unavailable => Unavailable,
            _ => Unsupported,
        }
    }
}

pub struct Download {
    version: String,
    selection: Selection,
    registration: Registration,
    contact: Contact,
    access: Access,
    target: Target,
}

enum Target {
    Init(init::Destination),
    Update(Box<Plan>),
}

fn network_config(c: &Checkout, url: &str, child: bool) -> Result<(), Error> {
    let raw = config_rows(c, &["config", "--includes", "-z", "--list"])?;
    for item in std::str::from_utf8(&raw)
        .map_err(|_| Unsupported)?
        .split_terminator('\0')
    {
        let (key, value) = item.split_once('\n').unwrap_or((item, ""));
        if key.starts_with("url.") || (child && key == "remote.origin.url" && value != url) {
            return Err(Unsupported);
        }
    }
    Ok(())
}

pub fn contact(
    c: &Checkout,
    version: &str,
    selection: Selection,
    requested: Option<Access>,
) -> Result<Download, Error> {
    let registration = parent(c, version, &selection)?.ok_or(Unsupported)?;
    let url = &registration.url;
    network_config(c, url, false)?;
    let access = requested.unwrap_or(if url.starts_with("https://") {
        Access::Anonymous
    } else {
        Access::SshAgent
    });
    let contact = Contact::endpoint(
        c,
        registration.name.clone(),
        url.clone(),
        Direction::Fetch,
        access,
        &AtomicBool::new(false),
    )?;
    let target = if selection.current.is_none() {
        Target::Init(init::Destination::inspect(c, &selection, &registration)?)
    } else {
        let plan = pin(c, version, selection.clone())?;
        if plan.available() {
            return Err(Changed);
        }
        // A checkout the detach guard cannot identify must not trigger a download.
        branch::worktrees::check_gitlink(plan.checkout())?;
        network_config(plan.checkout(), url, true)?;
        Target::Update(Box::new(plan))
    };
    Ok(Download {
        version: version.into(),
        selection,
        registration,
        contact,
        access,
        target,
    })
}

impl Download {
    pub fn endpoint(&self) -> (&str, Access) {
        (self.contact.address(), self.access)
    }

    fn verify(&self, c: &Checkout) -> Result<(), Error> {
        c.verify().map_err(|_| Changed)?;
        if parent(c, &self.version, &self.selection)?.as_ref() != Some(&self.registration) {
            return Err(Changed);
        }
        match &self.target {
            Target::Init(dest) => dest.verify(c, &self.selection),
            Target::Update(plan) => {
                network_config(plan.checkout(), self.contact.address(), true)?;
                plan.verify_child(c)
            }
        }
    }

    /// The caller consumes a one-shot approval before this contact, then
    /// releases the result unless a second approval authorizes publication.
    pub fn fetch(self, c: &Checkout, cancelled: &AtomicBool) -> Result<Prepared, Error> {
        self.fetch_with(c, cancelled, Contact::gitlink)
    }

    fn fetch_with(
        self,
        c: &Checkout,
        cancelled: &AtomicBool,
        receive: impl FnOnce(&Contact, &str, &AtomicBool) -> Result<GitlinkPack, connection::Error>,
    ) -> Result<Prepared, Error> {
        self.verify(c)?;
        let pack = receive(&self.contact, &self.selection.index, cancelled)?;
        if let Target::Init(dest) = &self.target {
            dest.stage(
                c,
                &pack,
                &self.selection.index,
                self.contact.address(),
                cancelled,
            )?;
        }
        self.verify(c)?;
        if cancelled.load(Ordering::Acquire) {
            return Err(Transport(connection::Error::Cancelled));
        }
        Ok(Prepared {
            request: self,
            pack,
        })
    }
}

pub struct Prepared {
    request: Download,
    pack: GitlinkPack,
}

impl Prepared {
    pub fn checkout(&self) -> Option<&Checkout> {
        match &self.request.target {
            Target::Update(plan) => Some(plan.checkout()),
            Target::Init(_) => None,
        }
    }

    pub fn publish(self, c: &Checkout) -> Result<Outcome, Error> {
        let private = open_dir(&c.layout().private).map_err(|_| Changed)?;
        let lock = index::FileLock::index(&private)?;
        let base = index::Base::read(c)?;
        let mut head = index::Head::acquire(&base)?;
        let request = self.request;
        request.verify(c)?;
        head.verify()?;
        lock.owned()?;
        match &request.target {
            Target::Update(plan) => {
                let _keep = self.pack.import(plan.checkout())?;
                request.verify(c)?;
                head.verify()?;
                lock.owned()?;
                plan.detach()
            }
            Target::Init(dest) => {
                let name = &request.registration.name;
                let cfg = super::publish::prepare(c, &super::contents(c)?, |edit| {
                    edit(&[&format!("submodule.{name}.url"), request.contact.address()])?;
                    edit(&[&format!("submodule.{name}.active"), "true"])
                })?;
                request.verify(c)?;
                head.verify()?;
                lock.owned()?;
                dest.publish(c, &request.selection, cfg)
            }
        }
    }
}
