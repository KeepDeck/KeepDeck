//! Build and check isolated object databases. Only local commands may
//! read an existing checkout. A transport never sees its object store.
use super::{Error, Scratch};
use crate::{checkout::Checkout, operation, trusted};
use keepdeck_fs::beneath::{open_dir, stat_beneath, stat_of, Kind};
use std::fs;
use std::io::{self, Seek, Write};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;
use Error::*;

pub(crate) const FILE_BYTES: u64 = 128 * 1024 * 1024;
pub(crate) const DISK_BYTES: u64 = 2 * FILE_BYTES;
const LOGICAL_BYTES: u64 = 1024 * 1024 * 1024;
pub(super) const OBJECTS: usize = 200_000;

pub(crate) fn space(path: &Path) -> Result<(), Error> {
    let disk = rustix::fs::statfs(path).map_err(|_| Unavailable)?;
    let free = disk.f_bavail.saturating_mul(disk.f_bsize as u64);
    if free < DISK_BYTES {
        return Err(Limit);
    }
    Ok(())
}

// The child enforces a hard per-file ceiling. Check the aggregate size
// and shape before retaining a plan, including pack indexes and loose refs.
pub(crate) fn disk(root: &Path, cancelled: &AtomicBool, deadline: Instant) -> Result<u64, Error> {
    let mut pending = vec![root.to_owned()];
    let mut bytes = 0u64;
    let mut count = 0;
    while let Some(dir) = pending.pop() {
        for entry in fs::read_dir(dir).map_err(|_| Unavailable)? {
            check(cancelled, deadline)?;
            count += 1;
            if count > 32768 {
                return Err(Limit);
            }
            let path = entry.map_err(|_| Unavailable)?.path();
            let meta = path.symlink_metadata().map_err(|_| Unavailable)?;
            if meta.is_dir() {
                pending.push(path);
            } else if meta.is_file() {
                bytes = bytes.saturating_add(meta.len());
                if bytes > DISK_BYTES || meta.len() > FILE_BYTES {
                    return Err(Limit);
                }
            } else {
                return Err(Unsupported);
            }
        }
    }
    Ok(bytes)
}

pub(super) fn check(cancelled: &AtomicBool, deadline: Instant) -> Result<(), Error> {
    if cancelled.load(Ordering::Acquire) {
        return Err(Cancelled);
    }
    if Instant::now() >= deadline {
        return Err(Timeout);
    }
    Ok(())
}

fn io_error(_: io::Error) -> Error {
    Unavailable
}

pub(super) fn input(bytes: &[u8]) -> Result<Stdio, Error> {
    let mut file = tempfile::tempfile().map_err(io_error)?;
    file.write_all(bytes).map_err(io_error)?;
    file.rewind().map_err(io_error)?;
    Ok(file.into())
}

pub(super) enum Pack<'a> {
    Tip(&'a str),
    Outgoing(&'a str, &'a LocalObjects),
    Missing(&'a [u8], &'a LocalObjects),
}

pub(super) fn stage(
    source: &Scratch,
    contents: Pack<'_>,
    width: usize,
    cancelled: &AtomicBool,
    deadline: Instant,
) -> Result<(Scratch, String), Error> {
    space(source.root())?;
    let mut export = source.git();
    export.args([
        "pack-objects",
        "--stdout",
        "--threads=1",
        "--window-memory=32m",
    ]);
    if !matches!(contents, Pack::Tip(_)) {
        export.args(["--no-reuse-delta", "--no-reuse-object"]);
    }
    if let Pack::Outgoing(_, local) = &contents {
        export.env("GIT_OBJECT_DIRECTORY", &local.path);
    }
    let (stdin, base) = match contents {
        Pack::Tip(tip) | Pack::Outgoing(tip, _) => {
            operation::oid(tip.as_bytes(), width).ok_or(Unsupported)?;
            export.arg("--revs");
            (input(format!("{tip}\n").as_bytes())?, None)
        }
        // Literal OIDs only. No revision traversal and no thin deltas.
        Pack::Missing(ids, local) => (input(ids)?, Some(local)),
    };
    let bytes = trusted::run_until(export, stdin, FILE_BYTES as usize, cancelled, deadline)?;
    let mut pack = tempfile::tempfile().map_err(io_error)?;
    pack.write_all(&bytes).map_err(io_error)?;
    drop(bytes);
    unpack(pack, base, width, cancelled, deadline)
}

