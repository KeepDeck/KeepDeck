//! Resolve one exact unmerged path. Git edits a private copy. Publish the
//! index only once the chosen working version is installed and reversible.
use super::{observe, regular, save, Checkout, Error, Stage};
use crate::{
    blob::{self, Body},
    cmd, guard, index, snapshot,
    status::StatusKind,
};
use keepdeck_fs::beneath::{open_beneath, open_dir, stat_at, stat_beneath, stat_of, Kind, Stat};
use std::ffi::OsStr;
use std::fs::File;
use std::io::{Seek, Write};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::sync::atomic::AtomicBool;

use Error::{Changed, TooLarge, Unavailable, Uncertain, Unsupported};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Choice {
    Working,
    Ours,
    Theirs,
    Delete,
}

impl From<index::Error> for Error {
    fn from(error: index::Error) -> Self {
        match error {
            index::Error::Changed => Changed,
            index::Error::Busy => Self::Busy,
            index::Error::Unsupported | index::Error::Invalid => Unsupported,
            index::Error::TooLarge => TooLarge,
            index::Error::Uncertain => Uncertain,
            _ => Unavailable,
        }
    }
}

// Hash the bytes already read through the pinned directory, never ask Git
// to reopen a path which might now name something outside the checkout.
fn store(root: &Path, edit: &index::Edit<'_>, path: &Path, bytes: &[u8]) -> Result<String, Error> {
    let (mut git, shown) =
        guard::guarded_command(root, &["hash-object", "-w", "--stdin"]).map_err(|_| Unsupported)?;
    git.env("GIT_INDEX_FILE", &edit.index)
        .arg("--path")
        .arg(path);
    let mut input = tempfile::tempfile()?;
    input.write_all(bytes)?;
    input.rewind()?;
    let out = cmd::run_interruptible(
        git,
        input.into(),
        shown,
        Some(65),
        Some(cmd::GIT_TIMEOUT),
        None,
    )
    .map_err(|_| Unsupported)?;
    if out.truncated {
        return Err(Unavailable);
    }
    Ok(index::parse_oid(out.bytes)?)
}

// A manual edit can leave just one boundary, including the diff3 base.
// Check the actual working text independently of reconstructed blocks.
fn check_markers(edit: &index::Edit<'_>, paths: &[Vec<u8>], bytes: &[u8]) -> Result<(), Error> {
    if bytes.contains(&0) {
        return Ok(());
    }
    let attr = edit.git(
        &["check-attr", "-z", "--stdin", "conflict-marker-size"],
        paths,
        1024 * 1024,
    )?;
    let value = attr.split(|b| *b == 0).nth(2).ok_or(Unavailable)?;
    let size = std::str::from_utf8(value)
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .filter(|&n| n > 0)
        .unwrap_or(7);
    for line in bytes.split(|b| *b == b'\n') {
        let line = line.trim_ascii_start();
        let Some(&mark @ (b'<' | b'|' | b'=' | b'>')) = line.first() else {
            continue;
        };
        let count = line.iter().take_while(|&&b| b == mark).count();
        if (count >= 7 || count == size) && line.get(count).is_none_or(u8::is_ascii_whitespace) {
            return Err(Unsupported);
        }
    }
    Ok(())
}

fn listing(edit: &index::Edit<'_>) -> Result<Vec<u8>, Error> {
    Ok(edit.git(
        &["ls-files", "--sparse", "-v", "--stage", "-z"],
        &[],
        index::INDEX_BYTES,
    )?)
}

