//! Bound the inputs that porcelain and the index trailer cannot identify.
//! Keep one anonymous, private file per pending preview, including for large
//! indexes. The first bytes are exactly the original index, if there was one.
use super::{Action, Changed, Error, Layout, TooLarge, Unsupported, INDEX_BYTES, WORK_BYTES};
use keepdeck_fs::beneath::{open_beneath, open_dir, stat_beneath, stat_of, Kind, Stat};
use std::ffi::OsStr;
use std::fs::{self, File};
use std::io::{self, ErrorKind, Read, Seek, Write};
use std::os::unix::{ffi::OsStrExt, fs::MetadataExt};
use std::path::Path;
use std::time::SystemTime;

#[derive(Debug)]
pub(crate) struct Inputs {
    pub(crate) private: File,
    root: File,
    copy: File,
    index: Option<Stat>,
    modified: Option<SystemTime>,
    pub mode: Option<u32>,
    files: Vec<Option<Stat>>,
    pub attrs: Option<Vec<u8>>,
}

fn inspect(dir: &File, path: &Path) -> Result<Option<Stat>, Error> {
    match stat_beneath(dir, path) {
        Ok(stat) => Ok(Some(stat)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(_) => Err(Changed),
    }
}

pub(super) fn index_stat(private: &File) -> Result<Option<Stat>, Error> {
    let index = inspect(private, Path::new("index"))?;
    if let Some(stat) = index {
        if stat.kind != Kind::File {
            return Err(Unsupported);
        }
        if stat.len > INDEX_BYTES as u64 {
            return Err(TooLarge);
        }
    }
    Ok(index)
}

pub(super) fn verify_directory(dir: &File, path: &Path) -> Result<(), Error> {
    let at = fs::symlink_metadata(path)?;
    let held = dir.metadata()?;
    if !at.is_dir() || (at.dev(), at.ino()) != (held.dev(), held.ino()) {
        return Err(Changed);
    }
    Ok(())
}

impl Inputs {
    pub fn index_digest(&mut self) -> Result<Option<[u8; 32]>, Error> {
        self.index
            .map(|stat| super::evidence::digest(&mut self.copy, stat.len))
            .transpose()
    }

    // A partial edit has exactly one file, immediately after the saved
    // index. Compare against that capture, not a second read of the path.
    pub fn check_working(&mut self, bytes: &[u8], mode: u32) -> Result<(), Error> {
        let [Some(stat)] = self.files.as_slice() else {
            return Err(Changed);
        };
        if stat.kind != Kind::File
            || stat.len != bytes.len() as u64
            || stat.runnable != (mode == 0o100755)
        {
            return Err(Changed);
        }
        let offset = self.index.ok_or(Changed)?.len;
        self.copy.seek(io::SeekFrom::Start(offset))?;
        compare_or_save(&mut self.copy, bytes, true)
    }

    pub fn empty_file(&self, index: usize) -> bool {
        matches!(self.files.get(index), Some(Some(stat)) if stat.kind == Kind::File && stat.len == 0)
    }

    pub fn capture(layout: &Layout, action: Action, paths: &[Vec<u8>]) -> Result<Self, Error> {
        let mut result = Self::index_only(layout)?;
        if action == Action::Stage {
            result.worktree(layout, paths, false)?;
        }
        Ok(result)
    }

    pub(crate) fn index_only(layout: &Layout) -> Result<Self, Error> {
        let private = open_dir(&layout.private)?;
        let root = open_dir(&layout.root)?;
        let index = index_stat(&private)?;
        let mut copy = tempfile::tempfile()?;
        let mut modified = None;
        let mut mode = None;
        if let Some(stat) = index {
            let file = open_beneath(&private, Path::new("index"))?;
            let meta = file.metadata()?;
            modified = Some(meta.modified()?);
            mode = Some(meta.mode() & 0o777);
            transfer(file, stat, &mut copy, false)?;
        }
        Ok(Self {
            private,
            root,
            index,
            modified,
            mode,
            copy,
            files: Vec::new(),
            attrs: None,
        })
    }

    pub fn seed(&mut self, path: &Path) -> Result<(), Error> {
        if let Some(stat) = self.index {
            self.copy.rewind()?;
            let mut output = File::create_new(path)?;
            if io::copy(&mut (&self.copy).take(stat.len), &mut output)? != stat.len {
                return Err(Changed);
            }
            // Git detects racily clean entries relative to the index mtime.
            if let Some(time) = self.modified {
                output.set_modified(time)?;
            }
        }
        Ok(())
    }

    pub fn verify(&mut self, layout: &Layout, paths: &[Vec<u8>]) -> Result<(), Error> {
        verify_directory(&self.private, &layout.private)?;
        verify_directory(&self.root, &layout.root)?;
        self.copy.rewind()?;
        let name = Path::new("index");
        if inspect(&self.private, name)? != self.index {
            return Err(Changed);
        }
        if let Some(stat) = self.index {
            transfer(
                open_beneath(&self.private, name)?,
                stat,
                &mut self.copy,
                true,
            )?;
        }
        if !self.files.is_empty() {
            self.worktree(layout, paths, true)?;
        }
        if inspect(&self.private, name)? != self.index {
            return Err(Changed);
        }
        Ok(())
    }

    fn worktree(&mut self, layout: &Layout, paths: &[Vec<u8>], verify: bool) -> Result<(), Error> {
        let mut remaining = WORK_BYTES as u64;
        for (i, raw) in paths.iter().enumerate() {
            let path = Path::new(OsStr::from_bytes(raw));
            let current = inspect(&self.root, path)?;
            if verify {
                if self.files[i] != current {
                    return Err(Changed);
                }
            } else {
                self.files.push(current);
            }
            let Some(stat) = current else { continue };
            remaining = remaining.checked_sub(stat.len).ok_or(TooLarge)?;
            match stat.kind {
                Kind::File => transfer(
                    open_beneath(&self.root, path)?,
                    stat,
                    &mut self.copy,
                    verify,
                )?,
                Kind::Link => {
                    let target = fs::read_link(layout.root.join(path))?;
                    let bytes = target.as_os_str().as_bytes();
                    if bytes.len() as u64 != stat.len {
                        return Err(Changed);
                    }
                    compare_or_save(&mut self.copy, bytes, verify)?;
                }
                Kind::Dir | Kind::Other => return Err(Unsupported),
            }
            if inspect(&self.root, path)? != current {
                return Err(Changed);
            }
        }
        Ok(())
    }
}

fn transfer(mut file: File, stat: Stat, copy: &mut File, verify: bool) -> Result<(), Error> {
    if stat_of(&file)? != stat {
        return Err(Changed);
    }
    let mut buffer = [0; 32 * 1024];
    let mut left = stat.len;
    while left > 0 {
        let n = left.min(buffer.len() as u64) as usize;
        file.read_exact(&mut buffer[..n]).map_err(|_| Changed)?;
        compare_or_save(copy, &buffer[..n], verify)?;
        left -= n as u64;
    }
    if stat_of(&file)? != stat {
        return Err(Changed);
    }
    Ok(())
}

fn compare_or_save(copy: &mut File, bytes: &[u8], verify: bool) -> Result<(), Error> {
    if verify {
        let mut expected = [0; 32 * 1024];
        for chunk in bytes.chunks(expected.len()) {
            copy.read_exact(&mut expected[..chunk.len()])?;
            if &expected[..chunk.len()] != chunk {
                return Err(Changed);
            }
        }
    } else {
        copy.write_all(bytes)?;
    }
    Ok(())
}