/// Opening a local recovery pack must prove completeness without using
/// the checkout as an alternate, just as a received pack does.
pub(crate) fn open_pack(bytes: &[u8], width: usize) -> Result<(Scratch, String), Error> {
    let deadline = Instant::now() + crate::cmd::GIT_TIMEOUT;
    let cancelled = &AtomicBool::new(false);
    let mut pack = tempfile::tempfile().map_err(io_error)?;
    pack.write_all(bytes).map_err(io_error)?;
    let (scratch, hash) = unpack(pack, None, width, cancelled, deadline)?;
    disk(scratch.root(), cancelled, deadline)?;
    verify(&scratch, None, cancelled, deadline)?;
    Ok((scratch, hash))
}

fn unpack(
    mut pack: fs::File,
    base: Option<&LocalObjects>,
    width: usize,
    cancelled: &AtomicBool,
    deadline: Instant,
) -> Result<(Scratch, String), Error> {
    pack.rewind().map_err(io_error)?;
    let staging = Scratch::new(width, cancelled)?;
    let mut import = staging.git();
    trusted::limit_file(&mut import, FILE_BYTES);
    import
        .args(["index-pack", "--strict", "--stdin", "--threads=1"])
        .arg(format!("--max-input-size={}", FILE_BYTES));
    if let Some(local) = base {
        // Only this local strict check can resolve parents outside the
        // new pack. Git splits unquoted alternate paths at ':'.
        use std::fmt::Write as _;
        use std::os::unix::ffi::OsStrExt;
        let mut quoted = String::from("\"");
        for byte in local.path.as_os_str().as_bytes() {
            write!(quoted, "\\{byte:03o}").map_err(|_| Failed)?;
        }
        quoted.push('"');
        import.env("GIT_ALTERNATE_OBJECT_DIRECTORIES", quoted);
    }
    let reply = trusted::run_until(import, pack.into(), 128, cancelled, deadline)?;
    let hash = reply
        .strip_prefix(b"pack\t")
        .and_then(|b| b.strip_suffix(b"\n"))
        .and_then(|id| operation::oid(id, width))
        .ok_or(Failed)?;
    Ok((staging, hash))
}

pub(super) struct LocalObjects {
    pub(super) path: PathBuf,
    dir: fs::File,
}

impl LocalObjects {
    pub(super) fn open(checkout: &Checkout) -> Result<Self, Error> {
        // The caller verifies Git routing around the operation. Only
        // re-open the local store for each batch of object reads.
        let common = open_dir(&checkout.layout().common).map_err(|_| Changed)?;
        let path = checkout.layout().common.join("objects");
        let dir = keepdeck_fs::beneath::open_beneath(&common, Path::new("objects"))
            .map_err(|_| Unsupported)?;
        if stat_of(&dir).map_err(io_error)?.kind != Kind::Dir
            || !matches!(
                stat_beneath(&dir, Path::new("info/alternates")),
                Err(e) if e.kind() == io::ErrorKind::NotFound
            )
        {
            return Err(Unsupported);
        }
        operation::exists(&dir, "pack", Kind::Dir).map_err(|_| Unsupported)?;
        Ok(Self { path, dir })
    }

    pub(super) fn verify(&self, checkout: &Checkout) -> Result<(), Error> {
        let current = Self::open(checkout)?;
        let held = stat_of(&self.dir).map_err(io_error)?;
        let now = stat_of(&current.dir).map_err(io_error)?;
        if (held.dev, held.ino) != (now.dev, now.ino) {
            return Err(Changed);
        }
        Ok(())
    }
}

/// Never give a transport the checkout's object directory. Repack the
/// approved tip locally without reusing deltas against unrelated objects.
pub(super) fn outgoing(
    checkout: &Checkout,
    tip: &str,
    width: usize,
    cancelled: &AtomicBool,
) -> Result<Scratch, Error> {
    let deadline = Instant::now() + crate::cmd::GIT_TIMEOUT;
    check(cancelled, deadline)?;
    checkout.verify().map_err(|_| Changed)?;
    let local = LocalObjects::open(checkout)?;
    let source = Scratch::new(width, cancelled)?;
    let (scratch, _) = stage(
        &source,
        Pack::Outgoing(tip, &local),
        width,
        cancelled,
        deadline,
    )?;
    local.verify(checkout)?;
    checkout.verify().map_err(|_| Changed)?;
    disk(scratch.root(), cancelled, deadline)?;
    verify(&scratch, Some(tip), cancelled, deadline)?;
    Ok(scratch)
}

