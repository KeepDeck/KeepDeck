//! Exact worktree images for a selection of unstaged paths. Neither
//! direction writes the index, including when a file is partially staged.
mod apply;
pub(super) use apply::install;
mod archive;

use super::{
    validate_paths, Base, Changed, Checkout, Edit, Error, Evidence, Inputs, Invalid, Stage,
    TooLarge, Unavailable, Unsupported, WORK_BYTES,
};
use crate::{conflict::save, operation::Operation, snapshot, status::StatusKind};
use keepdeck_fs::beneath::{open_beneath, open_dir, stat_at, stat_of, Kind};
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::ffi::OsStr;
use std::fs::File;
use std::io::{self, Read};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

pub(super) const MAX_FILES: usize = 64;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FileState {
    pub mode: u32,
    pub bytes: u64,
    pub digest: [u8; 32],
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Change {
    pub path: Vec<u8>,
    pub before: Option<FileState>,
    pub after: Option<FileState>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum State {
    Original,
    Discarded,
    Other,
}

pub struct Inspection {
    pub head_matches: bool,
    pub index_matches: bool,
    pub files: Vec<(Vec<u8>, State)>,
}

#[derive(Eq, PartialEq, Hash)]
pub(super) struct Image {
    pub mode: u32,
    pub data: Vec<u8>,
}

impl Image {
    fn state(&self) -> FileState {
        FileState {
            mode: self.mode,
            bytes: self.data.len() as u64,
            digest: Sha256::digest(&self.data).into(),
        }
    }
}

#[derive(Eq, PartialEq, Hash)]
pub(super) struct Entry {
    pub path: Vec<u8>,
    pub parent: (u64, u64),
    pub original: Option<Image>,
    pub discarded: Option<Image>,
}

impl Entry {
    fn change(&self, restore: bool) -> Change {
        let (before, after) = if restore {
            (&self.discarded, &self.original)
        } else {
            (&self.original, &self.discarded)
        };
        Change {
            path: self.path.clone(),
            before: before.as_ref().map(Image::state),
            after: after.as_ref().map(Image::state),
        }
    }
}

#[derive(Eq, PartialEq)]
struct Archive {
    checkout: [u8; 32],
    evidence: Evidence,
    logical: Option<[u8; 32]>,
    entries: Vec<Entry>,
}

// Private images contain arbitrary user bytes. Never log the candidate.
#[derive(Eq, PartialEq)]
pub struct Candidate {
    version: String,
    archive: Archive,
    expected: Evidence,
    changes: Vec<Change>,
    restore: Option<[u8; 32]>,
}

impl Candidate {
    pub fn evidence(&self) -> &Evidence {
        &self.expected
    }

    pub fn changes(&self) -> &[Change] {
        &self.changes
    }
}

pub(super) fn identity(checkout: &Checkout) -> Result<[u8; 32], Error> {
    let layout = checkout.layout();
    let mut hash = Sha256::new();
    for dir in [&layout.root, &layout.private, &layout.common] {
        let stat = stat_of(&open_dir(dir)?)?;
        hash.update(dir.as_os_str().as_bytes());
        hash.update([0]);
        hash.update(stat.dev.to_be_bytes());
        hash.update(stat.ino.to_be_bytes());
    }
    Ok(hash.finalize().into())
}

pub(super) fn directory<'a>(root: &File, raw: &'a [u8]) -> Result<(File, &'a OsStr), Error> {
    directory_if_present(root, raw)?.ok_or(Unsupported)
}

pub(super) fn directory_if_present<'a>(
    root: &File,
    raw: &'a [u8],
) -> Result<Option<(File, &'a OsStr)>, Error> {
    let path = Path::new(OsStr::from_bytes(raw));
    let name = path.file_name().ok_or(Invalid)?;
    let parent = match path.parent().filter(|p| !p.as_os_str().is_empty()) {
        Some(dir) => match open_beneath(root, dir) {
            Ok(parent) => parent,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(_) => return Err(Unsupported),
        },
        None => root.try_clone()?,
    };
    if stat_of(&parent)?.kind != Kind::Dir {
        return Err(Unsupported);
    }
    Ok(Some((parent, name)))
}

pub(super) fn id(file: &File) -> Result<(u64, u64), Error> {
    let s = stat_of(file)?;
    Ok((s.dev, s.ino))
}

