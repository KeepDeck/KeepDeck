use super::*;
use crate::reflog;
use keepdeck_fs::beneath::{open_beneath, open_dir, stat_beneath, stat_of, Kind};
use sha2::{Digest, Sha256};
use std::io::{ErrorKind, Read};
use std::path::Path;

const LOG: &str = "logs/refs/stash";
const MAX_BYTES: usize = 1024 * 1024;
const MAX_ENTRIES: usize = 512;

pub(super) struct Stack {
    pub entries: Vec<Entry>,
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
    if stat_of(&file)? != stamp {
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
        let bytes = log(c)?;
        let refs = operation::git(
            c.selected(),
            &[
                "for-each-ref",
                "--format=%(refname)%09%(objectname)%09%(symref)",
                "refs/stash",
            ],
        )?;
        if bytes.is_empty() && refs.is_empty() {
            return Ok(Self {
                entries: Vec::new(),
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
        Ok(Self { entries })
    }

    pub fn check(&self, key: &Key) -> Result<(), Error> {
        if self.entries.get(key.position as usize).map(|e| &e.key) == Some(key) {
            Ok(())
        } else {
            Err(Changed)
        }
    }
}
