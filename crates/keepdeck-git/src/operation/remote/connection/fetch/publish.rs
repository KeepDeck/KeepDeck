//! Publication is a second, local action. The caller has checked the
//! workspace version, acquired shared write permits and recorded the receipt.
use super::incremental::Imported;
use super::{observe, Change, Error, Local, Prepared, Settings};
use crate::{
    checkout::Checkout,
    cmd,
    operation::{control::Outcome, exists},
    refs::transaction,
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

impl From<transaction::Error> for Error {
    fn from(error: transaction::Error) -> Self {
        match error {
            transaction::Error::Timeout => Timeout,
            transaction::Error::Refused => Changed,
            transaction::Error::Unavailable => Unavailable,
            transaction::Error::Unsupported => Unsupported,
        }
    }
}

pub(in crate::operation::remote) fn write_refs(
    checkout: &Checkout,
    changes: &[Change],
    deadline: Instant,
    verify: impl FnOnce() -> Result<(), Error>,
) -> Result<bool, Error> {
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
    transaction::write_checked(checkout, edits, deadline, verify)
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
        super::check_spelling(checkout, &self.changes)?;
        check_logs(checkout, self.changes.iter().map(|c| c.reference.as_str()))?;
        if Instant::now() >= deadline {
            return Err(Timeout);
        }
        Ok(())
    }

    pub(super) fn write_refs(
        &self,
        checkout: &Checkout,
        imported: Option<&Imported>,
        deadline: Instant,
    ) -> Result<bool, Error> {
        write_refs(checkout, &self.changes, deadline, || {
            self.verify(checkout, deadline)?;
            // A repack may move objects. A prune must not leave the
            // proposed tips incomplete while their ref locks are held.
            if let Some(objects) = imported {
                objects.verify(self, checkout, deadline)?;
            }
            Ok(())
        })
    }

    fn displaced(
        &self,
        checkout: &Checkout,
        limit: usize,
        deadline: Instant,
    ) -> Result<Option<Vec<String>>, Error> {
        use super::super::objects;
        use crate::{guard, operation, trusted};
        use std::sync::atomic::AtomicBool;

        let mut input = String::new();
        for old in self.changes.iter().filter_map(|row| row.old.as_deref()) {
            writeln!(input, "{old}").map_err(|_| Unavailable)?;
        }
        for new in self.incoming.values() {
            writeln!(input, "^{new}").map_err(|_| Unavailable)?;
        }
        let count = limit.checked_add(1).ok_or(Limit)?;
        let width = self.contact.width;
        let (git, _) = guard::command(
            checkout.selected(),
            &["rev-list", &format!("--max-count={count}"), "--stdin"],
        );
        let data = trusted::run_until(
            git,
            objects::input(input.as_bytes())?,
            count.checked_mul(width + 1).ok_or(Limit)?,
            &AtomicBool::new(false),
            deadline,
        )?;
        let ids = data
            .split_inclusive(|&byte| byte == b'\n')
            .map(|line| {
                operation::oid(line.strip_suffix(b"\n").ok_or(Failed)?, width).ok_or(Failed)
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok((ids.len() <= limit).then_some(ids))
    }

    /// Consume exactly the approved scratch. After possible dispatch the
    /// caller must reconcile Unknown from its receipt, never retry blindly.
    pub fn publish(
        self,
        checkout: &Checkout,
        limit: usize,
        remember: impl FnOnce(Option<Vec<String>>) -> Result<(), Error>,
    ) -> Result<Outcome, Error> {
        let deadline = Instant::now() + cmd::GIT_TIMEOUT;
        self.verify(checkout, deadline)?;
        if self.changes.is_empty() {
            return Ok(Outcome::Completed);
        }
        let mut imported = self.import(checkout, deadline)?;
        self.verify(checkout, deadline)?;
        // Old and incoming tips are both available here. Persist the difference
        // before any tracking write can make the old history undiscoverable.
        if self.changes.iter().any(|change| change.old.is_some()) {
            remember(self.displaced(checkout, limit, deadline)?)?;
        }
        let acknowledged = self.write_refs(checkout, imported.as_ref(), deadline)?;
        match self.current(checkout) {
            Ok(state) if state == self.receipt.after && acknowledged => Ok(Outcome::Completed),
            Ok(state) if state == self.receipt.after || state == self.receipt.before => {
                Ok(Outcome::Unknown)
            }
            _ => {
                if let Some(marker) = imported.as_mut().and_then(|i| i.keep.as_mut()) {
                    marker.retain();
                }
                Ok(Outcome::Unknown)
            }
        }
    }
}
