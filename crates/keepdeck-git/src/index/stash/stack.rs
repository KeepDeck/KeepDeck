#[cfg(test)]
mod tests;

use super::*;
use crate::{cmd, guard::Frozen, index::FileLock, reflog, refs::transaction::Transaction};
use keepdeck_fs::beneath::{open_beneath, open_dir, stat_beneath, stat_of, Kind, Stat};
use sha2::{Digest, Sha256};
use std::io::{ErrorKind, Read};
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::time::Instant;

const LOG: &str = "logs/refs/stash";
const MAX_BYTES: usize = 1024 * 1024;
const MAX_ENTRIES: usize = 512;

pub(super) struct Stack {
    pub entries: Vec<Entry>,
    bytes: Vec<u8>,
}

fn log(c: &Checkout) -> Result<Vec<u8>, Error> {
    let dir = open_dir(&c.layout().common)?;
    let path = Path::new(LOG);
    let stamp = match stat_beneath(&dir, path) {
        Ok(s) if s.kind == Kind::File => s,
        Ok(_) => return Err(Unsupported),
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(_) => return Err(Changed),
    };
    if stamp.len > MAX_BYTES as u64 {
        return Err(TooLarge);
    }
    let file = open_beneath(&dir, path)?;
    if file.metadata()?.nlink() != 1 || stat_of(&file)? != stamp {
        return Err(Changed);
    }
    let mut bytes = Vec::new();
    (&file).take(stamp.len + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 != stamp.len
        || stat_of(&file)? != stamp
        || stat_beneath(&dir, path)? != stamp
    {
        return Err(Changed);
    }
    Ok(bytes)
}

impl Stack {
    pub fn read(c: &Checkout) -> Result<Self, Error> {
        let (table, width) = operation::storage(c.selected())?;
        if table {
            return Err(Unsupported);
        }
        Self::from_log(c, log(c)?, width)
    }

    fn from_log(c: &Checkout, bytes: Vec<u8>, width: usize) -> Result<Self, Error> {
        let refs = operation::git(
            c.selected(),
            &[
                "for-each-ref",
                "--format=%(refname)%09%(objectname)%09%(symref)",
                "refs/stash",
            ],
        )?;
        // for-each-ref omits dangling symbolic refs. Never overwrite one
        // just because Git could not enumerate a resolved object.
        let common = open_dir(&c.layout().common)?;
        let name = Path::new("refs/stash");
        match stat_beneath(&common, name) {
            Ok(stat) if stat.kind == Kind::File => {
                let file = open_beneath(&common, name)?;
                let mut raw = Vec::new();
                (&file).take(128).read_to_end(&mut raw)?;
                let tip = operation::oid(raw.strip_suffix(b"\n").unwrap_or(&raw), width)
                    .ok_or(Unsupported)?;
                if stat_of(&file)? != stat || refs != format!("refs/stash\t{tip}\t\n").as_bytes() {
                    return Err(Changed);
                }
            }
            Err(e) if e.kind() == ErrorKind::NotFound => (),
            _ => return Err(Unsupported),
        }
        if bytes.is_empty() && refs.is_empty() {
            return Ok(Self {
                entries: Vec::new(),
                bytes,
            });
        }
        let stamp = Sha256::digest(&bytes).into();
        let mut entries = Vec::new();
        let rows = bytes.strip_suffix(b"\n").ok_or(Changed)?;
        for line in rows.rsplit(|b| *b == b'\n') {
            if entries.len() == MAX_ENTRIES {
                return Err(TooLarge);
            }
            let row = reflog::parse(line, width).ok_or(Unsupported)?;
            if entries.is_empty() && refs != format!("refs/stash\t{}\t\n", row.oid).as_bytes() {
                return Err(Changed);
            }
            let message = line.splitn(2, |&b| b == b'\t').nth(1).unwrap_or_default();
            if message.len() > 4096 {
                return Err(TooLarge);
            }
            entries.push(Entry {
                key: Key {
                    position: entries.len() as u32,
                    oid: row.oid,
                    stamp,
                },
                message: String::from_utf8_lossy(message).into_owned(),
                timestamp: row.timestamp,
            });
        }
        Ok(Self { entries, bytes })
    }

    pub fn check(&self, key: &Key) -> Result<(), Error> {
        if self.entries.get(key.position as usize).map(|e| &e.key) == Some(key) {
            Ok(())
        } else {
            Err(Changed)
        }
    }
}

impl Stack {
    pub fn top(&self) -> Option<&Key> {
        self.entries.first().map(|e| &e.key)
    }

    pub fn verify(&self, c: &Checkout) -> Result<(), Error> {
        c.verify().map_err(|_| Changed)?;
        if Self::read(c)?.top() != self.top() {
            return Err(Changed);
        }
        Ok(())
    }

    pub fn lock(&self, c: &Checkout) -> Result<FileLock, Error> {
        let dir = open_dir(&c.layout().common.join("refs"))?;
        let lock = FileLock::stash(&dir)?;
        self.verify(c)?;
        Ok(lock)
    }

    fn transaction(&self, c: &Checkout, edit: String, message: Option<&str>) -> Result<(), Error> {
        let config = Frozen::for_update(c.layout())?;
        let (mut git, _) = guard::command(c.selected(), &["update-ref", "--no-deref", "--stdin"]);
        config.configure(&mut git, c.layout());
        if let Some(message) = message {
            git.args(["--create-reflog", "-m", message]);
        }
        let deadline = Instant::now() + cmd::GIT_TIMEOUT;
        let mut tx = Transaction::prepare(git, edit, deadline).map_err(|_| Error::Busy)?;
        self.verify(c)?;
        operation::control::check_symbolic_users(c, "refs/stash").map_err(|_| Unsupported)?;
        config.verify().map_err(|_| Changed)?;
        if !tx.held()? {
            return Err(Changed);
        }
        if !tx.commit(deadline) {
            return Err(Error::Uncertain);
        }
        Ok(())
    }

    pub fn push(&self, c: &Checkout, oid: &str, message: &str) -> Result<Self, Error> {
        if self.entries.len() >= MAX_ENTRIES || self.bytes.len() + message.len() + 32768 > MAX_BYTES
        {
            return Err(TooLarge);
        }
        let edit = match self.top() {
            Some(key) if key.oid == oid => return Err(Invalid),
            Some(key) => format!("update refs/stash {oid} {}\n", key.oid),
            None => format!("create refs/stash {oid}\n"),
        };
        self.transaction(c, edit, Some(message))?;
        let next = Self::read(c).map_err(|_| Error::Uncertain)?;
        if next.top().is_none_or(|k| k.oid != oid)
            || next.entries.len() != self.entries.len() + 1
            || !next.bytes.starts_with(&self.bytes)
        {
            return Err(Error::Uncertain);
        }
        let sync = || -> std::io::Result<()> {
            let common = open_dir(&c.layout().common)?;
            for name in ["refs/stash", LOG, "refs", "logs/refs", "logs"] {
                open_beneath(&common, Path::new(name))?.sync_all()?;
            }
            common.sync_all()
        };
        sync().map_err(|_| Error::Uncertain)?;
        Ok(next)
    }

    // A numeric 'stash drop' can race another worktree. Hold Git's
    // actual ref lock while replacing only the selected reflog record.
    pub fn remove(&self, c: &Checkout, key: &Key) -> Result<(), Error> {
        self.remove_with(c, key, FileLock::publish_held)
    }

    fn remove_with(
        &self,
        c: &Checkout,
        key: &Key,
        publish_tip: impl FnOnce(&FileLock, Stat) -> Result<(), Error>,
    ) -> Result<(), Error> {
        self.check(key)?;
        if self.entries.len() == 1 {
            self.transaction(c, format!("delete refs/stash {}\n", key.oid), None)?;
            if Self::read(c).map_err(|_| Error::Uncertain)?.top().is_some() {
                return Err(Error::Uncertain);
            }
            return Ok(());
        }
        let mut reference = self.lock(c)?;
        let common = open_dir(&c.layout().common)?;
        let logs = open_beneath(&common, Path::new("logs/refs"))?;
        let mut lock = FileLock::stash(&logs)?;
        let skip = self.entries.len() - 1 - key.position as usize;
        let mut next = Vec::new();
        let width = key.oid.len();
        let mut previous = "0".repeat(width);
        for (i, line) in self.bytes.split_inclusive(|&b| b == b'\n').enumerate() {
            if i != skip {
                next.extend(previous.as_bytes());
                next.extend(&line[width..]);
                previous.clone_from(&self.entries[self.entries.len() - 1 - i].key.oid);
            }
        }
        let log_stamp = lock.stage(&next)?;
        let tip = if skip == self.entries.len() - 1 {
            Some(reference.stage(format!("{previous}\n").as_bytes())?)
        } else {
            None
        };
        self.verify(c)?;
        reference.owned()?;
        let published = lock.publish(log_stamp);
        if let Some(stamp) = tip {
            if published
                .and_then(|_| publish_tip(&reference, stamp))
                .is_err()
            {
                // A failed sync can follow a successful rename. Restore only
                // while the unpublished ref lock and the exact installed log
                // are still ours. Never try to repair an interrupted Drop on read.
                let restore = || -> Result<(), Error> {
                    if reference.owned()? != stamp {
                        return Err(Changed);
                    }
                    let mut rollback = FileLock::stash(&logs)?;
                    let saved = rollback.stage(&self.bytes)?;
                    c.verify().map_err(|_| Changed)?;
                    Self::from_log(c, self.bytes.clone(), width)?;
                    let at = stat_beneath(&common, Path::new(LOG))?;
                    if (at.dev, at.ino) != (log_stamp.dev, log_stamp.ino)
                        || log(c)? != next
                        || reference.owned()? != stamp
                    {
                        return Err(Changed);
                    }
                    rollback.publish(saved)?;
                    self.verify(c)
                };
                restore().map_err(|_| Error::Uncertain)?;
                return Err(Error::Unavailable);
            }
        } else {
            published?;
        }
        if Self::read(c).map_err(|_| Error::Uncertain)?.bytes != next {
            return Err(Error::Uncertain);
        }
        Ok(())
    }
}
