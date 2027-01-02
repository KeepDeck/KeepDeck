//! Branch history is scoped to the accepted checkout, including raw names.
use super::wire::{GitBranchTarget, GitFailure, GitHistoryBase, GitName};
use std::collections::BTreeMap;

#[derive(Default)]
pub(crate) struct Branches {
    by_name: BTreeMap<Vec<u8>, Branch>,
}

struct Branch {
    oid: String,
    direct: bool,
}

#[derive(Clone, Copy)]
pub(crate) enum Base<'a> {
    Named(&'a [u8]),
    Creation,
    VisibleCommit,
}

impl Branches {
    pub(crate) fn insert(&mut self, name: &[u8], oid: &str, direct: bool) {
        if name.starts_with(b"refs/heads/") || name.starts_with(b"refs/remotes/") {
            self.by_name.insert(
                name.to_vec(),
                Branch {
                    oid: oid.to_owned(),
                    direct,
                },
            );
        }
    }

    pub(crate) fn solo(&self, name: &GitName, oid: &str) -> Result<&[u8], GitFailure> {
        match self.by_name.get_key_value(name.bytes()) {
            Some((name, tip)) if tip.direct && tip.oid == oid => Ok(name),
            _ => Err(GitFailure::Stale),
        }
    }

    /// Return the snapshot's name, never a caller-provided abbreviation.
    pub(crate) fn resolve<'a>(
        &'a self,
        head: Option<&str>,
        creation: Option<&str>,
        target: &GitBranchTarget,
    ) -> Result<Base<'a>, GitFailure> {
        if head != Some(target.head.as_str()) || target.head.len() != target.base.oid().len() {
            return Err(GitFailure::Stale);
        }
        match &target.base {
            GitHistoryBase::Ref { name, oid } => {
                let (canonical, expected) = self
                    .by_name
                    .get_key_value(name.bytes())
                    .ok_or(GitFailure::Stale)?;
                if expected.oid != *oid {
                    return Err(GitFailure::Stale);
                }
                Ok(Base::Named(canonical))
            }
            GitHistoryBase::Commit { oid } => {
                if !oid
                    .bytes()
                    .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
                    || oid.bytes().all(|b| b == b'0')
                {
                    return Err(GitFailure::Stale);
                }
                Ok(if creation == Some(oid.as_str()) {
                    Base::Creation
                } else {
                    Base::VisibleCommit
                })
            }
        }
    }
}
