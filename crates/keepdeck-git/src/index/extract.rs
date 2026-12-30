//! Extract an archive without writing to Git. Never interpret a saved path
//! as a destination, including when names collide on a folding filesystem.
use super::{discard::Entry, edit::selected_rows, Error, Stage, INDEX_BYTES};
use crate::{
    cmd::GIT_TIMEOUT,
    trusted::{self, Scratch},
};
use keepdeck_fs::beneath::{open_beneath, open_dir, stat_at, stat_of, Stat};
use rustix::fs::{mkdirat, openat, Dir, Mode, OFlags};
use std::collections::HashSet;
use std::fs::File;
use std::io::{self, Read, Seek, Write};
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::process::Stdio;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

pub struct Copies {
    entries: Vec<Entry>,
    // Reset stores the old index in its own object database. For Discard
    // the replacement is exactly the staged blob, or absent if untracked.
    index: Option<(Scratch, Vec<Option<Stage>>)>,
}

fn create(dir: &File, name: &str) -> Result<File, Error> {
    openat(
        dir,
        name,
        OFlags::CREATE | OFlags::EXCL | OFlags::RDWR | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::from_raw_mode(0o600),
    )
    .map(File::from)
    .map_err(|_| Error::Unavailable)
}

struct Output {
    root: File,
    files: Vec<(String, Stat)>,
}

fn private(file: &File, mode: u32) -> Result<(), Error> {
    let meta = file.metadata()?;
    if meta.uid() != rustix::process::geteuid().as_raw() || meta.mode() & 0o7777 != mode {
        return Err(Error::Changed);
    }
    Ok(())
}

impl Output {
    fn open(parent: &File, name: &str) -> Result<Self, Error> {
        let stamp = stat_at(parent, name.as_ref())?;
        let root = open_beneath(parent, Path::new(name))?;
        private(&root, 0o700)?;
        if !root.metadata()?.is_dir() || stat_of(&root)? != stamp {
            return Err(Error::Changed);
        }
        let output = Self { root, files: Vec::new() };
        output.verify(parent, name)?;
        Ok(output)
    }

    fn write(&mut self, name: &str, data: &[u8]) -> Result<(), Error> {
        let mut file = create(&self.root, name)?;
        file.write_all(data)?;
        file.sync_all()?;
        let stamp = stat_of(&file)?;
        if stamp.len != data.len() as u64 {
            return Err(Error::Changed);
        }
        file.rewind()?;
        let mut buffer = [0; 8192];
        for chunk in data.chunks(buffer.len()) {
            file.read_exact(&mut buffer[..chunk.len()])?;
            if chunk != &buffer[..chunk.len()] {
                return Err(Error::Changed);
            }
        }
        self.record(name, file, stamp)
    }

    fn record(&mut self, name: &str, file: File, stamp: Stat) -> Result<(), Error> {
        private(&file, 0o600)?;
        if file.metadata()?.nlink() != 1 || stat_of(&file)? != stamp {
            return Err(Error::Changed);
        }
        self.files.push((name.to_owned(), stamp));
        Ok(())
    }

    fn verify(&self, parent: &File, name: &str) -> Result<(), Error> {
        let stamp = stat_of(&self.root)?;
        private(&self.root, 0o700)?;
        let mut count = 0;
        for entry in Dir::read_from(&self.root).map_err(|_| Error::Unavailable)? {
            let entry = entry.map_err(|_| Error::Unavailable)?;
            if !matches!(entry.file_name().to_bytes(), b"." | b"..") {
                count += 1;
            }
        }
        if count != self.files.len() {
            return Err(Error::Changed);
        }
        for (file, expected) in &self.files {
            if stat_at(&self.root, file.as_ref())? != *expected {
                return Err(Error::Changed);
            }
        }
        if stat_at(parent, name.as_ref())? != stamp {
            return Err(Error::Changed);
        }
        Ok(())
    }
}

// The verified pack bounds the total unique blob bytes. Stream each object
// straight to a fresh descriptor, including large and binary staged files.
fn blob(store: &Scratch, oid: &str, mut file: &File, deadline: Instant) -> Result<Stat, Error> {
    let mut git = store.git();
    git.args(["cat-file", "blob", oid])
        .stdin(Stdio::null())
        .stdout(file.try_clone()?)
        .stderr(Stdio::null());
    let mut child = keepdeck_proc::spawn(&mut git)?;
    match child.wait_until(deadline) {
        Some(status) if status.success() => file.sync_all()?,
        Some(_) => return Err(Error::Unavailable),
        None => {
            child.kill_tree();
            let _ = child.wait();
            return Err(Error::Unavailable);
        }
    }
    let stamp = stat_of(file)?;
    file.rewind()?;
    let mut hash = store.git();
    hash.args(["hash-object", "--no-filters", "--stdin"]);
    let actual = trusted::run_until(
        hash,
        file.try_clone()?.into(),
        65,
        &AtomicBool::new(false),
        deadline,
    ).map_err(|_| Error::Unavailable)?;
    if actual.strip_suffix(b"\n") != Some(oid.as_bytes()) {
        return Err(Error::Changed);
    }
    Ok(stamp)
}

fn destination(parent: &Path) -> Result<(), Error> {
    for dir in parent.ancestors() {
        let marker = |name| match dir.join(name).symlink_metadata() {
            Ok(_) => Ok(true),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(_) => Err(Error::Unavailable),
        };
        if marker(".git")? || marker("HEAD")? && (marker("objects")? || marker("commondir")?) {
            return Err(Error::Unsupported);
        }
    }
    Ok(())
}

