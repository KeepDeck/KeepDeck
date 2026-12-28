//! A private intent exists only across the two writes. The new grant is
//! disposable while the original row survives, the old one only once the
//! replacement is visible. Never infer ownership from a filename alone.
use super::{invalid, path, Entry, Stored};
use crate::domain::account::{recover, Action, Cleanup, Snapshot};
use keepdeck_fs::require_safe;
use keepdeck_fsm_runtime::step;
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::fs::{self, File, Metadata};
use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::Path;

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Intent {
    cleanup: Cleanup,
    scope: (u64, u64),
    marker: (u64, u64),
    file: (u64, u64),
    digest: [u8; 32],
}

fn identity(meta: &Metadata) -> (u64, u64) {
    (meta.dev(), meta.ino())
}

fn scope(dir: &Path) -> io::Result<(u64, u64)> {
    let meta = dir.symlink_metadata()?;
    let private = dir.join(".oauth").symlink_metadata()?;
    if !meta.is_dir() || !private.is_dir() || private.mode() & 0o777 != 0o700 {
        return Err(invalid());
    }
    Ok(identity(&meta))
}

fn regular(file: &Path) -> io::Result<Metadata> {
    let meta = file.symlink_metadata()?;
    if !meta.is_file() || meta.nlink() != 1 {
        return Err(invalid());
    }
    Ok(meta)
}

fn private(file: &Path) -> io::Result<Metadata> {
    let meta = regular(file)?;
    if meta.mode() & 0o777 != 0o600 {
        return Err(invalid());
    }
    Ok(meta)
}

fn create(file: &Path) -> io::Result<File> {
    File::options()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(file)
}

fn digest(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

impl Intent {
    fn record(
        dir: &Path,
        id: &str,
        server: &str,
        expected: Option<&[u8]>,
        bytes: &[u8],
    ) -> io::Result<Self> {
        let file = path(dir, id)?;
        let scope = scope(dir)?;
        let grant = identity(&private(&file)?);
        let marker = file.with_extension("pending");
        let mut out = create(&marker)?;
        let intent = Self {
            cleanup: Cleanup {
                id: id.into(),
                server: server.into(),
                expected_row: expected.map(digest),
            },
            scope,
            marker: identity(&out.metadata()?),
            file: grant,
            digest: digest(bytes),
        };
        let body = serde_json::to_vec(&intent).map_err(|_| invalid())?;
        out.write_all(&body)
            .and_then(|_| out.sync_all())
            .inspect_err(|_| {
                let _ = fs::remove_file(&marker);
            })?;
        Ok(intent)
    }

    fn load(dir: &Path, id: &str) -> io::Result<Self> {
        let marker = path(dir, id)?.with_extension("pending");
        let meta = private(&marker)?;
        let intent: Self = serde_json::from_slice(&fs::read(marker)?).map_err(|_| invalid())?;
        if intent.cleanup.id != id
            || intent.scope != scope(dir)?
            || intent.marker != identity(&meta)
        {
            return Err(invalid());
        }
        Ok(intent)
    }

    pub(super) fn stage(
        dir: &Path,
        id: &str,
        name: &str,
        before: Option<&[u8]>,
        stored: &Stored,
    ) -> io::Result<Self> {
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir.join(".oauth"))?;
        scope(dir)?;
        let file = path(dir, id)?;
        let bytes = serde_json::to_vec(stored).map_err(|_| invalid())?;
        // Reserve a fresh inode. Only publish its UUID after the intent and
        // the complete secret are durable. No shared temporary filename.
        let mut out = create(&file)?;
        let intent = Self::record(dir, id, name, before, &bytes).inspect_err(|_| {
            let _ = fs::remove_file(&file);
        })?;
        out.write_all(&bytes)
            .and_then(|_| out.sync_all())
            .inspect_err(|_| {
                intent.rollback(dir);
            })?;
        Ok(intent)
    }

    pub(super) fn retire(
        dir: &Path,
        id: &str,
        name: &str,
        after: Option<&str>,
        row: &Entry,
    ) -> io::Result<Self> {
        scope(dir)?;
        let file = path(dir, id)?;
        private(&file)?;
        let bytes = fs::read(&file)?;
        let stored: Stored = serde_json::from_slice(&bytes).map_err(|_| invalid())?;
        if !row.matches(id, &stored.url) {
            return Err(invalid());
        }
        Self::published(dir, id)?;
        Self::record(dir, id, name, after.map(str::as_bytes), &bytes)
    }

    /// The caller verified a live row even if boot deferred the full scan.
    /// This proves we can retire its matching marker, never the secret.
    pub(super) fn published(dir: &Path, id: &str) -> io::Result<()> {
        if path(dir, id)?.with_extension("pending").try_exists()? {
            let previous = Self::load(dir, id)?;
            previous.verify(dir)?;
            previous.clear(dir);
        }
        Ok(())
    }

    pub(super) fn clear(&self, dir: &Path) {
        if let Ok(file) = path(dir, &self.cleanup.id) {
            let marker = file.with_extension("pending");
            if private(&marker).is_ok_and(|meta| identity(&meta) == self.marker) {
                let _ = fs::remove_file(marker);
            }
        }
    }

    pub(super) fn rollback(&self, dir: &Path) {
        if let Ok(file) = path(dir, &self.cleanup.id) {
            if private(&file).is_ok_and(|meta| identity(&meta) == self.file)
                && fs::remove_file(file).is_ok()
            {
                self.clear(dir);
            }
        }
    }

    fn verify(&self, dir: &Path) -> io::Result<Stored> {
        let file = path(dir, &self.cleanup.id)?;
        if scope(dir)? != self.scope || identity(&private(&file)?) != self.file {
            return Err(invalid());
        }
        let bytes = fs::read(file)?;
        if digest(&bytes) != self.digest {
            return Err(invalid());
        }
        serde_json::from_slice(&bytes).map_err(|_| invalid())
    }

    pub(super) fn finish(mut self, dir: &Path, snapshot: &Snapshot) -> io::Result<Option<Stored>> {
        let mut removed = None;
        for action in step(&mut self.cleanup, snapshot, recover) {
            match action {
                Action::RemoveFile => {
                    let stored = self.verify(dir)?;
                    fs::remove_file(path(dir, &self.cleanup.id)?)?;
                    removed = Some(stored);
                }
                Action::ClearIntent => self.clear(dir),
            }
        }
        Ok(removed)
    }
}

