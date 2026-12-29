//! Fetch a single approved destination into a fresh object store. The
//! caller can review the exact tracking changes before any local write.
use super::{Contact, Direction, Error, Scratch, Settings};
use crate::{
    checkout::Checkout,
    operation::{branch, marker, remote::tracking},
    refs,
};
use keepdeck_fs::beneath::open_dir;
use std::collections::BTreeMap;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

mod receive;
#[cfg(test)]
mod tests;

use Error::*;

const MAX_REFS: usize = 4096;
const MAX_BYTES: usize = 1024 * 1024;
type Tips = BTreeMap<String, String>;

#[derive(PartialEq, Eq)]
pub struct Change {
    pub reference: String,
    pub old: Option<String>,
    /// None is a proposed deletion, only produced on explicit prune.
    pub new: Option<String>,
}

/// Dropping an unapproved plan discards its objects. Neither the contact
/// nor a directory or credential is part of the public result.
pub struct Prepared {
    _contact: Contact,
    _scratch: Scratch,
    changes: Vec<Change>,
    heads: usize,
}

impl Prepared {
    pub fn changes(&self) -> &[Change] {
        &self.changes
    }

    pub fn heads(&self) -> usize {
        self.heads
    }
}

#[derive(Eq, PartialEq)]
struct Local {
    direct: Tips,
    head: Option<String>,
}

fn check(cancelled: &AtomicBool, deadline: Instant) -> Result<(), Error> {
    if cancelled.load(Ordering::Acquire) {
        return Err(Cancelled);
    }
    if Instant::now() >= deadline {
        return Err(Timeout);
    }
    Ok(())
}

impl Contact {
    /// Consume the caller's single approved fetch contact. There is no
    /// preceding ls-remote that could describe a different set of heads.
    pub fn fetch(
        self,
        checkout: &Checkout,
        prune: bool,
        cancelled: &AtomicBool,
    ) -> Result<Prepared, Error> {
        self.prepare(checkout, prune, cancelled, Contact::command)
    }

    fn prepare(
        self,
        checkout: &Checkout,
        prune: bool,
        cancelled: &AtomicBool,
        command: impl FnOnce(&Contact, &Scratch) -> Result<Command, Error>,
    ) -> Result<Prepared, Error> {
        if self.direction != Direction::Fetch {
            return Err(Unsupported);
        }
        let deadline = Instant::now() + crate::cmd::GIT_TIMEOUT;
        check(cancelled, deadline)?;
        let before = self.local(checkout)?;
        let scratch = Scratch::new(self.width, cancelled)?;
        check(cancelled, deadline)?;
        self.verify(checkout)?;
        let git = command(&self, &scratch)?;
        let incoming = receive::heads(&scratch, git, self.width, cancelled, deadline)?;
        check(cancelled, deadline)?;
        if self.local(checkout)? != before {
            return Err(Changed);
        }
        let changes = before.changes(&self.name, &incoming, prune)?;
        // for-each-ref omits dangling symbolic refs. Inspect every
        // destination under the actual common directory, without links.
        let common = open_dir(&checkout.layout().common).map_err(|_| Changed)?;
        for change in &changes {
            check(cancelled, deadline)?;
            if let Some(raw) = marker(&common, &change.reference, 128).map_err(|_| Unsupported)? {
                let oid = raw.strip_suffix(b"\n").unwrap_or(&raw);
                if change.old.as_ref().map(|id| id.as_bytes()) != Some(oid) {
                    return Err(Unsupported);
                }
            }
        }
        checkout.verify().map_err(|_| Changed)?;
        check(cancelled, deadline)?;
        Ok(Prepared {
            _contact: self,
            _scratch: scratch,
            changes,
            heads: incoming.len(),
        })
    }

    fn local(&self, checkout: &Checkout) -> Result<Local, Error> {
        self.verify(checkout)?;
        let name = &self.name;
        if Settings::read(checkout)?
            .remotes
            .keys()
            .any(|other| other != name && branch::conflicts(other.as_bytes(), name.as_bytes()))
        {
            return Err(Unsupported);
        }
        let refs = refs::read(checkout.selected()).map_err(|_| Unavailable)?;
        let rows = tracking(checkout, &refs, name)?;
        let mut direct = Tips::new();
        let mut head = None;
        let mut bytes = 0;
        for row in rows {
            let full = String::from_utf8(row.name).map_err(|_| Unsupported)?;
            if let Some(target) = row.symbolic {
                head = Some(String::from_utf8(target).map_err(|_| Unsupported)?);
                continue;
            }
            bytes += full.len() + row.oid.len();
            if direct.len() >= MAX_REFS || bytes > MAX_BYTES || full.len() > 4096 {
                return Err(Limit);
            }
            if direct.insert(full, row.oid).is_some() {
                return Err(Unsupported);
            }
        }
        Ok(Local { direct, head })
    }
}

impl Local {
    fn changes(&self, remote: &str, incoming: &Tips, prune: bool) -> Result<Vec<Change>, Error> {
        if prune && incoming.is_empty() && !self.direct.is_empty() {
            // A server hiding all its branches looks just like an empty one.
            return Err(Unsupported);
        }
        let prefix = format!("refs/remotes/{remote}/");
        let mut desired = Tips::new();
        for (branch, id) in incoming {
            let full = format!("{prefix}{branch}");
            if full.len() > 4096 {
                return Err(Limit);
            }
            desired.insert(full, id.clone());
        }
        if prune
            && self
                .head
                .as_ref()
                .is_some_and(|target| !desired.contains_key(target))
        {
            return Err(PruneHead);
        }
        // Reject case aliases and file/directory conflicts even across
        // a proposed removal and creation in the same ref transaction.
        let mut names = BTreeMap::new();
        for full in self.direct.keys().chain(desired.keys()) {
            let short = full.strip_prefix(&prefix).ok_or(Unsupported)?;
            if branch::conflicts(short.as_bytes(), b"HEAD") {
                return Err(Unsupported);
            }
            if names
                .insert(short.to_lowercase(), full)
                .is_some_and(|prior| prior != full)
            {
                return Err(Unsupported);
            }
        }
        let mut changes = Vec::new();
        let mut bytes = 0;
        for (key, full) in &names {
            let child = format!("{key}/");
            if names
                .range(child.clone()..)
                .next()
                .is_some_and(|(k, _)| k.starts_with(&child))
            {
                return Err(Unsupported);
            }
            let old = self.direct.get(*full);
            let new = desired.get(*full);
            if old == new || (!prune && new.is_none()) {
                continue;
            }
            bytes += full.len() + old.map_or(0, String::len) + new.map_or(0, String::len);
            if changes.len() >= MAX_REFS || bytes > MAX_BYTES {
                return Err(Limit);
            }
            changes.push(Change {
                reference: (*full).clone(),
                old: old.cloned(),
                new: new.cloned(),
            });
        }
        Ok(changes)
    }
}
