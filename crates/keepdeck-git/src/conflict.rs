//! Unmerged paths in a full checkout. Saving edits only the working file.
//! Resolving publishes stage zero or a deletion under Git's locks.
mod blocks;
mod resolve;
pub(crate) mod save;

use crate::{
    blob::{self, Body},
    checkout::Checkout,
    snapshot::{self, SnapshotError},
    status::{self, Conflict, Stage, StatusKind},
};
use keepdeck_fs::beneath::{open_dir, stat_of, Stat};
use sha2::{Digest, Sha256};
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};

#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(crate) use resolve::delete;
pub use resolve::{resolve, Choice};
pub use save::save;
pub const MAX_BYTES: usize = blob::BLOB_MAX_BYTES;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    Changed,
    Unsupported,
    TooLarge,
    Unavailable,
    Busy,
    /// Publication or rollback could not be confirmed. Do not retry.
    Uncertain,
}

use Error::{Changed, TooLarge, Unavailable, Unsupported};

impl From<io::Error> for Error {
    fn from(_: io::Error) -> Self {
        Unavailable
    }
}

impl From<SnapshotError> for Error {
    fn from(error: SnapshotError) -> Self {
        match error {
            SnapshotError::Changed => Changed,
            SnapshotError::Unavailable | SnapshotError::ExternalFilter => Unavailable,
        }
    }
}

pub struct Document {
    /// Actual working file, including edits made outside KeepDeck.
    pub working: String,
    pub token: String,
    /// Three-way merge of the index stages, independent of working text.
    pub blocks: Vec<Block>,
}

#[derive(Debug, Eq, PartialEq)]
pub enum Block {
    Common(String),
    Conflict {
        ours: String,
        base: String,
        theirs: String,
    },
}

fn text(body: Body) -> Result<String, Error> {
    match body {
        Body::Bytes(bytes) if !bytes.contains(&0) => {
            String::from_utf8(bytes).map_err(|_| Unsupported)
        }
        Body::TooLarge { .. } => Err(TooLarge),
        _ => Err(Unsupported),
    }
}

struct Target {
    path: Box<[u8]>,
    stamp: Stat,
    stages: Box<Conflict>,
    working: String,
    token: String,
}

fn regular(mode: u32) -> bool {
    matches!(mode, 0o100644 | 0o100755)
}

fn observe(
    checkout: &Checkout,
    version: &str,
    index: usize,
    cancelled: &AtomicBool,
) -> Result<Target, Error> {
    if cancelled.load(Ordering::Acquire) {
        return Err(Unavailable);
    }
    if checkout.selected() != checkout.layout().root {
        return Err(Unsupported);
    }
    let snapshot = snapshot::read_for_index(checkout)?;
    if snapshot.version != version {
        return Err(Changed);
    }
    let entry = snapshot
        .status
        .entries
        .into_iter()
        .nth(index)
        .ok_or(Changed)?;
    let StatusKind::Unmerged(stages) = entry.kind else {
        return Err(Unsupported);
    };
    if !regular(stages.worktree_mode)
        || !regular(stages.ours.mode)
        || !regular(stages.theirs.mode)
        || !(regular(stages.base.mode)
            || stages.base.mode == 0 && stages.base.oid.bytes().all(|b| b == b'0'))
        || entry
            .path
            .split(|b| *b == b'/')
            .any(|p| p.eq_ignore_ascii_case(b".git"))
    {
        return Err(Unsupported);
    }
    let file = snapshot
        .worktree
        .iter()
        .find(|f| f.index == index)
        .ok_or(Changed)?;
    let working = text(file.read(checkout, cancelled)?)?;
    // The snapshot includes file identity and metadata, not content. Bind
    // this read to the exact bytes as well as the checkout and conflict.
    let mut hash = Sha256::new();
    hash.update(b"keepdeck-conflict-v1\0");
    hash.update(version.as_bytes());
    hash.update(index.to_be_bytes());
    for path in [
        &checkout.layout().root,
        &checkout.layout().private,
        &checkout.layout().common,
    ] {
        let stat = stat_of(&open_dir(path)?)?;
        hash.update(stat.dev.to_be_bytes());
        hash.update(stat.ino.to_be_bytes());
    }
    for stage in [&stages.base, &stages.ours, &stages.theirs] {
        hash.update(stage.mode.to_be_bytes());
        hash.update(stage.oid.as_bytes());
    }
    hash.update(entry.path.len().to_be_bytes());
    hash.update(&entry.path);
    hash.update(working.as_bytes());
    Ok(Target {
        path: entry.path,
        stamp: file.stat,
        stages,
        working,
        token: format!("{:x}", hash.finalize()),
    })
}

pub fn read(
    checkout: &Checkout,
    version: &str,
    index: usize,
    cancelled: &AtomicBool,
) -> Result<Document, Error> {
    let private = open_dir(&checkout.layout().private)?;
    let before = status::index_stamp(&private)?;
    let target = observe(checkout, version, index, cancelled)?;
    let side = |stage: &Stage| {
        if stage.mode == 0 {
            return Ok(String::new());
        }
        text(
            blob::read_oid(checkout.selected(), &stage.oid, stage.mode, cancelled)
                .map_err(|_| Unavailable)?,
        )
    };
    let stages = &target.stages;
    let blocks = blocks::merge(
        &side(&stages.ours)?,
        &side(&stages.base)?,
        &side(&stages.theirs)?,
        cancelled,
    )?;
    checkout
        .verify_with_cancel(Some(cancelled))
        .map_err(|_| Changed)?;
    if before != status::index_stamp(&private)? {
        return Err(Changed);
    }
    target.verify_file(checkout)?;
    Ok(Document {
        working: target.working,
        token: target.token,
        blocks,
    })
}
