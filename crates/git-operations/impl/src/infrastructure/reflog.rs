use super::{GitOperations, Pin, Reply};
use crate::domain::{
    wire::{GitFailure, GitReflog, GitReflogEntry, GitReflogReason},
    Catalog, Event, Observed,
};
use keepdeck_git::reflog::{self, Error, Reason};
use std::sync::atomic::AtomicBool;

impl GitOperations {
    pub async fn reflog(
        &self,
        owner: String,
        key: String,
        reference: Option<String>,
    ) -> Result<GitReflog, GitFailure> {
        match self
            .request(|ask| Event::Catalog {
                catalog: Catalog::Reflog(reference),
                ask,
                owner,
                key,
                roots: (self.latest)(),
            })
            .await?
        {
            Observed::Reflog(log) => Ok(log),
            _ => Err(GitFailure::Unavailable),
        }
    }
}

impl From<Reason> for GitReflogReason {
    fn from(reason: Reason) -> Self {
        match reason {
            Reason::Commit => Self::Commit,
            Reason::Amend => Self::Amend,
            Reason::Checkout => Self::Checkout,
            Reason::Reset => Self::Reset,
            Reason::Rebase => Self::Rebase,
            Reason::Merge => Self::Merge,
            Reason::CherryPick => Self::CherryPick,
            Reason::Revert => Self::Revert,
            Reason::Pull => Self::Pull,
            Reason::Fetch => Self::Fetch,
            Reason::Branch => Self::Branch,
            Reason::Other => Self::Other,
        }
    }
}

pub(super) fn list(pin: &Pin, reference: Option<&str>, cancelled: &AtomicBool) -> Reply {
    let checkout = pin.checkout.get().ok_or(GitFailure::Revoked)?;
    let page = reflog::read(checkout, reference, cancelled).map_err(|error| match error {
        Error::Invalid => GitFailure::BranchInvalid,
        Error::Changed | Error::Cancelled => GitFailure::Stale,
        Error::Unsupported => GitFailure::OperationUnsupported,
        Error::Unavailable => GitFailure::Unavailable,
    })?;
    Ok(Observed::Reflog(GitReflog {
        truncated: page.truncated,
        entries: page
            .entries
            .into_iter()
            .map(|e| GitReflogEntry {
                previous: e.previous,
                previous_available: e.previous_available,
                oid: e.oid,
                available: e.available,
                author: e.author,
                timestamp: e.timestamp,
                reason: e.reason.into(),
            })
            .collect(),
    }))
}
