//! Publication is a second, local action. The caller has checked the
//! workspace version, acquired shared write permits and recorded the receipt.
use super::{observe, Change, Error, Local, Prepared, Settings};
use crate::{
    checkout::Checkout,
    cmd,
    guard::{self, Frozen},
    operation::{control::Outcome, exists},
    refs::transaction::{self, Transaction},
};
use keepdeck_fs::beneath::{open_dir, Kind};
use std::fmt::Write;
use std::time::Instant;
use Error::*;

fn check_logs<'a>(
    checkout: &Checkout,
    names: impl IntoIterator<Item = &'a str>,
) -> Result<(), Error> {
    let common = open_dir(&checkout.layout().common).map_err(|_| Changed)?;
    for name in names {
        exists(&common, &format!("logs/{name}"), Kind::File).map_err(|_| Unsupported)?;
    }
    Ok(())
}

pub(in crate::operation::remote) fn check_removal(
    checkout: &Checkout,
    settings: &Settings,
    remote: &str,
    reference: &str,
    oid: &str,
) -> Result<(), Error> {
    let local = Local::read(checkout, remote, settings)?;
    if local.direct.get(reference).map(String::as_str) != Some(oid) {
        return Err(Changed);
    }
    check_logs(checkout, [reference])
}

pub(in crate::operation::remote) fn write_refs(
    checkout: &Checkout,
    changes: &[Change],
    deadline: Instant,
    verify: impl FnOnce() -> Result<(), Error>,
) -> Result<bool, Error> {
    let config = Frozen::for_update(checkout.layout()).map_err(|_| Unsupported)?;
    let (mut git, _) = guard::command(
        checkout.selected(),
        &["update-ref", "--no-deref", "--stdin"],
    );
    config.configure(&mut git, checkout.layout());
    let mut edits = String::new();
    for change in changes {
        let name = &change.reference;
        match (&change.old, &change.new) {
            (Some(old), Some(new)) => writeln!(edits, "update {name} {new} {old}"),
            (None, Some(new)) => writeln!(edits, "create {name} {new}"),
            (Some(old), None) => writeln!(edits, "delete {name} {old}"),
            (None, None) => return Err(Unsupported),
        }
        .map_err(|_| Unavailable)?;
    }
    if Instant::now() >= deadline {
        return Err(Timeout);
    }
    let mut tx = Transaction::prepare(git, edits, deadline).map_err(|error| match error {
        transaction::Error::Timeout => Timeout,
        transaction::Error::Refused => Changed,
        transaction::Error::Unavailable => Unavailable,
    })?;
    // Git can prepare a no-deref update against a symref that resolves
    // to the expected OID. Recheck types while holding the actual locks.
    verify()?;
    config.verify().map_err(|_| Changed)?;
    if !tx.held().map_err(|_| Unavailable)? {
        return Err(Changed);
    }
    if Instant::now() >= deadline {
        return Err(Timeout);
    }
    Ok(tx.commit(deadline))
}

impl Prepared {
    fn current(&self, checkout: &Checkout) -> Result<[u8; 32], Error> {
        if checkout.layout() != &self.layout {
            return Err(Changed);
        }
        observe(checkout, &self.receipt.remote, &self.receipt.destination)
    }

    fn verify(&self, checkout: &Checkout, deadline: Instant) -> Result<(), Error> {
        if Instant::now() >= deadline {
            return Err(Timeout);
        }
        if self.current(checkout)? != self.receipt.before {
            return Err(Changed);
        }
        check_logs(checkout, self.changes.iter().map(|c| c.reference.as_str()))?;
        if Instant::now() >= deadline {
            return Err(Timeout);
        }
        Ok(())
    }

    pub(super) fn write_refs(&self, checkout: &Checkout, deadline: Instant) -> Result<bool, Error> {
        write_refs(checkout, &self.changes, deadline, || {
            self.verify(checkout, deadline)
        })
    }

    /// Consume exactly the approved scratch. After possible dispatch the
    /// caller must reconcile Unknown from its receipt, never retry blindly.
    pub fn publish(self, checkout: &Checkout) -> Result<Outcome, Error> {
        let deadline = Instant::now() + cmd::GIT_TIMEOUT;
        self.verify(checkout, deadline)?;
        if self.changes.is_empty() {
            return Ok(Outcome::Completed);
        }
        let mut keep = self.import(checkout, deadline)?;
        self.verify(checkout, deadline)?;
        let acknowledged = self.write_refs(checkout, deadline)?;
        match self.current(checkout) {
            Ok(state) if state == self.receipt.after && acknowledged => Ok(Outcome::Completed),
            Ok(state) if state == self.receipt.after || state == self.receipt.before => {
                Ok(Outcome::Unknown)
            }
            _ => {
                if let Some(marker) = &mut keep {
                    marker.retain();
                }
                Ok(Outcome::Unknown)
            }
        }
    }
}
