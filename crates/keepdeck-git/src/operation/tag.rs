//! Local tags under the caller's checkout and repository permits. A
//! future publication must bind to the direct object, even for nested tags.
mod object;

use super::{
    branch,
    control::{self, Outcome},
    exists, fingerprint, git, oid, plan, storage, Operation,
};
use crate::{
    checkout::Checkout,
    cmd, commit,
    refs::{self, transaction, Reference},
    snapshot::Snapshot,
    GitError,
};
use keepdeck_fs::beneath::{open_dir, Kind};
use object::Annotation;
use std::{fmt, time::Instant};
use Error::*;

#[derive(Clone, Eq, PartialEq, Hash)]
pub enum Action {
    Create {
        name: String,
        commit: String,
        message: Option<String>,
    },
    Delete {
        name: String,
        oid: String,
    },
}

#[derive(Clone, Eq, PartialEq, Hash)]
pub struct Tag {
    pub name: String,
    /// Exact object named by refs/tags/<name>. Use this for compare-and-swap.
    pub oid: String,
    pub commit: String,
    /// Raw UTF-8 annotation body, including trailing newlines, if any.
    pub message: Option<String>,
}

#[derive(Clone, Eq, PartialEq)]
pub struct Plan {
    pub tag: Tag,
    evidence: String,
}

impl Plan {
    pub fn evidence(&self) -> String {
        self.evidence.clone()
    }
}

// Neither the annotation nor the tagger belongs in diagnostics.
impl fmt::Debug for Tag {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Tag")
    }
}
impl fmt::Debug for Action {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Tag action")
    }
}
impl fmt::Debug for Plan {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Tag plan")
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    Changed,
    Busy,
    Unsupported,
    Unavailable,
    InvalidName,
    InvalidMessage,
    Exists,
    Identity,
    Signing,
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

impl From<transaction::Error> for Error {
    fn from(error: transaction::Error) -> Self {
        match error {
            transaction::Error::Refused => Changed,
            transaction::Error::Unsupported => Unsupported,
            _ => Unavailable,
        }
    }
}

fn current(checkout: &Checkout, version: &str) -> Result<Snapshot, Error> {
    if checkout.selected() != checkout.layout().root {
        return Err(Unsupported);
    }
    checkout.verify().map_err(|_| Changed)?;
    Ok(control::current(checkout, version)?)
}

fn find<'a>(refs: &'a [Reference], full: &str) -> Option<&'a Reference> {
    refs.iter().find(|r| r.name == full.as_bytes())
}

/// Read only the exact short tag name within the observed snapshot.
pub fn read(checkout: &Checkout, version: &str, name: &str) -> Result<Tag, Error> {
    let snap = current(checkout, version)?;
    let full = format!("refs/tags/{name}");
    let row = find(snap.refs.as_deref().ok_or(Unsupported)?, &full).ok_or(Changed)?;
    let tag = object::read(checkout.selected(), name, row)?;
    checkout.verify().map_err(|_| Changed)?;
    Ok(tag)
}

fn check_signing(checkout: &Checkout, annotated: bool) -> Result<(), Error> {
    for key in ["tag.gpgSign"]
        .into_iter()
        .chain(annotated.then_some("tag.forceSignAnnotated"))
    {
        match git(
            checkout.selected(),
            &[
                "config",
                "--includes",
                "--type=bool",
                "--default=false",
                "--get",
                key,
            ],
        )?
        .as_slice()
        {
            b"false\n" => (),
            b"true\n" => return Err(Signing),
            _ => return Err(Unsupported),
        }
    }
    Ok(())
}

