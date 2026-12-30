//! Fetch a single approved destination into a fresh object store. The
//! caller can review the exact tracking changes before any local write.
use super::{objects::check, Contact, Direction, Error, Scratch, Settings};
use crate::{checkout::Checkout, operation::branch};
use std::collections::BTreeMap;
use std::process::Command;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

mod incremental;
pub(crate) mod pack;
mod publish;
mod receive;
mod state;
pub(in crate::operation::remote) use publish::{check_removal, write_refs};
pub use state::{observe, Observations, Receipt};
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
    /// Fetch only proposes deletions on explicit prune.
    pub new: Option<String>,
}

/// Dropping an unapproved plan discards its objects. Neither the contact
/// nor a directory or credential is part of the public result.
pub struct Prepared {
    contact: Contact,
    scratch: Scratch,
    layout: crate::layout::Layout,
    receipt: Receipt,
    changes: Vec<Change>,
    incoming: Tips,
}

impl Prepared {
    pub fn changes(&self) -> &[Change] {
        &self.changes
    }

    pub fn heads(&self) -> usize {
        self.incoming.len()
    }

    /// Full refs/heads/* names, including tips that needed no local update.
    pub fn incoming(&self) -> &BTreeMap<String, String> {
        &self.incoming
    }

    pub fn receipt(&self) -> Receipt {
        self.receipt.clone()
    }
}

pub(in crate::operation::remote) struct GitlinkPack {
    pub(in crate::operation::remote) store: Scratch,
    hash: String,
}

impl GitlinkPack {
    pub(in crate::operation::remote) fn import(
        &self,
        checkout: &Checkout,
    ) -> Result<pack::Keep, Error> {
        pack::install(
            checkout,
            &self.store,
            &self.hash,
            Instant::now() + crate::cmd::GIT_TIMEOUT,
        )
    }
}

impl Contact {
    // The submodule owner rechecks its registration around this isolated
    // fetch. Never expose the parent repository or rely on its refspecs.
    pub(in crate::operation::remote) fn gitlink(
        &self,
        target: &str,
        cancelled: &AtomicBool,
    ) -> Result<GitlinkPack, Error> {
        self.gitlink_with(target, cancelled, Contact::command)
    }

    pub(in crate::operation::remote) fn gitlink_with(
        &self,
        target: &str,
        cancelled: &AtomicBool,
        command: impl FnOnce(&Contact, &Scratch) -> Result<Command, Error>,
    ) -> Result<GitlinkPack, Error> {
        let deadline = Instant::now() + crate::cmd::GIT_TIMEOUT;
        check(cancelled, deadline)?;
        let scratch = Scratch::new(self.width, cancelled)?;
        let git = command(self, &scratch)?;
        receive::heads(&scratch, git, self.width, cancelled, deadline)?;
        check(cancelled, deadline)?;
        let mut verify = scratch.git();
        verify.args(["cat-file", "-t", target]);
        if crate::trusted::run_until(verify, std::process::Stdio::null(), 32, cancelled, deadline)?
            != b"commit\n"
        {
            return Err(Unsupported);
        }
        let (store, hash) = super::objects::stage(
            &scratch,
            super::objects::Pack::Tip(target),
            self.width,
            cancelled,
            deadline,
        )?;
        Ok(GitlinkPack { store, hash })
    }
}

#[derive(Clone, Eq, PartialEq)]
struct Local {
    direct: Tips,
    head: Option<String>,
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
        let before = self.local(checkout, cancelled)?;
        let scratch = Scratch::new(self.width, cancelled)?;
        check(cancelled, deadline)?;
        self.verify(checkout, cancelled)?;
        let git = command(&self, &scratch)?;
        let incoming = receive::heads(&scratch, git, self.width, cancelled, deadline)?;
        check(cancelled, deadline)?;
        if self.local(checkout, cancelled)? != before {
            return Err(Changed);
        }
        let changes = before.changes(&self.name, &incoming, prune)?;
        check_spelling(checkout, &changes)?;
        let receipt = before.plan(&self, &changes)?;
        checkout.verify().map_err(|_| Changed)?;
        check(cancelled, deadline)?;
        Ok(Prepared {
            contact: self,
            scratch,
            layout: checkout.layout().clone(),
            receipt,
            changes,
            incoming: incoming
                .into_iter()
                .map(|(name, oid)| (format!("refs/heads/{name}"), oid))
                .collect(),
        })
    }

    fn local(&self, checkout: &Checkout, cancelled: &AtomicBool) -> Result<Local, Error> {
        self.verify(checkout, cancelled)?;
        let settings = Settings::read_with_cancel(checkout, cancelled)?;
        Local::read(checkout, &self.name, &settings)
    }
}

fn check_spelling(checkout: &Checkout, changes: &[Change]) -> Result<(), Error> {
    // The setting applies to the whole checkout. Query it at most once.
    if let Some(row) = changes.iter().find(|row| !unicode_normalization::is_nfc(&row.reference)) {
        if !branch::representable(checkout.selected(), &row.reference) {
            return Err(Unsupported);
        }
    }
    let common = keepdeck_fs::beneath::open_dir(&checkout.layout().common).map_err(|_| Changed)?;
    let names = changes.iter().filter(|row| row.new.is_some()).map(|row| row.reference.as_str());
    if !branch::exact_parent_set(&common, names) {
        return Err(Unsupported);
    }
    Ok(())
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
                .insert(branch::folded(short), full)
                .is_some_and(|prior| prior != full)
            {
                return Err(Unsupported);
            }
        }
        let mut changes = Vec::new();
        let mut bytes = 0;
        // A normalized directory's descendants are contiguous. Adjacent
        // rows expose any change of spelling without a quadratic scan.
        let mut previous: Option<&str> = None;
        for (key, full) in &names {
            if previous.is_some_and(|prior| branch::conflicts(prior.as_bytes(), full.as_bytes())) {
                return Err(Unsupported);
            }
            previous = Some(full);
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
