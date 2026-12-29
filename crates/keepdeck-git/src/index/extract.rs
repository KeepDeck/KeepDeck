//! Extract an archive without writing to Git. Never interpret a saved path
//! as a destination, including when names collide on a folding filesystem.
use super::{discard::Entry, edit::selected_rows, Error, Stage, INDEX_BYTES};
use crate::{
    cmd::GIT_TIMEOUT,
    trusted::{self, Scratch},
};
use keepdeck_fs::beneath::open_dir;
use rustix::fs::{openat, Mode, OFlags};
use std::collections::HashSet;
use std::fs::File;
use std::io::{self, BufWriter, Write};
use std::os::unix::fs::PermissionsExt;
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
        OFlags::CREATE | OFlags::EXCL | OFlags::WRONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::from_raw_mode(0o600),
    )
    .map(File::from)
    .map_err(|_| Error::Unavailable)
}

fn write(dir: &File, name: &str, data: &[u8]) -> Result<(), Error> {
    let mut file = create(dir, name)?;
    file.write_all(data)?;
    file.sync_all()?;
    Ok(())
}

// The verified pack bounds the total unique blob bytes. Stream each object
// straight to a fresh descriptor, including large and binary staged files.
fn blob(store: &Scratch, oid: &str, file: File, deadline: Instant) -> Result<(), Error> {
    let mut git = store.git();
    git.args(["cat-file", "blob", oid])
        .stdin(Stdio::null())
        .stdout(file.try_clone()?)
        .stderr(Stdio::null());
    let mut child = keepdeck_proc::spawn(&mut git)?;
    match child.wait_until(deadline) {
        Some(status) if status.success() => file.sync_all().map_err(Into::into),
        Some(_) => Err(Error::Unavailable),
        None => {
            child.kill_tree();
            let _ = child.wait();
            Err(Error::Unavailable)
        }
    }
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
        let output = tempfile::Builder::new()
            .prefix("KeepDeck-")
            .permissions(std::fs::Permissions::from_mode(0o700))
            .tempdir_in(&parent)?;
        let root = open_dir(output.path())?;
        let name = output.path().file_name().and_then(|n| n.to_str()).ok_or(Error::Invalid)?;
        let mut manifest = BufWriter::new(create(&root, "manifest.tsv")?);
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
                write(&root, &file, &image.data)?;
                write!(manifest, "\t{file}\t{:o}", image.mode)?;
            } else {
                write!(manifest, "\t-\t-")?;
            }
            let staged = if let Some((store, stages)) = &self.index {
                if let Some(stage) = &stages[i] {
                    let file = format!("staged-{}.bin", stage.oid);
                    if copied.insert(&stage.oid) {
                        blob(store, &stage.oid, create(&root, &file)?, deadline)?;
                    }
                    Some(file)
                } else {
                    None
                }
            } else if let Some(image) = &entry.discarded {
                let file = format!("staged-{i}.bin");
                write(&root, &file, &image.data)?;
                Some(file)
            } else {
                None
            };
            writeln!(manifest, "\t{}", staged.as_deref().unwrap_or("-"))?;
        }
        manifest.flush()?;
        manifest.get_ref().sync_all()?;
        root.sync_all()?;
        selected.sync_all()?;
        super::inputs::verify_directory(&selected, &parent)?;
        super::inputs::verify_directory(&root, output.path())?;
        let name = name.to_owned();
        let _ = output.keep();
        Ok(name)
    }
}
