//! Two separate approvals. Inspect the push destination once, then let the
//! caller journal the exact lease before consuming a one-use publication.
//! Neither operation takes repository locks while waiting for the peer.
use super::{objects, Contact, Direction, Error as ContactError, Scratch};
use crate::{
    checkout::Checkout,
    cmd, commit,
    layout::Layout,
    operation::{self, tag},
};
use std::{
    process::Command,
    sync::atomic::{AtomicBool, Ordering},
};
use ContactError::*;
use Error::*;

#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TagAction {
    Publish,
    Delete,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    Contact(ContactError),
    AlreadyCurrent,
    Missing,
    Mismatch,
    Hooks,
    Signing,
}

impl From<ContactError> for Error {
    fn from(error: ContactError) -> Self {
        Self::Contact(error)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Outcome {
    Completed,
    Rejected,
    /// The peer may have changed. Reconcile via a separately authorized
    /// inspection of this push destination. Never retry this approval.
    Unknown,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Receipt {
    pub destination: String,
    pub reference: String,
    pub before: Option<String>,
    pub after: Option<String>,
}

pub struct Prepared {
    contact: Contact,
    layout: Layout,
    version: String,
    scratch: Scratch,
    receipt: Receipt,
}

fn check_cancelled(cancelled: &AtomicBool) -> Result<(), Error> {
    if cancelled.load(Ordering::Acquire) {
        return Err(Cancelled.into());
    }
    Ok(())
}

fn policy(checkout: &Checkout) -> Result<(), Error> {
    let dir = checkout.selected();
    if commit::hook(dir, "pre-push").map_err(|_| Hooks)? {
        return Err(Hooks);
    }
    // "if-asked" must also fail closed: the peer may ask for a signature.
    if operation::git(
        dir,
        &[
            "config",
            "--includes",
            "--type=bool",
            "--default=false",
            "--get",
            "push.gpgSign",
        ],
    )
    .map_err(|_| Signing)?
        != b"false\n"
    {
        return Err(Signing);
    }
    Ok(())
}

fn check_tag(checkout: &Checkout, version: &str, name: &str, oid: &str) -> Result<(), Error> {
    let local = tag::read(checkout, version, name).map_err(|error| match error {
        tag::Error::Changed => Changed,
        tag::Error::Unavailable => Unavailable,
        _ => Unsupported,
    })?;
    if local.oid != oid {
        return Err(Changed.into());
    }
    Ok(())
}

impl Contact {
    pub fn prepare_tag(
        self,
        checkout: &Checkout,
        version: &str,
        name: &str,
        oid: &str,
        action: TagAction,
        cancelled: &AtomicBool,
    ) -> Result<Prepared, Error> {
        self.prepare_tag_with(
            checkout,
            (version, name, oid),
            action,
            cancelled,
            Contact::command,
        )
    }

    fn prepare_tag_with(
        self,
        checkout: &Checkout,
        (version, name, oid): (&str, &str, &str),
        action: TagAction,
        cancelled: &AtomicBool,
        command: impl FnOnce(&Self, &Scratch) -> Result<Command, ContactError>,
    ) -> Result<Prepared, Error> {
        check_cancelled(cancelled)?;
        if self.direction != Direction::Push {
            return Err(Unsupported.into());
        }
        let reference = format!("refs/tags/{name}");
        if reference.len() > 4096 || name.chars().any(char::is_control) {
            return Err(Unsupported.into());
        }
        check_tag(checkout, version, name, oid)?;
        policy(checkout)?;
        let mut tips = self.inspect_with(checkout, cancelled, command)?;
        let before = tips.remove(&reference);
        let after = match (action, before.as_deref()) {
            (_, Some(actual)) if actual != oid => return Err(Mismatch),
            (TagAction::Publish, Some(_)) => return Err(AlreadyCurrent),
            (TagAction::Delete, None) => return Err(Missing),
            (TagAction::Publish, None) => Some(oid.to_owned()),
            (TagAction::Delete, Some(_)) => None,
        };
        let receipt = Receipt {
            destination: self.evidence(),
            reference,
            before,
            after,
        };
        let scratch = match &receipt.after {
            Some(tip) => objects::outgoing(checkout, tip, self.width, cancelled)?,
            None => Scratch::new(self.width, cancelled).map_err(ContactError::from)?,
        };
        let plan = Prepared {
            contact: self,
            layout: checkout.layout().clone(),
            version: version.into(),
            scratch,
            receipt,
        };
        plan.verify(checkout)?;
        check_cancelled(cancelled)?;
        Ok(plan)
    }
}

impl Prepared {
    pub fn receipt(&self) -> Receipt {
        self.receipt.clone()
    }

    /// Local check for use under the caller's repository permits before
    /// recording intent. No credential lookup or network operation.
    pub fn verify(&self, checkout: &Checkout) -> Result<(), Error> {
        if checkout.layout() != &self.layout {
            return Err(Changed.into());
        }
        let r = &self.receipt;
        let name = r.reference.strip_prefix("refs/tags/").ok_or(Unsupported)?;
        let oid = r
            .after
            .as_deref()
            .or(r.before.as_deref())
            .ok_or(Unsupported)?;
        check_tag(checkout, &self.version, name, oid)?;
        policy(checkout)?;
        self.contact.verify(checkout)?;
        Ok(())
    }

    pub fn publish(self, checkout: &Checkout, cancelled: &AtomicBool) -> Result<Outcome, Error> {
        self.publish_with(checkout, cancelled, Contact::command)
    }

    fn publish_with(
        self,
        checkout: &Checkout,
        cancelled: &AtomicBool,
        command: impl FnOnce(&Contact, &Scratch) -> Result<Command, ContactError>,
    ) -> Result<Outcome, Error> {
        check_cancelled(cancelled)?;
        self.verify(checkout)?;
        let git = command(&self.contact, &self.scratch)?;
        check_cancelled(cancelled)?;
        Ok(send(git, &self.receipt, cancelled))
    }
}

// One fully-qualified destination and one explicit old OID (empty for
// creation). A lease permits rewriting history, so a branch planner must
// establish fast-forward or separate force consent before calling this.
fn send(mut git: Command, receipt: &Receipt, cancelled: &AtomicBool) -> Outcome {
    let reference = &receipt.reference;
    let old = receipt.before.as_deref().unwrap_or("");
    let new = receipt.after.as_deref().unwrap_or("");
    git.args([
        "-c",
        "pack.threads=1",
        "-c",
        "pack.windowMemory=32m",
        "push",
        "--porcelain",
        "--no-follow-tags",
        "--no-signed",
        "--recurse-submodules=no",
        "--no-thin",
    ])
    .arg(format!("--force-with-lease={reference}:{old}"))
    .arg("peer")
    .arg(format!("{new}:{reference}"));
    match cmd::push_reply(git, cancelled) {
        Some((success, bytes)) => outcome(receipt, success, &bytes),
        None => Outcome::Unknown,
    }
}

// Git can report '=' despite a stale lease. A generic '!' can mean that
// receive-pack did not report status. Require one complete matching record.
fn outcome(receipt: &Receipt, success: bool, bytes: &[u8]) -> Outcome {
    let Some(body) = bytes.strip_suffix(b"\nDone\n") else {
        return Outcome::Unknown;
    };
    let mut lines = body.split(|b| *b == b'\n');
    let (Some(to), Some(row), None) = (lines.next(), lines.next(), lines.next()) else {
        return Outcome::Unknown;
    };
    if !to.starts_with(b"To ") {
        return Outcome::Unknown;
    }
    let mut fields = row.splitn(3, |b| *b == b'\t');
    let (Some(flag), Some(pair), Some(status)) = (fields.next(), fields.next(), fields.next())
    else {
        return Outcome::Unknown;
    };
    let source = receipt.after.as_deref().unwrap_or("");
    if pair != format!("{source}:{}", receipt.reference).as_bytes()
        && !(source.is_empty()
            && flag == b"!"
            && pair == format!("(delete):{}", receipt.reference).as_bytes())
    {
        return Outcome::Unknown;
    }
    match (success, flag, &receipt.before, &receipt.after) {
        (true, b"*", None, Some(_))
        | (true, b"-", Some(_), None)
        | (true, b" " | b"+", Some(_), Some(_)) => Outcome::Completed,
        (false, b"!", _, _)
            if status.starts_with(b"[rejected]") || status.starts_with(b"[remote rejected]") =>
        {
            Outcome::Rejected
        }
        _ => Outcome::Unknown,
    }
}