pub(super) fn working(
    dir: &File,
    name: &OsStr,
    remaining: &mut usize,
) -> Result<Option<Image>, Error> {
    let stamp = match stat_at(dir, name) {
        Ok(s) if s.kind == Kind::File => s,
        Ok(_) => return Err(Unsupported),
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(Unavailable),
    };
    // A case-folded or decomposed spelling must not be renamed by a save.
    let mut names = rustix::fs::Dir::read_from(dir).map_err(|_| Unavailable)?;
    if !names.any(|e| e.is_ok_and(|e| e.file_name().to_bytes() == name.as_bytes())) {
        return Err(Unsupported);
    }
    let file = open_beneath(dir, Path::new(name))?;
    let mode = save::replaceable(&file).map_err(|_| Unsupported)?;
    if stat_of(&file)? != stamp {
        return Err(Changed);
    }
    *remaining = remaining.checked_sub(stamp.len as usize).ok_or(TooLarge)?;
    let mut data = Vec::new();
    (&file).take(stamp.len + 1).read_to_end(&mut data)?;
    if data.len() as u64 != stamp.len || stat_of(&file)? != stamp || stat_at(dir, name)? != stamp {
        return Err(Changed);
    }
    Ok(Some(Image { mode, data }))
}

pub(super) fn working_stage(
    edit: &Edit<'_>,
    image: Option<&Image>,
) -> Result<Option<Stage>, Error> {
    image
        .map(|f| {
            Ok(Stage {
                mode: if f.mode & 0o100 != 0 {
                    0o100755
                } else {
                    0o100644
                },
                oid: edit.stash_object(&f.data, false)?.into(),
            })
        })
        .transpose()
}

pub(super) fn target(
    edit: &Edit<'_>,
    stage: &Stage,
    old: Option<&Image>,
    reported_mode: u32,
    remaining: &mut usize,
) -> Result<Image, Error> {
    let mode = match (stage.mode, old) {
        // A missing file has no previous permission mask. Grant only owner access.
        (0o100644 | 0o100755, None) => stage.mode & 0o700,
        (0o100644 | 0o100755, Some(f)) if reported_mode == stage.mode => f.mode,
        (0o100644, Some(f)) => f.mode & !0o111,
        (0o100755, Some(f)) if f.mode & 0o100 != 0 => f.mode,
        (0o100755, Some(f)) => f.mode | ((f.mode & 0o444) >> 2),
        _ => return Err(Unsupported),
    };
    let data = edit.git(&["cat-file", "blob", &stage.oid], &[], *remaining)?;
    *remaining -= data.len();
    Ok(Image { mode, data })
}

pub(super) fn snapshot(checkout: &Checkout, version: &str) -> Result<snapshot::Snapshot, Error> {
    let snap = snapshot::read_for_index(checkout).map_err(|e| match e {
        snapshot::SnapshotError::Changed => Changed,
        snapshot::SnapshotError::Unavailable => Unavailable,
    })?;
    if snap.version != version {
        return Err(Changed);
    }
    if snap.operation != Some(Operation::None) || snap.status.submodules_unchecked {
        return Err(Unsupported);
    }
    Ok(snap)
}

/// All byte paths must already be selected by the caller on the working
/// side of this snapshot. Never infer neighbours, directories or ignored files.
pub fn prepare(checkout: &Checkout, version: &str, paths: &[Vec<u8>]) -> Result<Candidate, Error> {
    validate_paths(paths)?;
    if paths.is_empty() {
        return Err(Invalid);
    }
    if paths.len() > MAX_FILES {
        return Err(TooLarge);
    }
    if checkout.selected() != checkout.layout().root {
        return Err(Unsupported);
    }
    let base = Base::read(checkout)?;
    let mut inputs = Inputs::index_only(&base.layout)?;
    let evidence = base.evidence(inputs.index_digest()?);
    let mut edit = Edit::new(&base, &mut inputs, false)?;
    let (stages, logical) = {
        let index = edit.working_index(paths)?;
        let digest = index.digest();
        (index.stages, digest)
    };
    let snap = snapshot(checkout, version)?;
    let root = open_dir(checkout.selected())?;
    let mut remaining = WORK_BYTES;
    let mut entries = Vec::new();
    let mut names = HashSet::new();
    for (path, stage) in paths.iter().zip(stages) {
        if !names.insert(path.to_ascii_lowercase()) {
            return Err(Unsupported);
        }
        let (parent, name) = directory(&root, path)?;
        let original = working(&parent, name, &mut remaining)?;
        let reported = snap
            .status
            .entries
            .iter()
            .find_map(|row| {
                if row.path.as_ref() != path {
                    return None;
                }
                match (&row.kind, &stage) {
                    (StatusKind::Untracked, None) if original.is_some() => Some(0),
                    (
                        StatusKind::Ordinary(t) | StatusKind::RenameOrCopy { tracked: t, .. },
                        Some(s),
                    ) if &t.index == s
                        && matches!(
                            (row.unstaged, original.is_some()),
                            ('M', true) | ('D', false)
                        ) =>
                    {
                        Some(t.worktree_mode)
                    }
                    _ => None,
                }
            })
            .ok_or(Invalid)?;
        let discarded = stage
            .as_ref()
            .map(|s| target(&edit, s, original.as_ref(), reported, &mut remaining))
            .transpose()?;
        if original == discarded {
            return Err(Changed);
        }
        entries.push(Entry {
            path: path.clone(),
            parent: id(&parent)?,
            original,
            discarded,
        });
    }
    inputs.verify(&base.layout, &[])?;
    base.verify(checkout)?;
    snapshot(checkout, version)?;
    let changes = entries.iter().map(|entry| entry.change(false)).collect();
    let archive = Archive {
        checkout: identity(checkout)?,
        evidence: evidence.clone(),
        logical: Some(logical),
        entries,
    };
    Ok(Candidate {
        version: version.into(),
        archive,
        expected: evidence,
        changes,
        restore: None,
    })
}

