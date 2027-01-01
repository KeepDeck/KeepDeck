//! Two matching observations for a UI refresh. Neither an atomic read nor
//! authority for a write. In particular Git can change after the last probe.

use crate::checkout::Checkout;
use crate::operation::{self, Operation};
use crate::refs::{self, Reference};
use crate::repo;
use crate::status::{self, RepoStatus, StatusEntry, StatusKind};
use keepdeck_fs::beneath::{open_dir, stat_beneath, Kind, Stat};
use std::collections::hash_map::RandomState;
use std::collections::HashSet;
use std::ffi::OsStr;
use std::fs::File;
use std::hash::{BuildHasher, Hash, Hasher};
use std::io::{self, ErrorKind};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::sync::OnceLock;

mod resolved;
mod worktree;
pub use worktree::WorktreeFile;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Snapshot {
    pub status: RepoStatus,
    /// Readable worktree sides in status order, keyed by their original row.
    pub worktree: Vec<WorktreeFile>,
    pub refs: Option<Vec<Reference>>,
    pub creation: Option<refs::BranchCreation>,
    /// HEAD, visible refs, creation point and shallow boundary within this checkout.
    pub graph_version: Option<String>,
    pub shallow: Option<Shallow>,
    pub operation: Option<Operation>,
    /// Matches one observed conflict step, not a claim about its author.
    pub stop: Option<[u8; 32]>,
    /// Confirmed resolve-undo paths for this step, including paths absent
    /// from status. An empty list says nothing about whether Git can proceed.
    pub resolved: Vec<Vec<u8>>,
    /// Process-local change detector for the visible state, including WIP
    /// metadata. Does not fingerprint file contents or the entire index.
    pub version: String,
}

