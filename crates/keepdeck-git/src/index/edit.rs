//! Git owns the index format, byte paths, mode handling and conversions.
//! Compare the whole entry list, including flags, before trusting its delta.
use super::{
    cmd, command, Action, Base, Change, Changed, Error, Frozen, Head, Inputs, Invalid, Partial,
    Stage, TooLarge, Unavailable, Unsupported, INDEX_BYTES,
};
use crate::{head::is_commit_sha, GitError};
use std::collections::HashMap;
use std::ffi::OsStr;
use std::fs;
use std::io::{Seek, Write};
use std::os::unix::ffi::OsStrExt;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

#[cfg(test)]
mod policy;

pub(crate) struct Edit<'a> {
    base: &'a Base,
    inputs: &'a mut Inputs,
    scratch: tempfile::TempDir,
    pub index: PathBuf,
    publish: bool,
    durable: bool,
    cancelled: Option<&'a AtomicBool>,
    config: Arc<Frozen>,
}

#[derive(Clone, Copy)]
enum Blob<'a> {
    Raw,
    CheckConversion(&'a [u8]),
    StoreWorking(&'a [u8]),
    StoreResult,
    Commit,
}

impl<'a> Edit<'a> {
    pub fn new(base: &'a Base, inputs: &'a mut Inputs, publish: bool) -> Result<Self, Error> {
        Self::with_config(
            base,
            inputs,
            publish,
            Arc::new(Frozen::for_index(&base.layout)?),
        )
    }

    pub(super) fn preview(
        base: &'a Base,
        inputs: &'a mut Inputs,
        cancelled: &'a AtomicBool,
    ) -> Result<Self, Error> {
        let mut edit = Self::new(base, inputs, false)?;
        edit.cancelled = Some(cancelled);
        Ok(edit)
    }

    pub(crate) fn publishing(
        base: &'a Base,
        inputs: &'a mut Inputs,
        head: &Head,
    ) -> Result<Self, Error> {
        Self::with_config(base, inputs, true, head.config.clone())
    }

    pub(super) fn fingerprint(&self) -> [u8; 32] {
        self.config.fingerprint
    }

    fn with_config(
        base: &'a Base,
        inputs: &'a mut Inputs,
        publish: bool,
        config: Arc<Frozen>,
    ) -> Result<Self, Error> {
        let scratch = tempfile::tempdir()?;
        let index = scratch.path().join("index");
        inputs.seed(&index)?;
        fs::create_dir(scratch.path().join("objects"))?;
        Ok(Self {
            config,
            base,
            inputs,
            scratch,
            index,
            publish,
            durable: false,
            cancelled: None,
        })
    }

    pub(super) fn tree(&self) -> Result<String, Error> {
        self.standalone()?;
        parse_oid(self.git(&["write-tree"], &[], 65)?)
    }

    /// Export only the top-level tree needed by an isolated commit-tree.
    pub(crate) fn tree_bytes(&self, expected: &str) -> Result<Vec<u8>, Error> {
        if self.publish || self.tree()? != expected {
            return Err(Changed);
        }
        self.git(
            &["cat-file", "tree", expected],
            &[],
            crate::guard::TEXT_MAX_BYTES,
        )
    }

    pub(crate) fn git(
        &self,
        args: &[&str],
        paths: &[Vec<u8>],
        cap: usize,
    ) -> Result<Vec<u8>, Error> {
        let ignore = args.first() == Some(&"check-ignore");
        let stdin = if paths.is_empty() {
            Stdio::null()
        } else {
            let mut input = tempfile::tempfile()?;
            for path in paths {
                // check-ignore rejects --literal-pathspecs. A leading ./
                // disambiguates a filename starting with ':' from magic.
                if ignore {
                    input.write_all(b"./")?;
                }
                input.write_all(path)?;
                input.write_all(&[0])?;
            }
            input.rewind()?;
            input.into()
        };
        self.run(args, stdin, None, cap)
    }

    pub(super) fn pack(&self, head: &str, tree: &str) -> Result<Vec<u8>, Error> {
        let mut input = tempfile::tempfile()?;
        writeln!(input, "{head}\n{tree}")?;
        input.rewind()?;
        self.run(
            &[
                "pack-objects",
                "--stdout",
                "--revs",
                "--threads=1",
                "--window-memory=32m",
                "--no-reuse-delta",
                "--no-reuse-object",
            ],
            input.into(),
            None,
            crate::operation::remote::connection::objects::FILE_BYTES as usize,
        )
    }

    pub(super) fn include(&self, store: &crate::trusted::Scratch) -> Result<(), Error> {
        let objects = store.root().join("objects");
        if self.publish || objects.as_os_str().as_bytes().contains(&b'\n') {
            return Err(Unsupported);
        }
        let info = self.scratch.path().join("objects/info");
        fs::create_dir_all(&info)?;
        fs::write(info.join("alternates"), objects.as_os_str().as_bytes())?;
        Ok(())
    }

    fn run(
        &self,
        args: &[&str],
        stdin: Stdio,
        blob: Option<Blob<'_>>,
        cap: usize,
    ) -> Result<Vec<u8>, Error> {
        let root = &self.base.layout.root;
        let (mut git, shown) = command(root, args);
        self.config.configure(&mut git, &self.base.layout);
        git.env("GIT_INDEX_FILE", &self.index);
        if self.durable {
            // A configured writeout-only method cannot replace the flush
            // required before stash publication may remove working bytes.
            git.env("GIT_CONFIG_COUNT", "2")
                .env("GIT_CONFIG_KEY_0", "core.fsync")
                .env("GIT_CONFIG_VALUE_0", "all")
                .env("GIT_CONFIG_KEY_1", "core.fsyncMethod")
                .env("GIT_CONFIG_VALUE_1", "fsync");
        }
        // A conversion probe may write the entire working file. Keep its
        // objects private even while applying the selected result.
        if !self.publish || matches!(blob, Some(Blob::CheckConversion(_))) {
            let objects = self.base.layout.common.join("objects");
            // A colon would introduce a second object directory.
            if objects.as_os_str().as_bytes().contains(&b':') {
                return Err(Unsupported);
            }
            git.env("GIT_OBJECT_DIRECTORY", self.scratch.path().join("objects"))
                .env("GIT_ALTERNATE_OBJECT_DIRECTORIES", objects);
        }
        if let Some(Blob::CheckConversion(path) | Blob::StoreWorking(path)) = blob {
            git.arg("--path").arg(OsStr::from_bytes(path));
        }
        let ignore = args.first() == Some(&"check-ignore");
        let result = cmd::run_interruptible(
            git,
            stdin,
            shown,
            Some(cap),
            Some(cmd::GIT_TIMEOUT),
            self.cancelled,
        );
        self.config.verify().map_err(|_| Changed)?;
        match result {
            Err(GitError::Command {
                status: Some(1), ..
            }) if ignore => Ok(Vec::new()),
            Err(GitError::Command { .. })
                if matches!(blob, Some(Blob::CheckConversion(_) | Blob::StoreWorking(_))) =>
            {
                Err(Unsupported)
            }
            Err(_) => Err(Unavailable),
            Ok(_) if ignore => Err(Invalid),
            Ok(out) if out.truncated => Err(TooLarge),
            Ok(out) => Ok(out.bytes),
        }
    }

    pub(crate) fn attributes(&mut self, paths: &[Vec<u8>]) -> Result<(), Error> {
        let attrs = self.git(
            &["check-attr", "--all", "-z", "--stdin"],
            paths,
            4 * 1024 * 1024,
        )?;
        if let Some(expected) = &self.inputs.attrs {
            if *expected != attrs {
                return Err(Changed);
            }
        } else {
            // A clean driver can execute programs and produce unbounded
            // output, even for an otherwise tiny input. Never preview one.
            if attrs
                .split(|b| *b == 0)
                .skip(1)
                .step_by(3)
                .any(|name| name == b"filter")
            {
                return Err(Unsupported);
            }
            self.inputs.attrs = Some(attrs);
        }
        Ok(())
    }

    // Even *reading* a split index freshens sharedindex.*. Probe the copy
    // with an isolated private Git directory. A required shared base cannot
    // be opened there, regardless of the current core.splitIndex setting.
    pub(crate) fn standalone(&self) -> Result<(), Error> {
        let layout = &self.base.layout;
        fs::write(
            self.scratch.path().join("HEAD"),
            b"ref: refs/heads/preview\n",
        )?;
        let (mut git, shown) = command(&layout.root, &["rev-parse", "--shared-index-path"]);
        self.config.configure(&mut git, layout);
        git.env("GIT_DIR", self.scratch.path())
            .env("GIT_INDEX_FILE", &self.index);
        let output = cmd::run_interruptible(
            git,
            Stdio::null(),
            shown,
            Some(0),
            Some(cmd::GIT_TIMEOUT),
            self.cancelled,
        )
        .map_err(|_| Unsupported)?;
        if output.truncated {
            return Err(Unsupported);
        }
        Ok(())
    }

    // ls-files reports the empty blob for both an intent and a staged
    // empty file. Against the empty tree only real entries are additions,
    // even on an unborn branch or when HEAD already contains this path.
    fn staged(&self, tree: &str, positions: &HashMap<&[u8], usize>) -> Result<Vec<bool>, Error> {
        let names = self.staged_names(tree)?;
        Ok(visible(&names, positions))
    }

    fn staged_names(&self, tree: &str) -> Result<Vec<u8>, Error> {
        self.git(
            &[
                "diff-index",
                "--cached",
                "--ita-invisible-in-index",
                "--no-renames",
                "--no-ext-diff",
                "--no-textconv",
                "--ignore-submodules=all",
                "--name-only",
                "-z",
                tree,
                "--",
            ],
            &[],
            INDEX_BYTES,
        )
    }

    fn empty_tree(&self) -> Result<String, Error> {
        parse_oid(self.git(&["hash-object", "-t", "tree", "--stdin"], &[], 65)?)
    }

    // Raw stdin, never the NUL-delimited name stream used by git().
    fn hash(&self, bytes: &[u8], blob: Blob<'_>) -> Result<String, Error> {
        let mut input = tempfile::tempfile()?;
        input.write_all(bytes)?;
        input.rewind()?;
        let args: &[&str] = match blob {
            Blob::Commit => &["hash-object", "-t", "commit", "-w", "--stdin"],
            Blob::Raw => &["hash-object", "--stdin", "--no-filters"],
            // Git only enforces encoding and safecrlf errors when writing.
            Blob::CheckConversion(_) | Blob::StoreWorking(_) => &["hash-object", "--stdin", "-w"],
            Blob::StoreResult => &["hash-object", "--stdin", "--no-filters", "-w"],
        };
        parse_oid(self.run(args, input.into(), Some(blob), 65)?)
    }

    // Stash publication can remove the only working copy. Ask Git to
    // sync new trees as well as blobs and commits before touching it.
    pub(super) fn durable(mut self) -> Self {
        self.durable = true;
        self
    }

    pub(super) fn stash_object(&self, bytes: &[u8], commit: bool) -> Result<String, Error> {
        self.hash(
            bytes,
            if commit {
                Blob::Commit
            } else {
                Blob::StoreResult
            },
        )
    }

    pub(super) fn selected(&self, paths: &[Vec<u8>]) -> Result<Vec<Option<Stage>>, Error> {
        let data = self.git(
            &["ls-files", "--sparse", "-v", "--stage", "-z"],
            &[],
            INDEX_BYTES,
        )?;
        selected_rows(&data, paths)
    }

    /// Replace exact stage-zero rows in a private index. Neither tree
    /// building nor installation may displace an unselected path.
    pub(super) fn overlay(
        &self,
        paths: &[Vec<u8>],
        stages: &[Option<Stage>],
        width: usize,
    ) -> Result<(), Error> {
        let keys = positions(paths);
        let list = ["ls-files", "--sparse", "-v", "--stage", "-z"];
        let before = self.git(&list, &[], INDEX_BYTES)?;
        let (_, other) = entries(&before, &keys)?;
        let mut records = Vec::new();
        for (path, stage) in paths.iter().zip(stages) {
            let mut row = match stage {
                Some(s) => format!("{:o} {}\t", s.mode, s.oid),
                None => format!("0 {}\t", "0".repeat(width)),
            }
            .into_bytes();
            row.extend(path);
            records.push(row);
        }
        self.git(&["update-index", "-z", "--index-info"], &records, 0)?;
        let after = self.git(&list, &[], INDEX_BYTES)?;
        let (actual, remaining) = entries(&after, &keys)?;
        if other != remaining || actual != stages {
            return Err(Unsupported);
        }
        Ok(())
    }

    // Hash only the bytes read through the resolution's pinned directory.
    pub(crate) fn store_working(&self, path: &[u8], bytes: &[u8]) -> Result<String, Error> {
        self.hash(bytes, Blob::StoreWorking(path))
    }

    fn partial_edit(&mut self, paths: &[Vec<u8>], partial: &Partial) -> Result<Stage, Error> {
        let path = &paths[0];
        if let Some(working) = &partial.working {
            self.attributes(paths)?;
            // Either side may undergo conversion independently (e.g. a
            // range can restore CRLF in an otherwise LF-only file).
            for bytes in [working, &partial.result] {
                let raw = self.hash(bytes, Blob::Raw)?;
                if self.hash(bytes, Blob::CheckConversion(path))? != raw {
                    return Err(Unsupported);
                }
                if raw == partial.index.oid.as_ref() {
                    return Err(Invalid);
                }
            }
        }
        let oid = self.hash(&partial.result, Blob::StoreResult)?;
        let mode = partial.index.mode;
        let mut record = format!("{mode:o} {oid}\t").into_bytes();
        record.extend_from_slice(path);
        self.git(&["update-index", "-z", "--index-info"], &[record], 0)?;
        if partial.working.is_some() {
            self.attributes(paths)?;
        }
        Ok(Stage {
            mode,
            oid: oid.into(),
        })
    }

    /// Unchanged stage-zero entries for a working-tree-only operation.
    /// An intent-to-add placeholder must never supply an empty replacement.
    pub(super) fn working_base(&mut self, paths: &[Vec<u8>]) -> Result<Vec<Option<Stage>>, Error> {
        Ok(self.working_index(paths)?.stages)
    }

    pub(super) fn working_index(&mut self, paths: &[Vec<u8>]) -> Result<WorkingIndex, Error> {
        self.standalone()?;
        let positions = positions(paths);
        let data = self.git(
            &["ls-files", "--sparse", "-v", "--stage", "-z"],
            &[],
            INDEX_BYTES,
        )?;
        let (stages, _) = entries(&data, &positions)?;
        let names = self.staged_names(&self.empty_tree()?)?;
        let visible = visible(&names, &positions);
        if stages
            .iter()
            .zip(visible)
            .any(|(s, present)| s.is_some() != present)
        {
            return Err(Unsupported);
        }
        // Raw blobs are a valid working image only without conversions.
        self.attributes(paths)?;
        if self.inputs.attrs.as_deref() != Some(&[]) {
            return Err(Unsupported);
        }
        for key in ["core.autocrlf", "core.sparseCheckout"] {
            if self.git(
                &["config", "--default=false", "--type=bool", "--get", key],
                &[],
                32,
            )? != b"false\n"
            {
                return Err(Unsupported);
            }
        }
        Ok(WorkingIndex { stages, data, names })
    }

    pub fn build(
        &mut self,
        action: Action,
        paths: &[Vec<u8>],
        partial: Option<&Partial>,
    ) -> Result<Vec<Change>, Error> {
        self.standalone()?;
        let list = ["ls-files", "--sparse", "-v", "--stage", "-z"];
        let before = self.git(&list, &[], INDEX_BYTES)?;
        let positions = positions(paths);
        let (mut old, rest) = entries(&before, &positions)?;
        let mut visibility = None;
        let mut expected = None;
        match (partial, action, &self.base.oid) {
            (Some(partial), _, _) => {
                if old[0].as_ref() != Some(&partial.index) {
                    return Err(Changed);
                }
                // Apply already reverified the entire index, HEAD and
                // worktree capture. Their identities cannot be retargeted.
                if !self.publish {
                    partial.verify(self.base, self.inputs, &paths[0])?;
                    if !self.staged(&self.empty_tree()?, &positions)?[0] {
                        return Err(Unsupported);
                    }
                }
                expected = Some(self.partial_edit(paths, partial)?);
            }
            (None, Action::Stage, _) => {
                self.attributes(paths)?;
                if old
                    .iter()
                    .enumerate()
                    .any(|(i, entry)| entry.is_some() && self.inputs.empty_file(i))
                {
                    let tree = self.empty_tree()?;
                    let staged = self.staged(&tree, &positions)?;
                    visibility = Some((tree, staged));
                }
                self.git(
                    &["check-ignore", "-z", "--stdin"],
                    paths,
                    super::NAME_BYTES + paths.len() * 3,
                )?;
                // update-index accepts exact names. A replacement directory
                // can never turn a single selected file into a subtree add.
                self.git(
                    &["update-index", "--add", "--remove", "-z", "--stdin"],
                    paths,
                    0,
                )?;
                self.attributes(paths)?;
            }
            (None, Action::Unstage, Some(oid)) => {
                self.git(
                    &[
                        "--literal-pathspecs",
                        "restore",
                        "--staged",
                        &format!("--source={oid}"),
                        "--pathspec-from-file=-",
                        "--pathspec-file-nul",
                    ],
                    paths,
                    0,
                )?;
            }
            (None, Action::Unstage, None) => {
                self.git(
                    &["update-index", "--force-remove", "-z", "--stdin"],
                    paths,
                    0,
                )?;
            }
        }
        if fs::metadata(&self.index)?.len() > INDEX_BYTES as u64 {
            return Err(TooLarge);
        }
        let after = self.git(&list, &[], INDEX_BYTES)?;
        let (new, remaining) = entries(&after, &positions)?;
        if rest != remaining || (expected.is_some() && new[0] != expected) {
            return Err(Unsupported);
        }
        if let Some((tree, was_staged)) = visibility {
            let staged = self.staged(&tree, &positions)?;
            for (i, entry) in old.iter_mut().enumerate() {
                if self.inputs.empty_file(i) && *entry == new[i] && !was_staged[i] && staged[i] {
                    // Report the same absent index side as porcelain for .A.
                    *entry = None;
                }
            }
        }
        paths
            .iter()
            .zip(old)
            .zip(new)
            .map(|((path, before), after)| {
                if before == after {
                    return Err(Invalid);
                }
                Ok(Change {
                    path: path.clone(),
                    before,
                    after,
                })
            })
            .collect()
    }
}

// write-tree may refresh the cache-tree and run post-index-change. Use
// the same guarded scratch index even when writing real tree objects.
pub(crate) fn write_tree(
    base: &Base,
    inputs: &mut Inputs,
    publish: bool,
    amend: bool,
) -> Result<String, Error> {
    if amend && base.oid.is_none() {
        return Err(Unsupported);
    }
    let edit = Edit::new(base, inputs, publish)?;
    let tree = edit.tree()?;
    if !publish && !amend {
        let parent_tree = match base.oid.as_deref() {
            Some(parent) => parse_oid(edit.git(
                &["rev-parse", "--verify", &format!("{parent}^{{tree}}")],
                &[],
                65,
            )?)?,
            None => edit.empty_tree()?,
        };
        if tree == parent_tree {
            return Err(Unsupported);
        }
    }
    Ok(tree)
}

pub(crate) fn parse_oid(bytes: Vec<u8>) -> Result<String, Error> {
    let oid = std::str::from_utf8(&bytes)
        .ok()
        .and_then(|s| s.strip_suffix('\n'))
        .filter(|s| is_commit_sha(s))
        .ok_or(Unavailable)?;
    Ok(oid.into())
}

// Hold the untouched entries as slices. A large repository only allocates
// decoded stages for the requested names.
fn positions(paths: &[Vec<u8>]) -> HashMap<&[u8], usize> {
    paths
        .iter()
        .enumerate()
        .map(|(i, p)| (p.as_slice(), i))
        .collect()
}

pub(super) fn selected_rows(
    data: &[u8],
    paths: &[Vec<u8>],
) -> Result<Vec<Option<Stage>>, Error> {
    Ok(entries(data, &positions(paths))?.0)
}

pub(super) struct WorkingIndex {
    pub stages: Vec<Option<Stage>>,
    data: Vec<u8>,
    names: Vec<u8>,
}

impl WorkingIndex {
    // -v preserves assume-unchanged and skip-worktree. The second
    // stream separates intent-to-add from a real empty staged blob.
    pub(super) fn digest(&self) -> [u8; 32] {
        use sha2::{Digest, Sha256};
        let mut hash = Sha256::new();
        hash.update((self.data.len() as u64).to_be_bytes());
        hash.update(&self.data);
        hash.update(&self.names);
        hash.finalize().into()
    }
}

fn visible(names: &[u8], positions: &HashMap<&[u8], usize>) -> Vec<bool> {
    let mut staged = vec![false; positions.len()];
    for name in names.split(|b| *b == 0) {
        if let Some(&i) = positions.get(name) {
            staged[i] = true;
        }
    }
    staged
}

type Entries<'a> = (Vec<Option<Stage>>, Vec<&'a [u8]>);