impl Archive {
    fn matches_index(&self, checkout: &Checkout, current: &Evidence) -> Result<bool, Error> {
        if self.evidence.index == current.index {
            return Ok(true);
        }
        let (Some(expected), Some(_), Some(_)) =
            (self.logical, self.evidence.index, current.index)
        else {
            // An older archive can only prove an exact byte match.
            return Ok(false);
        };
        let base = Base::read(checkout)?;
        let mut inputs = Inputs::index_only(&base.layout)?;
        if inputs.index_digest()? != current.index {
            return Err(Changed);
        }
        let mut edit = Edit::new(&base, &mut inputs, false)?;
        let paths = self
            .entries
            .iter()
            .map(|e| e.path.clone())
            .collect::<Vec<_>>();
        let logical = edit.working_index(&paths)?.digest();
        inputs.verify(&base.layout, &[])?;
        Ok(logical == expected)
    }

    fn inspect(&self, checkout: &Checkout, evidence: &Evidence) -> Result<Inspection, Error> {
        let index_matches = self.matches_index(checkout, evidence)?;
        let root = open_dir(checkout.selected())?;
        let mut files = Vec::new();
        let mut remaining = WORK_BYTES;
        for entry in &self.entries {
            let mut read = || -> Result<Option<Image>, Error> {
                let (parent, name) = directory(&root, &entry.path)?;
                if id(&parent)? != entry.parent {
                    return Err(Changed);
                }
                working(&parent, name, &mut remaining)
            };
            let state = match read() {
                Ok(f) if f == entry.original => State::Original,
                Ok(f) if f == entry.discarded => State::Discarded,
                _ => State::Other,
            };
            files.push((entry.path.clone(), state));
        }
        if &super::evidence(checkout)? != evidence || self.checkout != identity(checkout)? {
            return Err(Changed);
        }
        Ok(Inspection {
            head_matches: self.evidence.context == evidence.context,
            index_matches,
            files,
        })
    }
}

/// Validate the same archive identity used for restore without consulting
/// the current index or worktree contents.
pub fn file_count(c: &Checkout, backup: &Path, digest: [u8; 32]) -> Result<u32, Error> {
    Ok(Archive::load(c, backup, digest)?.entries.len() as u32)
}

/// Read only the pinned archive. Neither an index lock nor later edits
/// prevent extraction of the original working and staged bytes.
pub fn copies(c: &Checkout, backup: &Path, digest: [u8; 32]) -> Result<super::Copies, Error> {
    let archive = Archive::load(c, backup, digest)?;
    Ok(super::Copies::discard(archive.entries))
}

/// Report observations only. A matching file does not identify its writer.
pub fn inspect(checkout: &Checkout, backup: &Path, digest: [u8; 32]) -> Result<Inspection, Error> {
    Archive::load(checkout, backup, digest)?.inspect(checkout, &super::evidence(checkout)?)
}

/// Offer only paths still in the discarded state. A partial application
/// can leave the others in the original state. Never replace a third image.
pub fn restore(
    checkout: &Checkout,
    version: &str,
    backup: &Path,
    digest: [u8; 32],
) -> Result<Candidate, Error> {
    snapshot(checkout, version)?;
    let archive = Archive::load(checkout, backup, digest)?;
    let expected = super::evidence(checkout)?;
    let inspection = archive.inspect(checkout, &expected)?;
    if !inspection.head_matches || !inspection.index_matches {
        return Err(Changed);
    }
    let mut changes = Vec::new();
    for (entry, (_, state)) in archive.entries.iter().zip(inspection.files) {
        match state {
            State::Original => (),
            State::Discarded => changes.push(entry.change(true)),
            State::Other => return Err(Changed),
        }
    }
    if changes.is_empty() {
        return Err(Invalid);
    }
    snapshot(checkout, version)?;
    Ok(Candidate {
        version: version.into(),
        archive,
        expected,
        changes,
        restore: Some(digest),
    })
}
