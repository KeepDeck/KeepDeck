//! Build a non-thin pack from the approved tips only. Validate it in a
//! second, empty object database before placing anything in the checkout.
use super::super::objects;
use super::{Error, Prepared};
use crate::{checkout::Checkout, operation};
use keepdeck_fs::beneath::{open_beneath, open_dir, stat_at, stat_of, Kind, Stat};
use rustix::fs::{linkat, openat, unlinkat, AtFlags, Mode, OFlags};
use std::ffi::OsStr;
use std::fs::File;
use std::io::{self, Read, Write};
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::time::Instant;
use Error::*;

fn io_error(_: io::Error) -> Error {
    Unavailable
}

struct Owned {
    dir: File,
    name: String,
    file: File,
    stamp: Option<Stat>,
    cleanup: bool,
}

impl Owned {
    fn create(dir: &File, name: String, mode: Mode) -> Result<Option<Self>, Error> {
        let dir = dir.try_clone().map_err(io_error)?;
        let file = match openat(
            &dir,
            name.as_str(),
            OFlags::CREATE | OFlags::EXCL | OFlags::WRONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            mode,
        ) {
            Ok(file) => file.into(),
            Err(rustix::io::Errno::EXIST) => return Ok(None),
            Err(_) => return Err(Unavailable),
        };
        Ok(Some(Self {
            dir,
            name,
            file,
            stamp: None,
            cleanup: true,
        }))
    }

    fn owned(&self) -> bool {
        let Ok(at) = stat_at(&self.dir, OsStr::new(&self.name)) else {
            return false;
        };
        let Ok(held) = stat_of(&self.file) else {
            return false;
        };
        held == at && self.stamp.is_none_or(|stamp| stamp == held)
    }
}

impl Drop for Owned {
    fn drop(&mut self) {
        if self.cleanup && self.owned() {
            let _ = unlinkat(&self.dir, self.name.as_str(), AtFlags::empty());
        }
    }
}

pub(in crate::operation::remote) struct Keep(Option<Owned>);

impl Keep {
    // When even the final observation failed, leave the pack protected.
    pub(super) fn retain(&mut self) {
        if let Some(owned) = &mut self.0 {
            owned.cleanup = false;
        }
    }

    fn protect(dir: &File, base: &str) -> Result<Self, Error> {
        let name = format!("{base}.keep");
        let mut marker = Owned::create(dir, name.clone(), Mode::from_raw_mode(0o600))?;
        if let Some(ours) = &mut marker {
            ours.file.write_all(b"KeepDeck fetch\n").map_err(io_error)?;
            ours.file.sync_all().map_err(io_error)?;
            ours.stamp = Some(stat_of(&ours.file).map_err(io_error)?);
            if !ours.owned() {
                return Err(Changed);
            }
        } else if stat_at(dir, OsStr::new(&name)).map_err(io_error)?.kind != Kind::File {
            return Err(Unsupported);
        }
        Ok(Self(marker))
    }
}

fn identical(mut original: File, mut existing: File) -> Result<bool, Error> {
    let a = stat_of(&original).map_err(io_error)?;
    let b = stat_of(&existing).map_err(io_error)?;
    if b.kind != Kind::File || b.len != a.len || b.len > objects::FILE_BYTES {
        return Ok(false);
    }
    let mut left = [0u8; 16384];
    let mut right = [0u8; 16384];
    let mut remaining = b.len;
    while remaining > 0 {
        let len = remaining.min(left.len() as u64) as usize;
        original.read_exact(&mut left[..len]).map_err(io_error)?;
        existing.read_exact(&mut right[..len]).map_err(io_error)?;
        if left[..len] != right[..len] {
            return Ok(false);
        }
        remaining -= len as u64;
    }
    Ok(stat_of(&existing).ok() == Some(b))
}

// Create the temporary copy on the target volume. linkat never replaces
// another writer's pack. An interrupted placement can leave a valid pack
// without its index, which a later identical transfer can complete.
fn place(dir: &File, source: &Path, name: &str) -> Result<(), Error> {
    let original = File::open(source.join(name)).map_err(io_error)?;
    match open_beneath(dir, Path::new(name)) {
        Ok(existing) => {
            return if identical(original, existing)? {
                Ok(())
            } else {
                Err(Changed)
            }
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(_) => return Err(Unsupported),
    }
    let temporary = format!(".keepdeck-{:016x}.tmp", operation::fingerprint(name));
    let mut copy = Owned::create(dir, temporary, Mode::from_raw_mode(0o444))?.ok_or(Changed)?;
    let len = stat_of(&original).map_err(io_error)?.len;
    if len > objects::FILE_BYTES {
        return Err(Limit);
    }
    if io::copy(&mut original.take(len + 1), &mut copy.file).map_err(io_error)? != len {
        return Err(Changed);
    }
    copy.file.sync_all().map_err(io_error)?;
    if !copy.owned() {
        return Err(Changed);
    }
    linkat(dir, copy.name.as_str(), dir, name, AtFlags::empty()).map_err(|_| Changed)?;
    Ok(())
}

impl Prepared {
    pub(super) fn import(
        &self,
        checkout: &Checkout,
        deadline: Instant,
    ) -> Result<Option<Keep>, Error> {
        let mut ids = self
            .changes
            .iter()
            .filter_map(|row| row.new.as_ref())
            .peekable();
        if ids.peek().is_none() {
            return Ok(None);
        }
        let flag = AtomicBool::new(false);
        let (staging, hash) = objects::stage(
            &self.scratch,
            None,
            ids.map(String::as_str),
            self.contact.width,
            &flag,
            deadline,
        )?;
        install(checkout, &staging, &hash, deadline).map(Some)
    }
}

pub(super) fn install(
    checkout: &Checkout,
    staging: &crate::trusted::Scratch,
    hash: &str,
    deadline: Instant,
) -> Result<Keep, Error> {
    let base = format!("pack-{hash}");
    let source = staging.root().join("objects/pack");
    let common = open_dir(&checkout.layout().common).map_err(io_error)?;
    let dir = open_beneath(&common, Path::new("objects/pack")).map_err(|_| Unsupported)?;
    checkout.verify().map_err(|_| Changed)?;
    objects::space(&checkout.layout().common)?;
    if Instant::now() >= deadline {
        return Err(Timeout);
    }
    let keep = Keep::protect(&dir, &base)?;
    for suffix in ["pack", "idx"] {
        if Instant::now() >= deadline {
            return Err(Timeout);
        }
        place(&dir, &source, &format!("{base}.{suffix}"))?;
    }
    dir.sync_all().map_err(io_error)?;
    Ok(keep)
}
