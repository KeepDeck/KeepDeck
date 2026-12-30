//! Stable, local-only evidence for a whole remote-tracking namespace.
use super::{Change, Contact, Direction, Error, Local, Settings, Tips, MAX_BYTES, MAX_REFS};
use crate::{
    checkout::Checkout,
    operation::{
        self, exists, marker,
        remote::{config, root, tracking},
    },
    refs,
};
use keepdeck_fs::beneath::{open_beneath, open_dir, stat_at, Kind};
use sha2::{Digest, Sha256};
use std::cell::OnceCell;
use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::io::ErrorKind;
use std::path::Path;
use Error::*;

#[derive(Clone, Eq, PartialEq)]
pub struct Receipt {
    pub remote: String,
    pub destination: String,
    pub before: [u8; 32],
    pub after: [u8; 32],
}

fn remote_id(name: &str) -> String {
    format!("{:x}", Sha256::digest(name.as_bytes()))
}

type RefList = OnceCell<Option<Vec<refs::Reference>>>;

/// Local recovery evidence for one checkout opening. Never reuse this
/// snapshot for publication or a subsequent discovery.
pub struct Observations<'a> {
    checkout: &'a Checkout,
    refs: RefList,
    results: BTreeMap<(String, String), Result<[u8; 32], Error>>,
}

impl<'a> Observations<'a> {
    pub fn new(checkout: &'a Checkout) -> Self {
        Self { checkout, refs: RefList::new(), results: BTreeMap::new() }
    }

    pub fn observe(&mut self, remote: &str, destination: &str) -> Result<[u8; 32], Error> {
        *self.results.entry((remote.into(), destination.into()))
            .or_insert_with(|| observe_with(self.checkout, remote, destination, &self.refs))
    }
}

/// Resolve the stored identity from current configuration. Recovery never
/// needs an SSH agent, a credential helper or another network contact.
pub fn observe(checkout: &Checkout, remote: &str, destination: &str) -> Result<[u8; 32], Error> {
    observe_with(checkout, remote, destination, &RefList::new())
}

fn observe_with(checkout: &Checkout, remote: &str, destination: &str, refs: &RefList) -> Result<[u8; 32], Error> {
    root(checkout)?;
    let settings = Settings::read(checkout)?;
    let info = settings
        .remotes
        .values()
        .find(|r| remote_id(&r.name) == remote)
        .ok_or(Changed)?;
    let address = info.url.as_deref().ok_or(Unsupported)?;
    if !settings.fetched.contains(&info.name)
        || Contact::destination(Direction::Fetch, address) != destination
    {
        return Err(Changed);
    }
    config::effective(checkout.selected(), info)?;
    let (table, width) = operation::storage(checkout.selected()).map_err(|_| Unavailable)?;
    if table {
        return Err(Unsupported);
    }
    let snapshot = Local::read_with_refs(checkout, &info.name, &settings, refs)?;
    root(checkout)?;
    Ok(snapshot.digest(width))
}

impl Local {
    pub(super) fn read(
        checkout: &Checkout,
        name: &str,
        settings: &Settings,
    ) -> Result<Self, Error> {
        Self::read_with_refs(checkout, name, settings, &RefList::new())
    }

    fn read_with_refs(
        checkout: &Checkout,
        name: &str,
        settings: &Settings,
        list: &RefList,
    ) -> Result<Self, Error> {
        settings.check_namespace(name)?;
        // A prune can lock and rewrite packed-refs. Refuse links outside
        // the pinned common directory even if Git can read through them.
        let common = open_dir(&checkout.layout().common).map_err(|_| Changed)?;
        exists(&common, "packed-refs", Kind::File).map_err(|_| Unsupported)?;
        let refs = list.get_or_init(|| refs::read(checkout.selected()).ok()).as_ref().ok_or(Unavailable)?;
        let rows = tracking(checkout, refs, name)?;
        let mut direct = Tips::new();
        let mut head = None;
        for row in rows {
            let full = String::from_utf8(row.name).map_err(|_| Unsupported)?;
            if let Some(target) = row.symbolic {
                head = Some(String::from_utf8(target).map_err(|_| Unsupported)?);
            } else if direct.insert(full, row.oid).is_some() {
                return Err(Unsupported);
            }
        }
        let local = Self { direct, head };
        local.validate()?;
        local.check_loose(&common, name)?;
        Ok(local)
    }