fn update(edit: &index::Edit<'_>, path: &[u8], result: Option<&Stage>) -> Result<(), Error> {
    let before = listing(edit)?;
    let mut expected = Vec::new();
    if let Some(stage) = result {
        let mut record = format!("{:o} {}\t", stage.mode, stage.oid).into_bytes();
        record.extend_from_slice(path);
        edit.git(&["update-index", "-z", "--index-info"], &[record], 0)?;
        expected = format!("H {:06o} {} 0", stage.mode, stage.oid).into_bytes();
    } else {
        edit.git(
            &["update-index", "--force-remove", "-z", "--stdin"],
            &[path.to_vec()],
            0,
        )?;
    }
    let after = listing(edit)?;
    // No directory/file replacement may silently clear another entry.
    let other = |line: &&[u8]| line.splitn(2, |b| *b == b'\t').nth(1) != Some(path);
    let old = before.split(|b| *b == 0).filter(other);
    let new = after.split(|b| *b == 0).filter(other);
    if !old.eq(new) {
        return Err(Unsupported);
    }
    let mut selected = after.split(|b| *b == 0).filter(|line| !other(line));
    if result.is_some() {
        let actual = selected.next().ok_or(Changed)?;
        if actual.split(|b| *b == b'\t').next() != Some(&expected) {
            return Err(Changed);
        }
    }
    if selected.next().is_some() {
        return Err(Changed);
    }
    Ok(())
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn delete(
    parent: &File,
    name: &OsStr,
    file: &File,
    stamp: Stat,
    bytes: &[u8],
    commit: impl FnOnce() -> Result<(), Error>,
) -> Result<(), Error> {
    use rustix::fs::{renameat_with, unlinkat, AtFlags, RenameFlags};
    let backup = save::scratch_name();
    let backup = OsStr::new(&backup);
    renameat_with(parent, name, parent, backup, RenameFlags::NOREPLACE).map_err(|_| Changed)?;
    let moved = stat_at(parent, backup).map_err(|_| Uncertain)?;
    let outcome = if moved
        == (Stat {
            changed: moved.changed,
            ..stamp
        })
        && save::matches(file, moved, bytes).is_ok()
        && save::replaceable(file).is_ok()
        && stat_at(parent, name).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
    {
        commit()
    } else {
        Err(Changed)
    };
    if stat_at(parent, backup).ok() != Some(moved) || outcome == Err(Uncertain) {
        return Err(Uncertain);
    }
    if let Err(error) = outcome {
        renameat_with(parent, backup, parent, name, RenameFlags::NOREPLACE)
            .map_err(|_| Uncertain)?;
        return Err(error);
    }
    if !stat_at(parent, name).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound) {
        return Err(Uncertain);
    }
    unlinkat(parent, backup, AtFlags::empty()).map_err(|_| Uncertain)?;
    parent.sync_all().map_err(|_| Uncertain)
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn failed_index_publication_restores_a_deleted_file_without_overwriting_a_new_one() {
    let tmp = tempfile::tempdir().unwrap();
    let parent = open_dir(tmp.path()).unwrap();
    let name = OsStr::new("file");
    let path = tmp.path().join(name);
    std::fs::write(&path, "original").unwrap();
    let file = File::open(&path).unwrap();
    for race in [false, true] {
        let result = delete(
            &parent,
            name,
            &file,
            stat_of(&file).unwrap(),
            b"original",
            || {
                assert!(!path.exists());
                if race {
                    std::fs::write(&path, "external").unwrap();
                }
                Err(Changed)
            },
        );
        if race {
            assert_eq!(result, Err(Uncertain));
            assert_eq!(std::fs::read(&path).unwrap(), b"external");
            let backup = std::fs::read_dir(tmp.path())
                .unwrap()
                .map(|entry| entry.unwrap().path())
                .find(|other| other != &path)
                .unwrap();
            assert_eq!(std::fs::read(backup).unwrap(), b"original");
        } else {
            assert_eq!(result, Err(Changed));
            assert_eq!(std::fs::read(&path).unwrap(), b"original");
        }
    }
}

/// The caller confirms the choice, holds the checkout write permit, and
/// supplies the content stamp for a previously opened text conflict.
pub fn resolve(
    checkout: &Checkout,
    version: &str,
    index: usize,
    choice: Choice,
    expected: Option<&str>,
) -> Result<(), Error> {
    let layout = checkout.layout();
    if checkout.selected() != layout.root {
        return Err(Unsupported);
    }
    let active = AtomicBool::new(false);
    let base = index::Base::read(checkout)?;
    let private = open_dir(&layout.private)?;
    let mut lock = index::FileLock::index(&private)?;
    let mut head = index::Head::acquire(&base)?;
    let mut inputs = index::Inputs::index_only(layout)?;
    let original_index = open_beneath(&private, Path::new("index"))?;
    save::replaceable(&original_index)?;
    save::compatible(
        &original_index,
        &open_beneath(&private, Path::new("index.lock"))?,
    )?;
    let snap = snapshot::read_for_index(checkout)?;
    if snap.version != version {
        return Err(Changed);
    }
    let row = snap.status.entries.get(index).ok_or(Changed)?;
    let StatusKind::Unmerged(conflict) = &row.kind else {
        return Err(Unsupported);
    };
    let raw = &row.path;
    if raw
        .split(|b| *b == b'/')
        .any(|p| p.eq_ignore_ascii_case(b".git"))
    {
        return Err(Unsupported);
    }
    let path = Path::new(OsStr::from_bytes(raw));
    let name = path.file_name().ok_or(Changed)?;
    let root = open_dir(&layout.root)?;
    let parent = match path.parent().filter(|p| !p.as_os_str().is_empty()) {
        Some(p) => open_beneath(&root, p).map_err(|_| Changed)?,
        None => root.try_clone()?,
    };
    if stat_of(&parent)?.kind != Kind::Dir {
        return Err(Unsupported);
    }
    let current = snap.worktree.iter().find(|f| f.index == index);
    let selected = match choice {
        Choice::Ours if conflict.ours.mode != 0 => Some(&conflict.ours),
        Choice::Theirs if conflict.theirs.mode != 0 => Some(&conflict.theirs),
        Choice::Ours | Choice::Theirs => return Err(Unsupported),
        Choice::Delete | Choice::Working => None,
    };
    let stages = [&conflict.ours, &conflict.base, &conflict.theirs];
    let gitlink = selected.is_some_and(|s| s.mode == 0o160000)
        && stages.iter().all(|s| matches!(s.mode, 0 | 0o160000));
    if gitlink {
        if current.is_some_and(|w| w.stat.kind != Kind::Dir) {
            return Err(Unsupported);
        }
    } else if stages.iter().any(|s| s.mode != 0 && !regular(s.mode))
        || current.is_some_and(|w| w.stat.kind != Kind::File)
        || (current.is_none() && choice != Choice::Delete)
        || (current.is_some()
            && choice == Choice::Delete
            && conflict.ours.mode != 0
            && conflict.theirs.mode != 0)
    {
        return Err(Unsupported);
    }
    if let Some(stamp) = expected {
        if observe(checkout, version, index, &active)?.token != stamp {
            return Err(Changed);
        }
    }

    let mut edit = index::Edit::new(&base, &mut inputs, true)?;
    edit.standalone()?;
    let mut replacement = None;
    let mut working = Vec::new();
    let mut file = None;
    let mut result = selected.cloned();
    if let Some(item) = current.filter(|_| !gitlink) {
        working = match item.read(checkout, &active)? {
            Body::Bytes(bytes) => bytes,
            Body::TooLarge { .. } => return Err(TooLarge),
            _ => return Err(Unsupported),
        };
        let original = open_beneath(&root, path).map_err(|_| Changed)?;
        save::matches(&original, item.stat, &working)?;
        let paths = [raw.to_vec()];
        if choice == Choice::Working || selected.is_some() {
            edit.attributes(&paths)?;
        }
        if choice == Choice::Working {
            check_markers(&edit, &paths, &working)?;
            let mode = if item.stat.runnable {
                0o100755
            } else {
                0o100644
            };
            result = Some(Stage {
                mode,
                oid: store(&layout.root, &edit, path, &working)?.into(),
            });
        } else {
            let mode = save::replaceable(&original)?;
            if let Some(stage) = selected {
                let bytes = match blob::read_oid(&layout.root, &stage.oid, stage.mode, &active)
                    .map_err(|_| Unavailable)?
                {
                    Body::Bytes(bytes) => bytes,
                    Body::TooLarge { .. } => return Err(TooLarge),
                    _ => return Err(Unsupported),
                };
                if store(&layout.root, &edit, path, &bytes)? != stage.oid.as_ref() {
                    return Err(Unsupported);
                }
                let mode = if stage.mode == 0o100755 {
                    mode | 0o100 | ((mode & 0o444) >> 2)
                } else {
                    mode & !0o111
                };
                replacement = Some((save::Pending::write(&parent, mode, &bytes)?, bytes));
            }
        }
        if result.is_some() {
            edit.attributes(&paths)?;
        }
        file = Some(original);
    }

    update(&edit, raw, result.as_ref())?;
    lock.write(&edit.index, inputs.mode)?;
    let (stamp, digest) = lock.digest()?;
    base.verify(checkout)?;
    inputs.verify(layout, &[])?;
    head.verify()?;
    lock.verify(stamp, digest)?;
    let commit = || {
        // A writer ignoring index.lock may have replaced the index while
        // we installed the chosen file. Abort and restore in that case.
        inputs.verify(layout, &[])?;
        head.verify()?;
        lock.publish(stamp).map_err(Error::from)
    };
    if let Some(item) = current {
        if stat_beneath(&root, path).ok() != Some(item.stat)
            || stat_at(&parent, name).ok() != Some(item.stat)
        {
            return Err(Changed);
        }
        if let Some(file) = file {
            save::matches(&file, item.stat, &working)?;
            if let Some((pending, bytes)) = replacement {
                return pending.publish(name, &file, (item.stat, &working), &bytes, commit);
            }
            if choice != Choice::Working {
                #[cfg(any(target_os = "linux", target_os = "macos"))]
                return delete(&parent, name, &file, item.stat, &working, commit);
                #[cfg(not(any(target_os = "linux", target_os = "macos")))]
                return Err(Unsupported);
            }
        }
    } else if !stat_beneath(&root, path).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound) {
        return Err(Changed);
    }
    commit()
}
