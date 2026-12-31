//! Project just the approved branch into a private outgoing repository.
use super::{
    check_cancelled, history, objects, policy, BranchError, Contact, ContactError, Direction,
    Error, History, Prepared, Receipt, Scratch,
};
use crate::{checkout::Checkout, operation, trusted};
use std::{
    process::{Command, Stdio},
    sync::atomic::AtomicBool,
};
use ContactError::{Changed, Limit, Unsupported};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Intent<'a> {
    /// Allow creation only when the caller can authorize a new branch.
    Normal,
    Update,
    Force {
        expected: &'a str,
    },
}

pub struct Branch<'a> {
    pub version: &'a str,
    /// Short local branch name and the exact commit selected on it.
    pub branch: &'a str,
    pub oid: &'a str,
    /// Full refs/heads/* on the approved push destination.
    pub merge: &'a str,
    pub intent: Intent<'a>,
}

pub struct BranchPlan {
    pub history: History,
    /// A non-fast-forward comparison grants no publication. Force requires
    /// a separate inspection with the previously observed destination OID.
    pub prepared: Option<Prepared>,
}

impl Contact {
    /// Ordinary direct branch destinations only. A lease checks an OID,
    /// so a peer hiding symbolic targets cannot be verified by this protocol.
    pub fn prepare_branch(
        self,
        checkout: &Checkout,
        request: Branch<'_>,
        cancelled: &AtomicBool,
    ) -> Result<BranchPlan, BranchError> {
        self.prepare_branch_with(checkout, request, cancelled, Contact::command)
    }

    pub(super) fn prepare_branch_with(
        self,
        checkout: &Checkout,
        request: Branch<'_>,
        cancelled: &AtomicBool,
        command: impl FnOnce(&Self, &Scratch) -> Result<Command, ContactError>,
    ) -> Result<BranchPlan, BranchError> {
        check_cancelled(cancelled)?;
        let Branch {
            version,
            branch,
            oid,
            merge,
            intent,
        } = request;
        if self.direction != Direction::Push
            || merge.len() > 4096
            || merge.chars().any(char::is_control)
        {
            return Err(Unsupported.into());
        }
        let target = merge.strip_prefix("refs/heads/").ok_or(Unsupported)?;
        if let Intent::Force { expected } = intent {
            if operation::oid(expected.as_bytes(), self.width).is_none()
                || expected.bytes().any(|b| b.is_ascii_uppercase())
            {
                return Err(Unsupported.into());
            }
        }
        history::source(checkout, version, branch, oid)?;
        operation::branch::check_name(checkout.selected(), target).map_err(|_| Unsupported)?;
        policy(checkout)?;
        let before = self
            .inspect_with(checkout, cancelled, Some(merge), command)?
            .remove(merge);
        if intent == Intent::Update && before.is_none() {
            return Err(Error::Missing.into());
        }
        if let Intent::Force { expected } = intent {
            if before.as_deref() != Some(expected) {
                return Err(Error::Mismatch.into());
            }
        }
        let history = History::read(checkout, version, branch, oid, before.as_deref(), cancelled)?;
        if history.lost_total != 0 {
            if !matches!(intent, Intent::Force { .. }) {
                return Ok(BranchPlan {
                    history,
                    prepared: None,
                });
            }
            if history.lost_total != history.lost.len() as u64 {
                return Err(Limit.into());
            }
        }
        let receipt = Receipt {
            destination: self.evidence(),
            reference: merge.to_owned(),
            before,
            after: Some(oid.to_owned()),
        };
        let scratch = objects::outgoing(checkout, oid, self.width, cancelled)?;
        stage(
            &scratch,
            &receipt,
            history.lost_total == 0 && receipt.before.is_some(),
            cancelled,
        )?;
        let prepared = Prepared {
            contact: self,
            layout: checkout.layout().clone(),
            version: version.into(),
            scratch,
            receipt,
            local_branch: Some(branch.to_owned()),
        };
        prepared.verify_with(checkout, cancelled)?;
        check_cancelled(cancelled)?;
        Ok(BranchPlan {
            history,
            prepared: Some(prepared),
        })
    }
}

// A literal dst can resolve to refs/heads/refs/heads/... if the real
// destination disappears. Pattern matching uses the exact substitution.
// Only use this in a scratch repo containing exactly one direct ref.
pub(super) fn projection(receipt: &Receipt) -> Option<String> {
    receipt.after.as_ref()?;
    let short = receipt
        .reference
        .strip_prefix("refs/heads/")
        .or_else(|| receipt.reference.strip_prefix("refs/tags/"))?;
    Some(format!("refs/kd/out/{short}"))
}

pub(super) fn stage(
    scratch: &Scratch,
    receipt: &Receipt,
    fast_forward: bool,
    cancelled: &AtomicBool,
) -> Result<(), ContactError> {
    let source = projection(receipt).ok_or(Unsupported)?;
    let oid = receipt.after.as_deref().ok_or(Unsupported)?;
    if fast_forward {
        // An exact lease alone would allow a rewrite. Prove ancestry
        // independently in the complete outgoing closure.
        let old = receipt.before.as_deref().ok_or(Unsupported)?;
        let mut git = scratch.git();
        git.args(["merge-base", "--is-ancestor", old, oid]);
        trusted::run(git, Stdio::null(), 128, cancelled)?;
    }
    let mut git = scratch.git();
    git.args(super::EXACT_NAMES);
    git.args([
        "update-ref",
        "--no-deref",
        &source,
        oid,
        &"0".repeat(oid.len()),
    ]);
    trusted::run(git, Stdio::null(), 128, cancelled)?;
    Ok(())
}

pub(super) fn verify(
    scratch: &Scratch,
    receipt: &Receipt,
    cancelled: &AtomicBool,
) -> Result<(), ContactError> {
    let source = projection(receipt).ok_or(Unsupported)?;
    let oid = receipt.after.as_deref().ok_or(Unsupported)?;
    // Check Git's spelling byte for byte, including any macOS Unicode
    // normalization. A second ref must never be expanded by the pattern.
    let mut git = scratch.git();
    git.args(super::EXACT_NAMES);
    git.args([
        "for-each-ref",
        "--format=%(refname)%09%(objectname)%09%(symref)",
    ]);
    let refs = trusted::run(git, Stdio::null(), 8192, cancelled)?;
    if refs != format!("{source}\t{oid}\t\n").as_bytes() {
        return Err(Changed);
    }
    Ok(())
}
