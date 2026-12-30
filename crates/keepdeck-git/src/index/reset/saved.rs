//! One immutable file per operation, independent of receipt rotation.
//! The private pack includes the old history and the full stage-zero tree.
use super::*;
use crate::{
    index::archive::{self, bytes, field, image, read_bytes},
    operation::remote::connection::objects,
    trusted,
};
use sha2::{Digest, Sha256};
use std::path::Path;
use std::process::Stdio;
use std::time::{SystemTime, UNIX_EPOCH};

const MAGIC: &[u8] = b"keepdeck-reset\0\x01";
const MAX: usize =
    objects::FILE_BYTES as usize + INDEX_BYTES + WORK_BYTES + NAME_BYTES + 128 * 1024;

#[derive(Eq, PartialEq)]
pub struct Point {
    pub timestamp: i64,
    pub mode: Mode,
    pub branch: Option<Box<[u8]>>,
    pub before: String,
    pub after: String,
}

pub(super) struct Saved {
    pub point: Point,
    pub tree: String,
    pub next_tree: String,
    pub raw: Vec<u8>,
    pub work: Vec<discard::Entry>,
    pub pack: Vec<u8>,
    pub digest: [u8; 32],
}

fn read_oid(input: &mut &[u8], width: usize) -> Result<String, Error> {
    operation::oid(&read_bytes(input)?, width).ok_or(Invalid)
}

// Bind the checksum to the original operation independently of the rotating journal.
fn checksum(path: &Path, data: &[u8]) -> Result<[u8; 32], Error> {
    let mut hash = Sha256::new();
    hash.update(path.file_name().ok_or(Invalid)?.as_encoded_bytes());
    hash.update([0]);
    hash.update(data);
    Ok(hash.finalize().into())
}

fn encode(
    c: &Checkout,
    path: &Path,
    job: &Job,
    pack: Vec<u8>,
    raw: &[u8],
) -> Result<Vec<u8>, Error> {
    let mut out = MAGIC.to_vec();
    out.extend(discard::identity(c)?);
    let time = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| Invalid)?
        .as_secs() as i64;
    out.extend(time.to_be_bytes());
    out.push(match job.plan.mode {
        Mode::Soft => 0,
        Mode::Mixed => 1,
        Mode::Hard => 2,
    });
    bytes(&mut out, job.plan.branch.as_deref().unwrap_or_default());
    for oid in [&job.plan.before, &job.plan.after, &job.tree, &job.next_tree] {
        bytes(&mut out, oid.as_bytes());
    }
    out.extend((job.work.len() as u32).to_be_bytes());
    for entry in &job.work {
        bytes(&mut out, &entry.path);
        out.extend(entry.parent.0.to_be_bytes());
        out.extend(entry.parent.1.to_be_bytes());
        for side in [&entry.original, &entry.discarded] {
            if let Some(f) = side {
                out.extend(f.mode.to_be_bytes());
                bytes(&mut out, &f.data);
            } else {
                out.extend(u32::MAX.to_be_bytes());
            }
        }
    }
    bytes(&mut out, raw);
    bytes(&mut out, &pack);
    if out.len() + 32 > MAX {
        return Err(TooLarge);
    }
    out.extend(checksum(path, &out)?);
    Ok(out)
}

fn checked(c: &Checkout, path: &Path) -> Result<Vec<u8>, Error> {
    let data = archive::load(c, path, MAX)?;
    let (body, digest) = data
        .split_at_checked(data.len().checked_sub(32).ok_or(Invalid)?)
        .ok_or(Invalid)?;
    if checksum(path, body)? != digest {
        return Err(Changed);
    }
    Ok(data)
}

fn header(c: &Checkout, input: &mut &[u8]) -> Result<Point, Error> {
    *input = input.strip_prefix(MAGIC).ok_or(Unsupported)?;
    if field::<32>(input)? != discard::identity(c)? {
        return Err(Changed);
    }
    let timestamp = i64::from_be_bytes(field(input)?);
    let mode = match field(input)? {
        [0] => Mode::Soft,
        [1] => Mode::Mixed,
        [2] => Mode::Hard,
        _ => return Err(Invalid),
    };
    let branch = read_bytes(input)?;
    if branch.len() > 65536 {
        return Err(Invalid);
    }
    let branch = (!branch.is_empty()).then(|| branch.into_boxed_slice());
    let before = read_bytes(input)?;
    let before = operation::oid(&before, before.len()).ok_or(Invalid)?;
    let after = read_oid(input, before.len())?;
    Ok(Point {
        timestamp,
        mode,
        branch,
        before,
        after,
    })
}