impl Snapshot {
    /// Compare visible changes across process restarts. Like the status
    /// itself this covers staged identities and working file metadata.
    /// A tag created between observations must not change this value.
    pub fn changes_id(&self) -> u64 {
        let mut hash = std::collections::hash_map::DefaultHasher::new();
        self.status.entries.hash(&mut hash);
        for file in &self.worktree {
            file.index.hash(&mut hash);
            hash_stat(file.stat, &mut hash);
        }
        hash.finish()
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SnapshotError {
    Changed,
    /// Git needed a clean conversion disabled in the frozen configuration.
    ExternalFilter,
    Unavailable,
}

use SnapshotError::{Changed, Unavailable};

/// Boundary captured with the graph version. A deepening fetch can
/// expose more parents without moving a single ref.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Shallow(Option<Stat>);

impl Shallow {
    pub fn is_shallow(&self) -> bool {
        self.0.is_some()
    }

    pub(crate) fn file_len(&self) -> u64 {
        self.0.map_or(0, |stat| stat.len)
    }

    fn read(checkout: &Checkout) -> Result<Self, SnapshotError> {
        let common = open_dir(&checkout.layout().common).map_err(|_| Unavailable)?;
        match stat_beneath(&common, Path::new("shallow")) {
            Ok(stat) if stat.kind == Kind::File => Ok(Self(Some(stat))),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(Self(None)),
            _ => Err(Unavailable),
        }
    }

    pub fn verify(&self, checkout: &Checkout) -> Result<(), SnapshotError> {
        if Self::read(checkout)? == *self {
            Ok(())
        } else {
            Err(Changed)
        }
    }
}

/// Revalidate a full checkout before offering an index edit. A required
/// external clean conversion makes this observation unavailable.
pub fn read_for_index(checkout: &Checkout) -> Result<Snapshot, SnapshotError> {
    if checkout.selected() != checkout.layout().root {
        return Err(Unavailable);
    }
    read(checkout, true)
}

/// Only a full checkout can include refs and operation markers. A selection
/// below it always keeps the original status pathspec, whatever the caller asks.
pub fn read(checkout: &Checkout, include_shared: bool) -> Result<Snapshot, SnapshotError> {
    read_with_history(checkout, include_shared, |_| {})
}

/// Let a reader start a shallow walk after the first observation. These
/// ordered commit IDs are provisional until both passes and the final
/// checkout verification agree. Never publish that walk on error.
pub fn read_with_history(
    checkout: &Checkout,
    include_shared: bool,
    start: impl FnOnce(&Snapshot),
) -> Result<Snapshot, SnapshotError> {
    let mut start = Some(start);
    checkout.verify().map_err(|_| Changed)?;
    let private = open_dir(&checkout.layout().private).map_err(|_| Unavailable)?;
    let common = open_dir(&checkout.layout().common).map_err(|_| Unavailable)?;
    let mut modes: Option<(Stat, bool)> = None;
    let references = (include_shared && checkout.selected() == checkout.layout().root)
        .then(|| refs::Reader::new(checkout.selected()));
    let result = open_dir(checkout.selected())
        .map_err(|_| Unavailable)
        .and_then(|dir| {
            twice(|files| {
                let before = Stamps::read(&private, &common)?;
                // Share the mode scan only for an unchanged index.
                // Neither the status nor its filter configuration is cached.
                let cached = modes
                    .filter(|(stat, _)| Some(*stat) == before.index)
                    .map(|(_, value)| value);
                let item = observe(checkout, &dir, references.as_ref(), cached, files);
                // A branch switch or a config write can fail the status read
                // itself. That is a race, not an unreadable repository.
                if before != Stamps::read(&private, &common)? {
                    return Err(Changed);
                }
                let item = item?;
                if let Some(start) = start.take() {
                    if matches!(item.shallow, Some(Shallow(Some(_)))) {
                        start(&item);
                    }
                }
                modes = before
                    .index
                    .map(|stat| (stat, item.status.submodules_unchecked));
                Ok(item)
            })
        });
    checkout.verify().map_err(|_| Changed)?;
    result
}

/// Files Git rewrites on an ordinary commit, switch or configuration change.
#[derive(Eq, PartialEq)]
struct Stamps {
    index: Option<Stat>,
    head: Option<Stat>,
    worktree_config: Option<Stat>,
    config: Option<Stat>,
}

impl Stamps {
    fn read(private: &File, common: &File) -> Result<Self, SnapshotError> {
        let stamp = |dir, name| match stat_beneath(dir, Path::new(name)) {
            Ok(stat) => Ok(Some(stat)),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
            Err(_) => Err(Unavailable),
        };
        Ok(Self {
            index: status::index_stamp(private).map_err(|_| Unavailable)?,
            head: stamp(private, "HEAD")?,
            worktree_config: stamp(private, "config.worktree")?,
            config: stamp(common, "config")?,
        })
    }
}

fn twice(
    mut observe: impl FnMut(Option<&mut Vec<WorktreeFile>>) -> Result<Snapshot, SnapshotError>,
) -> Result<Snapshot, SnapshotError> {
    // Both passes hash every stamp. Only the final one retains names and
    // stamps for later comparisons, without a third walk of the directory.
    let first = observe(None)?;
    let mut files = Vec::new();
    let mut second = observe(Some(&mut files))?;
    if first != second {
        return Err(Changed);
    }
    second.worktree = files;
    Ok(second)
}

fn observe(
    checkout: &Checkout,
    dir: &File,
    references: Option<&refs::Reader<'_>>,
    cached_modes: Option<bool>,
    files: Option<&mut Vec<WorktreeFile>>,
) -> Result<Snapshot, SnapshotError> {
    let path = checkout.selected();
    let (status, config) = status::read(path, checkout.layout(), cached_modes).map_err(|e| match e {
        crate::GitError::ExternalFilter => SnapshotError::ExternalFilter,
        _ => Unavailable,
    })?;
    // A ref alone doesn't guarantee its commit still exists. None is valid
    // for an unborn branch only.
    if repo::head_commit(path).map_err(|_| Unavailable)? != status.oid {
        return Err(Changed);
    }
    let (refs, creation, operation) = if let Some(reader) = references {
        let listing = reader.read().map_err(|_| Unavailable)?;
        let creation = if let Some(branch) = status.branch.as_deref() {
            let current = listing
                .public
                .iter()
                .find(|r| r.name.strip_prefix(b"refs/heads/") == Some(branch));
            if current.map(|r| &r.oid) != status.oid.as_ref() {
                return Err(Changed);
            }
            current.and_then(|r| listing.creation(r))
        } else {
            None
        };
        let operation = operation::read_inside_verification(checkout).map_err(|_| Unavailable)?;
        (Some(listing.public), creation, Some(operation))
    } else {
        (None, None, None)
    };

    static SEED: OnceLock<RandomState> = OnceLock::new();
    let mut hash = SEED.get_or_init(RandomState::new).build_hasher();
    let selected = dir.metadata().map_err(|_| Unavailable)?;
    (selected.dev(), selected.ino()).hash(&mut hash);
    // Take the graph token before mixing in worktree state. Even a large
    // reference list only goes through the hasher once per observation.
    (&status.branch, &status.oid, &refs, &creation).hash(&mut hash);
    let shallow = refs.as_ref().map(|_| Shallow::read(checkout)).transpose()?;
    let graph_version = shallow.map(|boundary| {
        if let Some(stat) = boundary.0 {
            hash_stat(stat, &mut hash);
        }
        format!("{:016x}", hash.finish())
    });
    // HEAD plus the visible changes carry the staged modes, OIDs and conflict
    // stages. The unchecked flag is part of the visible status too.
    let resolved = operation
        .as_ref()
        .and_then(|op| resolved::read(path, op, &status))
        .unwrap_or_default();
    let stop = operation
        .as_ref()
        .and_then(|op| stop_marker(checkout, &status, op));
    (&status, &operation, &resolved, config, stop).hash(&mut hash);
    hash_worktree(dir, &status.entries, &mut hash, files)?;
    Ok(Snapshot {
        status,
        worktree: Vec::new(),
        refs,
        creation,
        graph_version,
        shallow,
        operation,
        stop,
        resolved,
        version: format!("{:016x}", hash.finish()),
    })
}

// A new merge of the same target may have identical HEAD, index and conflict
// stages. Both passes of the snapshot must see the same marker instance.
// Staging a resolution alone must not break the link to the observed stop.
fn stop_marker(checkout: &Checkout, status: &RepoStatus, op: &Operation) -> Option<[u8; 32]> {
    use sha2::{Digest, Sha256};
    let names: &[&str] = match op {
        Operation::Merge { .. } => &["MERGE_HEAD"],
        Operation::CherryPick {
            head: Some(_),
            sequenced: false,
        } => &["CHERRY_PICK_HEAD", "MERGE_MSG", "AUTO_MERGE"],
        Operation::Revert {
            head: Some(_),
            sequenced: false,
        } => &["REVERT_HEAD", "MERGE_MSG", "AUTO_MERGE"],
        Operation::Rebase {
            backend: operation::RebaseBackend::Merge,
            ..
        } => &[
            "rebase-merge/orig-head",
            "rebase-merge/head-name",
            "rebase-merge/onto",
            "REBASE_HEAD",
        ],
        _ => return None,
    };
    let private = open_dir(&checkout.layout().private).ok()?;
    let mut hash = Sha256::new();
    hash.update(b"keepdeck-conflict-stop-v1\0");
    hash.update(crate::index::state_digest(
        status.branch.as_deref(),
        status.oid.as_deref(),
        op,
    ));
    for name in names {
        let marker = stat_beneath(&private, Path::new(name)).ok()?;
        if marker.kind != Kind::File {
            return None;
        }
        hash.update(marker.dev.to_le_bytes());
        hash.update(marker.ino.to_le_bytes());
        hash.update(marker.changed.0.to_le_bytes());
        hash.update(marker.changed.1.to_le_bytes());
    }
    Some(hash.finalize().into())
}

fn hash_worktree(
    dir: &File,
    entries: &[StatusEntry],
    hash: &mut impl Hasher,
    mut files: Option<&mut Vec<WorktreeFile>>,
) -> Result<(), SnapshotError> {
    // A staged change can still report a nonzero worktree mode at a name
    // moved away by a separate unstaged rename. A copy leaves its source.
    let moved: HashSet<_> = entries
        .iter()
        .filter(|entry| entry.unstaged == 'R')
        .filter_map(|entry| entry.orig_path.as_deref())
        .collect();
    for (index, entry) in entries.iter().enumerate() {
        // After rm --cached a visible file has its own untracked entry.
        let mode = match &entry.kind {
            StatusKind::Untracked => None,
            StatusKind::Ordinary(pair) | StatusKind::RenameOrCopy { tracked: pair, .. } => {
                Some(pair.worktree_mode)
            }
            StatusKind::Unmerged(conflict) => Some(conflict.worktree_mode),
        };
        if mode == Some(0) {
            continue;
        }
        let path = Path::new(OsStr::from_bytes(&entry.path));
        let stat = match stat_beneath(dir, path) {
            Ok(stat) => stat,
            Err(error)
                if error.kind() == ErrorKind::NotFound
                    && entry.unstaged == '.'
                    && mode.is_some()
                    && moved.contains(entry.path.as_ref()) =>
            {
                continue
            }
            Err(error) => return Err(failure(error)),
        };
        hash_stat(stat, hash);
        if let Some(files) = &mut files {
            if mode.is_none() || entry.unstaged != '.' {
                files.push(WorktreeFile {
                    index,
                    path: entry.path.clone(),
                    mode,
                    stat,
                });
            }
        }
    }
    Ok(())
}

fn failure(error: io::Error) -> SnapshotError {
    match error.kind() {
        ErrorKind::NotFound | ErrorKind::NotADirectory => Changed,
        _ => Unavailable,
    }
}

fn hash_stat(stat: Stat, hash: &mut impl Hasher) {
    (
        std::mem::discriminant(&stat.kind),
        stat.dev,
        stat.ino,
        stat.len,
        stat.runnable,
        stat.modified,
        stat.changed,
    )
        .hash(hash);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, process::Command};

    #[test]
    fn rejects_a_change_between_observations_even_when_porcelain_is_identical() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path();
        assert!(Command::new("git")
            .current_dir(path)
            .env_clear()
            .env("PATH", keepdeck_env::augmented_path())
            .env("HOME", path)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_TEMPLATE_DIR", "")
            .args(["init", "-q", "-b", "main"])
            .status()
            .unwrap()
            .success());
        let checkout = Checkout::open(path).unwrap();
        let dir = open_dir(checkout.selected()).unwrap();
        let file = path.join("new");
        fs::write(&file, "first").unwrap();
        let result = twice(|files| {
            let item = observe(&checkout, &dir, None, None, files)?;
            fs::write(&file, "longer").unwrap();
            Ok(item)
        });
        assert_eq!(result, Err(Changed));

        let entry = status::status(path).unwrap().entries.remove(0);
        fs::remove_file(file).unwrap();
        let mut hash = RandomState::new().build_hasher();
        assert_eq!(hash_worktree(&dir, &[entry], &mut hash, None), Err(Changed));
    }

    #[test]
    fn refuses_a_parent_replaced_with_a_symlink_even_if_the_child_exists_there() {
        let selected = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        fs::write(outside.path().join("child"), "outside").unwrap();
        std::os::unix::fs::symlink(outside.path(), selected.path().join("parent")).unwrap();
        let entry = StatusEntry {
            path: b"parent/child".as_slice().into(),
            orig_path: None,
            staged: '.',
            unstaged: '.',
            kind: StatusKind::Untracked,
        };
        let dir = open_dir(selected.path()).unwrap();
        let mut hash = RandomState::new().build_hasher();
        assert!(hash_worktree(&dir, &[entry], &mut hash, None).is_err());
    }
}
