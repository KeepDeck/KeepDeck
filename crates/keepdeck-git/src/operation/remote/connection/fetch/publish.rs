//! Publication is a second, local action. The caller has checked the
//! workspace version, acquired shared write permits and recorded the receipt.
use super::{observe, Error, Prepared};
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
        let common = open_dir(&self.layout.common).map_err(|_| Changed)?;
        for change in &self.changes {
            exists(&common, &format!("logs/{}", change.reference), Kind::File)
                .map_err(|_| Unsupported)?;
        }
        if Instant::now() >= deadline {
            return Err(Timeout);
        }
        Ok(())
    }

    pub(super) fn write_refs(&self, checkout: &Checkout, deadline: Instant) -> Result<bool, Error> {
        let config = Frozen::for_update(&self.layout).map_err(|_| Unsupported)?;
        let (mut git, _) = guard::command(
            checkout.selected(),
            &["update-ref", "--no-deref", "--stdin"],
        );
        config.configure(&mut git, &self.layout);
        let mut edits = String::new();
        for change in &self.changes {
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
        self.verify(checkout, deadline)?;
        config.verify().map_err(|_| Changed)?;
        if !tx.held().map_err(|_| Unavailable)? {
            return Err(Changed);
        }
        if Instant::now() >= deadline {
            return Err(Timeout);
        }
        Ok(tx.commit(deadline))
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