pub fn point(c: &Checkout, path: &Path) -> Result<Point, Error> {
    header(c, &mut checked(c, path)?.as_slice())
}

pub fn copies(c: &Checkout, path: &Path) -> Result<crate::index::Copies, Error> {
    let saved = Saved::load(c, path)?;
    let (scratch, _) = saved.verify()?;
    crate::index::Copies::reset(saved.work, scratch)
}

impl Saved {
    pub(super) fn load(c: &Checkout, path: &Path) -> Result<Self, Error> {
        Self::decode(c, &checked(c, path)?)
    }

    fn decode(c: &Checkout, mut data: &[u8]) -> Result<Self, Error> {
        let input = &mut data;
        let point = header(c, input)?;
        let tree = read_oid(input, point.before.len())?;
        let next_tree = read_oid(input, point.before.len())?;
        let count = u32::from_be_bytes(field(input)?) as usize;
        if count > discard::MAX_FILES {
            return Err(Invalid);
        }
        let mut work = Vec::with_capacity(count);
        let mut budget = WORK_BYTES;
        for _ in 0..count {
            let path = read_bytes(input)?;
            let parent = (
                u64::from_be_bytes(field(input)?),
                u64::from_be_bytes(field(input)?),
            );
            let original = image(input)?;
            let discarded = image(input)?;
            for f in [&original, &discarded].into_iter().flatten() {
                budget = budget.checked_sub(f.data.len()).ok_or(TooLarge)?;
            }
            work.push(discard::Entry {
                path,
                parent,
                original,
                discarded,
            });
        }
        validate_paths(&work.iter().map(|e| e.path.clone()).collect::<Vec<_>>())?;
        let raw = read_bytes(input)?;
        let pack = read_bytes(input)?;
        let digest = field(input)?;
        if !input.is_empty() || raw.len() > INDEX_BYTES || pack.len() > objects::FILE_BYTES as usize
        {
            return Err(Invalid);
        }
        Ok(Self {
            point,
            tree,
            next_tree,
            raw,
            work,
            pack,
            digest,
        })
    }

    pub(super) fn verify(&self) -> Result<(trusted::Scratch, String), Error> {
        let (scratch, hash) =
            objects::open_pack(&self.pack, self.point.before.len()).map_err(|_| Unsupported)?;
        let flag = AtomicBool::new(false);
        let mut git = scratch.git();
        git.args([
            "fsck",
            "--strict",
            "--full",
            "--no-reflogs",
            "--no-dangling",
            "--no-progress",
            &self.point.before,
            &self.tree,
        ]);
        trusted::run(git, Stdio::null(), 1024, &flag).map_err(|_| Unsupported)?;
        std::fs::write(scratch.root().join("index"), &self.raw)?;
        let mut git = scratch.git();
        git.arg("write-tree");
        let tree = trusted::run(git, Stdio::null(), 65, &flag).map_err(|_| Unsupported)?;
        if tree.strip_suffix(b"\n") != Some(self.tree.as_bytes()) {
            return Err(Changed);
        }
        Ok((scratch, hash))
    }

    pub(super) fn create(
        c: &Checkout,
        path: &Path,
        job: &Job,
        edit: &Edit<'_>,
        raw: &[u8],
        capacity: u64,
    ) -> Result<Self, Error> {
        let pack = edit
            .pack(&job.plan.before, &job.tree)
            .map_err(|_| Error::Recording)?;
        let data = encode(c, path, job, pack, raw)?;
        if data.len() as u64 > capacity {
            return Err(TooLarge);
        }
        // The final name makes the point discoverable even after a crash.
        // Validate the actual encoded pack and index before publishing it.
        let saved = Self::decode(c, &data)?;
        saved.verify()?;
        archive::write(c, path, &data)?;
        drop(data);
        if !checked(c, path)?.ends_with(&saved.digest) {
            return Err(Changed);
        }
        Ok(saved)
    }
}
