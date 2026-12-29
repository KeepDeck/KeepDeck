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

fn registration(c: &Checkout, path: &[u8]) -> Result<Option<Registration>, Error> {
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
    if local.get("url").is_some_and(|u| *u != url)
        || local.get("active").is_some_and(|v| *v != "true")
    {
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
    if submodule::links(c, None)?.get(&selection.path) != Some(&selection.index) {
        return Err(Changed);
    }
    registration(c, &selection.path)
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
    let registration = parent(c, version, &selection)?;
    let child = submodule::child(c, &selection.path)?.ok_or(Changed)?;
    let child_version = clean(&child, selection.current.as_deref())?;
    if selection
        .current
        .as_ref()
        .is_none_or(|oid| oid.len() != selection.index.len())
    {
        return Err(Unsupported);
    }
    if !operation::git(child.selected(), &["cat-file", "-t", &selection.index])
        .is_ok_and(|v| v == b"commit\n")
    {
        return Err(Missing);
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
        let current = submodule::child(c, &self.selection.path)?.ok_or(Changed)?;
        self.child.verify().map_err(|_| Changed)?;
        if current.layout() != self.child.layout()
            || clean(&self.child, self.selection.current.as_deref())? != self.child_version
        {
            return Err(Changed);
        }
        head.verify()?;
        lock.owned()?;
        Ok(branch::detach_gitlink(
            &self.child,
            &self.child_version,
            &self.selection.index,
        )?)
    }
}