pub(super) fn verify(
    scratch: &Scratch,
    tip: Option<&str>,
    cancelled: &AtomicBool,
    deadline: Instant,
) -> Result<(), Error> {
    let local = |args: &[&str], cap| {
        let mut git = scratch.git();
        git.args(args);
        trusted::run_until(git, Stdio::null(), cap, cancelled, deadline).map_err(Error::from)
    };
    let sizes = local(
        &[
            "cat-file",
            "--batch-all-objects",
            "--unordered",
            "--batch-check=%(objectsize)",
        ],
        OBJECTS * 21,
    )?;
    inventory(&sizes)?;
    let mut args = vec![
        "fsck",
        "--strict",
        "--full",
        "--no-reflogs",
        "--no-dangling",
        "--no-progress",
    ];
    if let Some(tip) = tip {
        // Only this closure may be visible to a network-enabled command.
        args.extend(["--unreachable", tip]);
    }
    let output = local(&args, 1024)?;
    if tip.is_some() && !output.is_empty() {
        return Err(Unsupported);
    }
    Ok(())
}

// A pack counts each object once. Materializing a tree writes a separate
// file at each path, including every use of a repeated blob or subtree.
pub(in crate::operation::remote) fn check_checkout(
    store: &Scratch,
    oid: &str,
    cancelled: &AtomicBool,
) -> Result<(), Error> {
    space(store.root())?;
    checkout_with_limit(store, oid, cancelled, DISK_BYTES)
}

fn checkout_with_limit(
    store: &Scratch,
    oid: &str,
    cancelled: &AtomicBool,
    remaining: u64,
) -> Result<(), Error> {
    let mut list = store.git();
    list.args(["ls-tree", "-r", "-z", "--long", oid, "--"]);
    let rows = trusted::run(list, Stdio::null(), crate::compare::MAX_BYTES, cancelled)?;
    check_materialization(&rows, remaining, false)
}

pub(crate) fn check_materialization(
    rows: &[u8],
    mut remaining: u64,
    allow_gitlinks: bool,
) -> Result<(), Error> {
    for row in rows.split_inclusive(|b| *b == 0) {
        // A non-recursive clone leaves the submodule directory empty.
        if allow_gitlinks && row.starts_with(b"160000 commit ") && row.ends_with(&[0]) {
            continue;
        }
        operation::branch::check_tree_modes(row).map_err(|_| Unsupported)?;
        let header = row.split(|&b| b == b'\t').next().ok_or(Failed)?;
        let size = header.rsplit(|&b| b == b' ').next().ok_or(Failed)?;
        let bytes = std::str::from_utf8(size)
            .map_err(|_| Failed)?
            .parse::<u64>()
            .map_err(|_| Failed)?;
        remaining = remaining.checked_sub(bytes).ok_or(Limit)?;
    }
    Ok(())
}

#[cfg(test)]
#[test]
fn checkout_limit_counts_repeated_files_before_extracting_any_bytes() {
    let cancelled = AtomicBool::new(false);
    let store = Scratch::new(40, &cancelled).unwrap();
    let dir = store.root();
    let blob = crate::support::git(dir, &["hash-object", "-w", "--stdin"], b"12345678");
    let tree = crate::support::tree(dir, &[
        ("100644 blob", &blob, b"one"),
        ("100755 blob", &blob, b"two\t3"),
    ]);
    assert_eq!(checkout_with_limit(&store, &tree, &cancelled, 15), Err(Limit));
    assert_eq!(checkout_with_limit(&store, &tree, &cancelled, 16), Ok(()));
}

fn inventory(raw: &[u8]) -> Result<(), Error> {
    let mut total = 0u64;
    for (n, line) in std::str::from_utf8(raw)
        .map_err(|_| Failed)?
        .split_inclusive('\n')
        .enumerate()
    {
        let size = line
            .strip_suffix('\n')
            .ok_or(Failed)?
            .parse::<u64>()
            .map_err(|_| Failed)?;
        total = total.saturating_add(size);
        if n >= OBJECTS || total > LOGICAL_BYTES {
            return Err(Limit);
        }
    }
    Ok(())
}