fn inspect(
    checkout: &Checkout,
    version: &str,
    action: &Action,
    seconds: Option<u64>,
) -> Result<(Plan, Option<Annotation>), Error> {
    let snap = current(checkout, version)?;
    if snap.operation != Some(Operation::None) {
        return Err(Busy);
    }
    let dir = checkout.selected();
    let refs = snap.refs.as_deref().ok_or(Unsupported)?;
    let (Action::Create { name, .. } | Action::Delete { name, .. }) = action;
    branch::check_name(dir, name).map_err(|_| InvalidName)?;
    let full = format!("refs/tags/{name}");
    let (table, width) = storage(dir)?;
    if table || commit::hook(dir, "reference-transaction")? {
        return Err(Unsupported);
    }
    let common = open_dir(&checkout.layout().common).map_err(|_| Changed)?;
    exists(&common, "packed-refs", Kind::File).map_err(|_| Unsupported)?;
    exists(&common, &format!("logs/{full}"), Kind::File).map_err(|_| Unsupported)?;
    let loose = exists(&common, &full, Kind::File).map_err(|_| Unsupported)?;
    let conflicts = !branch::exact_parents(&common, &full)
        || refs.iter().any(|r| {
            r.name != full.as_bytes() && branch::conflicts(&r.name, full.as_bytes())
        });
    let mut annotation = None;
    let tag = match action {
        Action::Create {
            commit, message, ..
        } => {
            if loose || conflicts || find(refs, &full).is_some() {
                return Err(Exists);
            }
            if !branch::representable(dir, &full) {
                return Err(InvalidName);
            }
            check_signing(checkout, message.is_some())?;
            if oid(commit.as_bytes(), width).is_none()
                || commit.bytes().any(|b| b.is_ascii_uppercase())
            {
                return Err(Unsupported);
            }
            plan::check_history(checkout)?;
            if git(dir, &["cat-file", "-t", commit])? != b"commit\n"
                || !plan::reachable(
                    dir,
                    commit,
                    refs.iter()
                        .filter_map(|r| r.commit.as_deref())
                        .chain(snap.status.oid.as_deref()),
                )?
            {
                return Err(Unsupported);
            }
            let oid = if let Some(message) = message {
                let body = Annotation::new(dir, name, commit, message, seconds)?;
                let oid = body.hash(checkout, width, false)?;
                annotation = Some(body);
                oid
            } else {
                commit.clone()
            };
            Tag {
                name: name.clone(),
                oid,
                commit: commit.clone(),
                message: message.clone(),
            }
        }
        Action::Delete { oid, .. } => {
            let row = find(refs, &full).ok_or(Changed)?;
            if &row.oid != oid || conflicts {
                return Err(Changed);
            }
            control::check_symbolic_users(checkout, &full)?;
            object::read(dir, name, row)?
        }
    };
    checkout.verify().map_err(|_| Changed)?;
    let time = annotation.as_ref().map_or(0, |a| a.seconds);
    let proof = fingerprint((&checkout.layout().common, version, action, &tag, time));
    Ok((
        Plan {
            tag,
            evidence: format!("{time:016x}{proof:016x}"),
        },
        annotation,
    ))
}

pub fn preview(checkout: &Checkout, version: &str, action: &Action) -> Result<Plan, Error> {
    Ok(inspect(checkout, version, action, None)?.0)
}

pub fn run(
    checkout: &Checkout,
    version: &str,
    action: &Action,
    expected: &str,
) -> Result<Outcome, Error> {
    // Freeze the tagger time across confirmation. The proof covers it and
    // the object ID, so a change of identity cannot silently retag.
    let seconds =
        u64::from_str_radix(expected.get(..16).ok_or(Changed)?, 16).map_err(|_| Changed)?;
    let (plan, annotation) = inspect(checkout, version, action, Some(seconds))?;
    if plan.evidence != expected {
        return Err(Changed);
    }
    let tag = &plan.tag;
    if let Some(body) = annotation {
        if body.hash(checkout, tag.oid.len(), true)? != tag.oid {
            return Err(Changed);
        }
    }
    let full = format!("refs/tags/{}", tag.name);
    let edits = match action {
        Action::Create { .. } => format!("create {full} {}\n", tag.oid),
        Action::Delete { .. } => format!("delete {full} {}\n", tag.oid),
    };
    let acknowledged =
        transaction::write_checked(checkout, edits, Instant::now() + cmd::GIT_TIMEOUT, || {
            if inspect(checkout, version, action, Some(seconds))?.0 != plan {
                return Err(Changed);
            }
            Ok(())
        })?;
    let confirmed = || -> Result<(), Error> {
        checkout.verify().map_err(|_| Changed)?;
        let refs = refs::read(checkout.selected())?;
        let row = find(&refs, &full);
        match action {
            Action::Create { .. } => {
                if object::read(checkout.selected(), &tag.name, row.ok_or(Changed)?)? != *tag {
                    return Err(Changed);
                }
            }
            Action::Delete { .. } if row.is_none() => {
                let common = open_dir(&checkout.layout().common).map_err(|_| Changed)?;
                if exists(&common, &full, Kind::File)? {
                    return Err(Changed);
                }
            }
            _ => return Err(Changed),
        }
        checkout.verify().map_err(|_| Changed)
    };
    Ok(if acknowledged && confirmed().is_ok() {
        Outcome::Completed
    } else {
        Outcome::Unknown
    })
}
