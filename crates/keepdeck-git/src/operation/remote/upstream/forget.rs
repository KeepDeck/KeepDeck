//! Drop one local tracking ref. Never change branch config or talk to the
//! server. An ordinary fetch may bring this ref back.
use super::{branch, current, refs, Checkout, Error, Outcome, State, Target};
use crate::{
    cmd, guard,
    operation::remote::connection::{self, fetch},
};
use std::time::Instant;
use Error::*;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Plan {
    pub target: Target,
    pub branches: Vec<String>,
    evidence: u64,
}

impl Plan {
    pub fn evidence(&self) -> String {
        format!("{:016x}", self.evidence)
    }
}

fn local_error(error: connection::Error) -> Error {
    match error {
        connection::Error::Changed => Changed,
        connection::Error::Unsupported | connection::Error::Limit => Unsupported,
        _ => Unavailable,
    }
}

pub fn preview(
    checkout: &Checkout,
    version: &str,
    remote: &str,
    merge: &str,
) -> Result<Plan, Error> {
    let snap = current(checkout, version)?;
    let state = State::new(checkout, snap.refs.ok_or(Unsupported)?)?;
    let target = state.target(remote, merge)?;
    let oid = target.oid.as_deref().ok_or(Changed)?;
    fetch::check_removal(checkout, &state.settings, remote, &target.reference, oid)
        .map_err(local_error)?;
    // Refuse a non-local worktree HEAD and symbolic users outside the
    // namespaces in the snapshot, including another remote's HEAD.
    branch::worktrees::check(checkout, &[]).map_err(|_| Unsupported)?;
    let links = guard::read(
        checkout.selected(),
        &["for-each-ref", "--format=%(symref)"],
        1024 * 1024,
    )?;
    if links.truncated
        || links
            .bytes
            .split(|b| *b == b'\n')
            .any(|name| name.eq_ignore_ascii_case(target.reference.as_bytes()))
    {
        return Err(Unsupported);
    }
    let mut branches = Vec::new();
    for row in &state.refs {
        if row.upstream.as_deref() != Some(target.reference.as_bytes()) {
            continue;
        }
        let name = row.name.strip_prefix(b"refs/heads/").ok_or(Unsupported)?;
        if branches.len() >= 1024 {
            return Err(Unsupported);
        }
        branches.push(
            std::str::from_utf8(name)
                .map_err(|_| Unsupported)?
                .to_owned(),
        );
    }
    state.verify()?;
    let evidence = state.evidence(version, (remote, merge));
    Ok(Plan {
        target,
        branches,
        evidence,
    })
}

pub fn run(
    checkout: &Checkout,
    version: &str,
    remote: &str,
    merge: &str,
    expected: &str,
) -> Result<Outcome, Error> {
    let plan = preview(checkout, version, remote, merge)?;
    if plan.evidence() != expected {
        return Err(Changed);
    }
    let change = fetch::Change {
        reference: plan.target.reference.clone(),
        old: plan.target.oid.clone(),
        new: None,
    };
    let deadline = Instant::now() + cmd::GIT_TIMEOUT;
    let committed = fetch::write_refs(checkout, &[change], deadline, || {
        if preview(checkout, version, remote, merge)? != plan {
            return Err(connection::Error::Changed);
        }
        Ok(())
    })
    .map_err(local_error)?;
    let confirmed = || -> Result<(), Error> {
        let state = State::new(checkout, refs::read(checkout.selected())?)?;
        let mut gone = plan.target;
        gone.oid = None;
        if state.target(remote, merge)? != gone
            || state.evidence(version, (remote, merge)) != plan.evidence
        {
            return Err(Changed);
        }
        state.verify()
    };
    Ok(if committed && confirmed().is_ok() {
        Outcome::Completed
    } else {
        Outcome::Unknown
    })
}