fn entries<'a>(data: &'a [u8], positions: &HashMap<&[u8], usize>) -> Result<Entries<'a>, Error> {
    let mut selected = vec![None; positions.len()];
    let mut other = Vec::new();
    if data.is_empty() {
        return Ok((selected, other));
    }
    for line in data
        .strip_suffix(&[0])
        .ok_or(Unavailable)?
        .split(|b| *b == 0)
    {
        let tab = line.iter().position(|b| *b == b'\t').ok_or(Unavailable)?;
        let name = &line[tab + 1..];
        if name.ends_with(b"/") {
            return Err(Unsupported); // sparse directory
        }
        let Some(&i) = positions.get(name) else {
            other.push(line);
            continue;
        };
        let fields = std::str::from_utf8(&line[..tab]).map_err(|_| Unavailable)?;
        let mut fields = fields.split(' ');
        // Only a regular stage-zero entry. In particular do not clear
        // assume-unchanged or skip-worktree on a selected path.
        let (Some("H"), Some(mode), Some(oid), Some("0"), None) = (
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
        ) else {
            return Err(Unsupported);
        };
        let mode = u32::from_str_radix(mode, 8).map_err(|_| Unavailable)?;
        if !matches!(mode, 0o100644 | 0o100755 | 0o120000)
            || !is_commit_sha(oid)
            || selected[i].is_some()
        {
            return Err(Unsupported);
        }
        selected[i] = Some(Stage {
            mode,
            oid: oid.into(),
        });
    }
    Ok((selected, other))
}

#[test]
fn cancelling_stash_preview_stops_scratch_object_creation() {
    use crate::{checkout::Checkout, support::git};
    use std::sync::atomic::Ordering;

    let home = tempfile::tempdir().unwrap();
    let dir = home.path();
    git(dir, &["init", "-qb", "main"], b"");
    let checkout = Checkout::open(dir).unwrap();
    let base = Base::read(&checkout).unwrap();
    let mut inputs = Inputs::index_only(&base.layout).unwrap();
    let cancelled = AtomicBool::new(false);
    let edit = Edit::preview(&base, &mut inputs, &cancelled).unwrap();
    let scratch = edit.scratch.path().to_owned();
    let first = edit.stash_object(b"first", false).unwrap();
    let next = git(dir, &["hash-object", "--stdin"], b"next");
    let object = |id: &str| scratch.join("objects").join(&id[..2]).join(&id[2..]);
    assert!(object(&first).is_file());
    cancelled.store(true, Ordering::Release);
    assert!(edit.stash_object(b"next", false).is_err());
    assert!(!object(&next).exists());
    drop(edit);
    assert!(!scratch.exists());
    assert!(!dir.join(".git/index.lock").exists());
}