fn directory(selected: &File, parent: &Path) -> Result<String, Error> {
    let output = tempfile::Builder::new()
        .prefix("KeepDeck-")
        .rand_bytes(16)
        .disable_cleanup(true)
        .make_in(parent, |path| {
            let name = path.file_name().ok_or(io::ErrorKind::InvalidInput)?;
            mkdirat(selected, name, Mode::from_raw_mode(0o700))?;
            Ok(())
        })?;
    output.path().file_name().and_then(|n| n.to_str())
        .map(str::to_owned).ok_or(Error::Uncertain)
}

impl Copies {
    pub(super) fn discard(entries: Vec<Entry>) -> Self {
        Self { entries, index: None }
    }

    pub(super) fn reset(entries: Vec<Entry>, store: Scratch) -> Result<Self, Error> {
        let mut git = store.git();
        git.args(["ls-files", "--sparse", "-v", "--stage", "-z"]);
        let rows = trusted::run(git, Stdio::null(), INDEX_BYTES, &AtomicBool::new(false))
            .map_err(|_| Error::Unsupported)?;
        let paths = entries.iter().map(|e| e.path.clone()).collect::<Vec<_>>();
        let stages = selected_rows(&rows, &paths)?;
        Ok(Self {
            entries,
            index: Some((store, stages)),
        })
    }

    /// The caller supplies the directory chosen by the local user.
    /// Return only the created leaf, never the user's path.
    pub fn save(self, parent: &Path) -> Result<String, Error> {
        if !parent.is_absolute() {
            return Err(Error::Invalid);
        }
        let selected = open_dir(parent)?;
        let parent = parent.canonicalize()?;
        destination(&parent)?;
        super::inputs::verify_directory(&selected, &parent)?;
        // A failed export can already have been moved or contain someone
        // else's files. Never clean up by name, even on an early error.
        let name = directory(&selected, &parent)?;
        self.publish(&selected, &parent, &name).map_err(|_| Error::Uncertain)?;
        Ok(name)
    }

    fn publish(self, selected: &File, parent: &Path, name: &str) -> Result<(), Error> {
        let mut output = Output::open(selected, name)?;
        let mut manifest = Vec::new();
        writeln!(manifest, "path_percent_encoded\tworking\tworking_mode\tstaged")?;
        let mut copied = HashSet::new();
        let deadline = Instant::now() + GIT_TIMEOUT;
        for (i, entry) in self.entries.iter().enumerate() {
            for &byte in &entry.path {
                if byte.is_ascii_alphanumeric() || matches!(byte, b'/' | b'.' | b'_') {
                    manifest.write_all(&[byte])?;
                } else {
                    write!(manifest, "%{byte:02X}")?;
                }
            }
            if let Some(image) = &entry.original {
                let file = format!("working-{i}.bin");
                output.write(&file, &image.data)?;
                write!(manifest, "\t{file}\t{:o}", image.mode)?;
            } else {
                write!(manifest, "\t-\t-")?;
            }
            let staged = if let Some((store, stages)) = &self.index {
                if let Some(stage) = &stages[i] {
                    let file = format!("staged-{}.bin", stage.oid);
                    if copied.insert(&stage.oid) {
                        let handle = create(&output.root, &file)?;
                        let stamp = blob(store, &stage.oid, &handle, deadline)?;
                        output.record(&file, handle, stamp)?;
                    }
                    Some(file)
                } else {
                    None
                }
            } else if let Some(image) = &entry.discarded {
                let file = format!("staged-{i}.bin");
                output.write(&file, &image.data)?;
                Some(file)
            } else {
                None
            };
            writeln!(manifest, "\t{}", staged.as_deref().unwrap_or("-"))?;
        }
        output.write("manifest.tsv", &manifest)?;
        output.root.sync_all()?;
        selected.sync_all()?;
        super::inputs::verify_directory(selected, parent)?;
        destination(parent)?;
        output.verify(selected, name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn an_interrupted_export_never_removes_another_writers_files() {
        let home = tempfile::tempdir().unwrap();
        let parent = open_dir(home.path()).unwrap();
        for change in ["rename", "delete", "replace", "edit", "extra"] {
            let name = directory(&parent, home.path()).unwrap();
            let root = home.path().join(&name);
            let mut output = Output::open(&parent, &name).unwrap();
            let file = root.join("working-0.bin");
            output.write("working-0.bin", b"mine").unwrap();
            output.verify(&parent, &name).unwrap();
            match change {
                "rename" => {
                    fs::rename(&root, home.path().join("moved")).unwrap();
                    fs::create_dir(&root).unwrap();
                    fs::write(&file, b"other").unwrap();
                }
                "delete" => fs::remove_file(&file).unwrap(),
                "replace" => {
                    fs::rename(&file, home.path().join("original")).unwrap();
                    fs::write(&file, b"other").unwrap();
                }
                "edit" => fs::write(&file, b"other").unwrap(),
                _ => fs::write(root.join("extra"), b"other").unwrap(),
            }
            assert!(output.verify(&parent, &name).is_err());
            drop(output);
            if change == "extra" {
                assert_eq!(fs::read(root.join("extra")).unwrap(), b"other");
            } else if change != "delete" {
                assert_eq!(fs::read(file).unwrap(), b"other");
            }
        }
    }
}
