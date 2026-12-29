//! Local-only comparison of a pinned source with a tip advertised by the
//! push destination. A history carries no permission to update a ref.
use super::{check_cancelled, ContactError, Error};
use crate::{
    checkout::Checkout,
    cmd, guard,
    operation::{
        self, branch, control,
        plan::{self, Entry},
        Operation,
    },
    snapshot::Snapshot,
};
use std::process::Stdio;
use std::sync::atomic::AtomicBool;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum BranchError {
    Push(Error),
    /// An independent fetch must make this commit available for inspection.
    NeedFetch(String),
}

impl From<Error> for BranchError {
    fn from(error: Error) -> Self {
        Self::Push(error)
    }
}

impl From<ContactError> for BranchError {
    fn from(error: ContactError) -> Self {
        Self::Push(Error::Contact(error))
    }
}

impl From<control::Error> for BranchError {
    fn from(error: control::Error) -> Self {
        Self::Push(error.into())
    }
}

impl From<control::Error> for Error {
    fn from(error: control::Error) -> Self {
        match error {
            control::Error::Changed => ContactError::Changed,
            control::Error::Unavailable => ContactError::Unavailable,
            _ => ContactError::Unsupported,
        }
        .into()
    }
}

/// Totals come from rev-list, which can use the commit graph. Only the
/// two windows are read by log. Counts do not establish that older commit
/// objects are present, and a partial lost window cannot permit a rewrite.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct History {
    pub before: Option<String>,
    /// Newest window of commits unique to the local tip, parents first.
    pub outgoing: Vec<Entry>,
    pub outgoing_total: u64,
    /// Commits the destination branch would cease to reach, parents first.
    pub lost: Vec<Entry>,
    pub lost_total: u64,
}

pub(super) fn source(
    checkout: &Checkout,
    version: &str,
    name: &str,
    oid: &str,
) -> Result<Snapshot, Error> {
    let dir = checkout.selected();
    if dir != checkout.layout().root {
        return Err(ContactError::Unsupported.into());
    }
    let snap = control::current(checkout, version)?;
    branch::check_name(dir, name).map_err(|_| ContactError::Unsupported)?;
    if snap.operation != Some(Operation::None) {
        return Err(ContactError::Unsupported.into());
    }
    plan::direct(
        snap.refs.as_deref().ok_or(ContactError::Unsupported)?,
        &format!("refs/heads/{name}"),
        oid,
    )?;
    plan::check_history(checkout)?;
    if operation::git(dir, &["cat-file", "-t", oid]).map_err(|_| ContactError::Unavailable)?
        != b"commit\n"
    {
        return Err(ContactError::Unsupported.into());
    }
    Ok(snap)
}

impl History {
    /// Compare only a direct local branch and commits visible to this
    /// checkout. Never turn a peer-provided OID into a private object lookup
    /// whose contents would be returned to the caller.
    pub fn read(
        checkout: &Checkout,
        version: &str,
        branch: &str,
        oid: &str,
        before: Option<&str>,
        cancelled: &AtomicBool,
    ) -> Result<Self, BranchError> {
        check_cancelled(cancelled)?;
        let result = Self::compare(checkout, version, branch, oid, before, cancelled);
        check_cancelled(cancelled)?;
        result
    }

    fn compare(
        checkout: &Checkout,
        version: &str,
        branch: &str,
        oid: &str,
        before: Option<&str>,
        cancelled: &AtomicBool,
    ) -> Result<Self, BranchError> {
        let snap = source(checkout, version, branch, oid)?;
        let dir = checkout.selected();
        let range = if let Some(old) = before {
            if operation::oid(old.as_bytes(), oid.len()).is_none()
                || old.bytes().any(|b| b.is_ascii_uppercase())
            {
                return Err(ContactError::Unsupported.into());
            }
            if old == oid {
                return Err(Error::AlreadyCurrent.into());
            }
            let tips = snap
                .refs
                .as_deref()
                .ok_or(ContactError::Unsupported)?
                .iter()
                .filter_map(|row| row.commit.as_deref())
                .chain(snap.status.oid.as_deref());
            if !matches!(operation::git(dir, &["cat-file", "-t", old]), Ok(kind) if kind == b"commit\n")
                || !plan::reachable(dir, old, tips)?
            {
                return Err(BranchError::NeedFetch(old.to_owned()));
            }
            format!("{old}...{oid}")
        } else {
            oid.to_owned()
        };
        let (git, shown) = guard::command(
            dir,
            &[
                "rev-list",
                "--left-right",
                "--count",
                "--end-of-options",
                &range,
                "--",
            ],
        );
        let counts = cmd::run_interruptible(
            git,
            Stdio::null(),
            shown,
            Some(64),
            Some(cmd::GIT_TIMEOUT),
            Some(cancelled),
        )
        .map_err(|_| ContactError::Unavailable)?;
        let (left, right) = std::str::from_utf8(&counts.bytes)
            .ok()
            .filter(|_| !counts.truncated)
            .and_then(|v| v.strip_suffix('\n'))
            .and_then(|v| v.split_once('\t'))
            .ok_or(ContactError::Failed)?;
        let lost_total = left.parse().map_err(|_| ContactError::Failed)?;
        let outgoing_total = right.parse().map_err(|_| ContactError::Failed)?;
        if lost_total == 0 && outgoing_total == 0 || before.is_none() && lost_total != 0 {
            return Err(ContactError::Failed.into());
        }
        let outgoing = plan::window(dir, oid, before, outgoing_total, cancelled)?;
        let lost = match before {
            Some(old) => plan::window(dir, old, Some(oid), lost_total, cancelled)?,
            None => Vec::new(),
        };
        source(checkout, version, branch, oid)?;
        Ok(Self {
            before: before.map(str::to_owned),
            outgoing,
            outgoing_total,
            lost,
            lost_total,
        })
    }
}