    fn validate(&self) -> Result<(), Error> {
        if self.direct.len() > MAX_REFS
            || self.direct.keys().any(|name| name.len() > 4096)
            || self
                .direct
                .iter()
                .map(|(name, oid)| name.len() + oid.len())
                .sum::<usize>()
                > MAX_BYTES
        {
            return Err(Limit);
        }
        if self
            .head
            .as_ref()
            .is_some_and(|id| !self.direct.contains_key(id))
        {
            return Err(Unsupported);
        }
        Ok(())
    }

    // for-each-ref omits dangling symbolic refs. Check every loose name,
    // including unknown ones and planned creations, while Git holds locks.
    fn check_loose(&self, common: &std::fs::File, remote: &str) -> Result<(), Error> {
        let prefix = format!("refs/remotes/{remote}");
        let mut pending = vec![prefix.clone()];
        let mut count = 0;
        while let Some(path) = pending.pop() {
            let dir = match open_beneath(common, Path::new(&path)) {
                Ok(dir) => dir,
                Err(e) if path == prefix && e.kind() == ErrorKind::NotFound => return Ok(()),
                Err(_) => return Err(Unsupported),
            };
            for entry in rustix::fs::Dir::read_from(&dir).map_err(|_| Unsupported)? {
                let entry = entry.map_err(|_| Unavailable)?;
                let leaf =
                    std::str::from_utf8(entry.file_name().to_bytes()).map_err(|_| Unsupported)?;
                if matches!(leaf, "." | "..") {
                    continue;
                }
                count += 1;
                let full = format!("{path}/{leaf}");
                if count > 32768 || full.len() > 4096 {
                    return Err(Limit);
                }
                if leaf.ends_with(".lock") {
                    continue;
                }
                match stat_at(&dir, OsStr::new(leaf)).map_err(|_| Changed)?.kind {
                    Kind::Dir => pending.push(full),
                    Kind::File => {
                        let raw = marker(&dir, leaf, 4096 + 8)
                            .map_err(|_| Unsupported)?
                            .ok_or(Changed)?;
                        let value = raw.strip_suffix(b"\n").unwrap_or(&raw);
                        if path == prefix && leaf == "HEAD" {
                            if value.strip_prefix(b"ref: ")
                                != self.head.as_deref().map(str::as_bytes)
                                || self.head.is_none()
                            {
                                return Err(Unsupported);
                            }
                        } else if self.direct.get(&full).map(String::as_bytes) != Some(value) {
                            return Err(Unsupported);
                        }
                    }
                    _ => return Err(Unsupported),
                }
            }
        }
        Ok(())
    }

    fn digest(&self, width: usize) -> [u8; 32] {
        let mut hash = Sha256::new();
        hash.update(b"tracking-v1\0");
        hash.update([width as u8]);
        // Git ref names and full hex OIDs cannot contain NUL.
        if let Some(target) = &self.head {
            hash.update(b"symref\0");
            hash.update(target.as_bytes());
            hash.update([0]);
        }
        for (name, oid) in &self.direct {
            hash.update(b"direct\0");
            hash.update(name.as_bytes());
            hash.update([0]);
            hash.update(oid.as_bytes());
            hash.update([0]);
        }
        hash.finalize().into()
    }

    pub(super) fn plan(&self, contact: &Contact, changes: &[Change]) -> Result<Receipt, Error> {
        let mut after = self.clone();
        for change in changes {
            if let Some(new) = &change.new {
                after.direct.insert(change.reference.clone(), new.clone());
            } else {
                after.direct.remove(&change.reference);
            }
        }
        after.validate()?;
        Ok(Receipt {
            remote: remote_id(&contact.name),
            destination: contact.evidence(),
            before: self.digest(contact.width),
            after: after.digest(contact.width),
        })
    }
}