/// The library listing tolerates damaged files. Here every single entry
/// must be accounted for, including temporary files left by a rename.
pub(super) fn snapshot(dir: &Path) -> io::Result<Snapshot> {
    let mut snapshot = Snapshot::default();
    for entry in fs::read_dir(dir)? {
        let file = entry?.path();
        if file == dir.join(".oauth") {
            continue;
        }
        let name = file
            .file_name()
            .and_then(|s| s.to_str())
            .and_then(|s| s.strip_suffix(".json"))
            .ok_or_else(invalid)?;
        require_safe(name, "server name").map_err(io::Error::other)?;
        regular(&file)?;
        let bytes = fs::read(&file)?;
        let row: Entry = serde_json::from_slice(&bytes).map_err(|_| invalid())?;
        if let Some(id) = row.oauth {
            if id != "signed-out" {
                path(dir, &id)?;
                snapshot.referenced.insert(id);
            }
        }
        snapshot.rows.insert(name.into(), digest(&bytes));
    }
    Ok(snapshot)
}

pub(super) fn sweep(dir: &Path) -> io::Result<()> {
    scope(dir)?;
    let mut intents = Vec::new();
    let mut grants = BTreeSet::new();
    let mut reserved = BTreeSet::new();
    for entry in fs::read_dir(dir.join(".oauth"))? {
        let file = entry?.path();
        let meta = private(&file)?;
        let name = file
            .file_name()
            .and_then(|s| s.to_str())
            .ok_or_else(invalid)?;
        let marker = name.strip_suffix(".pending");
        let id = marker.unwrap_or(name);
        path(dir, id)?;
        // create_new reserves each inode before the first write. A readable
        // empty file contains no grant or intent. Keep it and its counterpart
        // untouched. Read errors and malformed nonempty files still stop us.
        if meta.len() == 0 && fs::read(&file)?.is_empty() {
            reserved.insert(id.to_owned());
        } else if marker.is_some() {
            intents.push(Intent::load(dir, id)?);
        } else {
            grants.insert(name.to_owned());
        }
    }
    intents.retain(|intent| !reserved.contains(&intent.cleanup.id));
    if intents.is_empty() {
        return Ok(());
    }
    let rows = snapshot(dir)?;
    for id in &grants {
        super::read(&path(dir, id)?).map_err(|_| invalid())?;
    }
    for intent in &intents {
        if grants.contains(&intent.cleanup.id) {
            intent.verify(dir)?;
        }
    }
    for intent in intents {
        // A crash between unlink and clear leaves only a marker. A complete
        // directory listing distinguishes absence from a failed read.
        if grants.contains(&intent.cleanup.id) {
            // An interrupted operation is never authority for a network request.
            intent.finish(dir, &rows)?;
        } else {
            intent.clear(dir);
        }
    }
    Ok(())
}
