//! Two separate approvals. Inspect the push destination once, then let the
//! caller journal the exact lease before consuming a one-use publication.
//! Neither operation takes repository locks while waiting for the peer.
use super::{objects, Contact, Direction, Error as ContactError, Scratch};
use crate::{
    checkout::Checkout,
    cmd, commit,
    layout::Layout,
    operation::{self, remote::upstream, tag},
    refs::Reference,
};
use std::{
    process::Command,
    sync::atomic::{AtomicBool, Ordering},
};
use ContactError::*;
use Error::*;

mod branch;
mod history;
pub use branch::{Branch, BranchPlan, Intent};
pub use history::{BranchError, History};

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
    local_branch: Option<String>,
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

enum Request<'a> {
    Tag(&'a str, TagAction),
    DeleteBranch(&'a str),
}

impl Contact {
    fn check_source(
        &self,
        checkout: &Checkout,
        version: &str,
        reference: &str,
        oid: &str,
    ) -> Result<(), Error> {
        if let Some(name) = reference.strip_prefix("refs/tags/") {
            check_tag(checkout, version, name, oid)?;
        } else {
            upstream::check_tracking(checkout, version, &self.name, reference, oid)
                .map_err(ContactError::from)?;
        }
        policy(checkout)
    }

    pub fn prepare_tag(
        self,
        checkout: &Checkout,
        version: &str,
        name: &str,
        oid: &str,
        action: TagAction,
        cancelled: &AtomicBool,
    ) -> Result<Prepared, Error> {
        self.prepare_with(
            checkout,
            version,
            oid,
            Request::Tag(name, action),
            cancelled,
            Contact::command,
        )
    }

    /// Delete only an ordinary, direct refs/heads/* on the approved push
    /// destination. The lease protects its OID, not its type. A server may
    /// hide symbolic refs or change the type after inspection.
    pub fn prepare_branch_delete(
        self,
        checkout: &Checkout,
        version: &str,
        merge: &str,
        expected_oid: &str,
        cancelled: &AtomicBool,
    ) -> Result<Prepared, Error> {
        self.prepare_with(
            checkout,
            version,
            expected_oid,
            Request::DeleteBranch(merge),
            cancelled,
            Contact::command,
        )
    }

    fn prepare_with(
        self,
        checkout: &Checkout,
        version: &str,
        oid: &str,
        request: Request<'_>,
        cancelled: &AtomicBool,
        command: impl FnOnce(&Self, &Scratch) -> Result<Command, ContactError>,
    ) -> Result<Prepared, Error> {
        check_cancelled(cancelled)?;
        if self.direction != Direction::Push {
            return Err(Unsupported.into());
        }
        let reference = match request {
            Request::Tag(name, _) => format!("refs/tags/{name}"),
            Request::DeleteBranch(merge) if merge.starts_with("refs/heads/") => merge.to_owned(),
            Request::DeleteBranch(_) => return Err(Unsupported.into()),
        };
        if reference.len() > 4096 || reference.chars().any(char::is_control) {
            return Err(Unsupported.into());
        }
        self.check_source(checkout, version, &reference, oid)?;
        let mut tips = self.inspect_with(checkout, cancelled, Some(&reference), command)?;
        let before = tips.remove(&reference);
        let after = match (request, before.as_deref()) {
            (_, Some(actual)) if actual != oid => return Err(Mismatch),
            (Request::Tag(_, TagAction::Publish), Some(_)) => return Err(AlreadyCurrent),
            (Request::Tag(_, TagAction::Publish), None) => Some(oid.to_owned()),
            (_, None) => return Err(Missing),
            (_, Some(_)) => None,
        };
        let receipt = Receipt {
            destination: self.evidence(),
            reference,
            before,
            after,
        };
        let scratch = match &receipt.after {
            Some(tip) => {
                let scratch = objects::outgoing(checkout, tip, self.width, cancelled)?;
                branch::stage(&scratch, &receipt, false, cancelled)?;
                scratch
            }
            None => Scratch::new(self.width, cancelled).map_err(ContactError::from)?,
        };
        let plan = Prepared {
            contact: self,
            layout: checkout.layout().clone(),
            version: version.into(),
            scratch,
            receipt,
            local_branch: None,
        };
        plan.verify_with(checkout, cancelled)?;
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
    /// Return the same ref snapshot used to verify a branch source.
    pub fn verify(&self, checkout: &Checkout) -> Result<Vec<Reference>, Error> {
        self.verify_with(checkout, &AtomicBool::new(false))
    }

    fn verify_with(
        &self,
        checkout: &Checkout,
        cancelled: &AtomicBool,
    ) -> Result<Vec<Reference>, Error> {
        if checkout.layout() != &self.layout {
            return Err(Changed.into());
        }
        let r = &self.receipt;
        let oid = r
            .after
            .as_deref()
            .or(r.before.as_deref())
            .ok_or(Unsupported)?;
        let refs = if let Some(name) = &self.local_branch {
            let snap = history::source(checkout, &self.version, name, oid)?;
            policy(checkout)?;
            snap.refs.ok_or(Unsupported)?
        } else {
            self.contact
                .check_source(checkout, &self.version, &r.reference, oid)?;
            Vec::new()
        };
        if r.after.is_some() {
            branch::verify(&self.scratch, r, cancelled)?;
        }
        self.contact.verify(checkout, cancelled)?;
        Ok(refs)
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
        self.verify_with(checkout, cancelled)?;
        let git = command(&self.contact, &self.scratch)?;
        check_cancelled(cancelled)?;
        Ok(send(git, &self.receipt, cancelled))
    }
}

// Do not let macOS Git rewrite a lease or refspec in argv, or recompose
// a scratch ref while iterating the outgoing projection.
const EXACT_NAMES: [&str; 2] = ["-c", "core.precomposeunicode=false"];

// One fully-qualified destination and one explicit old OID (empty for
// creation). A lease permits rewriting history, so a branch planner must
// establish fast-forward or separate force consent before calling this.
fn send(mut git: Command, receipt: &Receipt, cancelled: &AtomicBool) -> Outcome {
    let reference = &receipt.reference;
    let old = receipt.before.as_deref().unwrap_or("");
    let refspec = match &receipt.after {
        None => format!(":{reference}"),
        Some(_) if reference.starts_with("refs/heads/") => "refs/kd/out/*:refs/heads/*".into(),
        Some(_) if reference.starts_with("refs/tags/") => "refs/kd/out/*:refs/tags/*".into(),
        Some(_) => return Outcome::Rejected,
    };
    git.args(EXACT_NAMES);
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
    ]);
    if receipt.after.is_none() {
        // Git applies the first matching lease. If receive-pack hides the
        // selected ref and a literal deletion resolves to an advertised
        // alternative, its nonzero tip must fail the empty lease first.
        for alias in super::alternatives(reference) {
            git.arg(format!("--force-with-lease={alias}:"));
        }
    }
    git.arg(format!("--force-with-lease={reference}:{old}"))
        .arg("peer")
        .arg(refspec);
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
    let projected = branch::projection(receipt);
    let source = projected
        .as_deref()
        .or(receipt.after.as_deref())
        .unwrap_or("");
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
