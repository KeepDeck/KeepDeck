//! Git owns the index format, byte paths, mode handling and conversions.
//! Compare the whole entry list, including flags, before trusting its delta.
use super::{
    cmd, command, Action, Base, Change, Changed, Error, Inputs, Invalid, Stage, TooLarge,
    Unavailable, Unsupported, INDEX_BYTES,
};
use crate::{head::is_commit_sha, GitError};
use std::collections::HashMap;
use std::fs;
use std::io::{Seek, Write};
use std::os::unix::ffi::OsStrExt;
use std::path::PathBuf;
use std::process::Stdio;

pub(super) struct Edit<'a> {
    base: &'a Base,
    inputs: &'a mut Inputs,
    scratch: tempfile::TempDir,
    pub index: PathBuf,
    publish: bool,
}

impl<'a> Edit<'a> {
    pub fn new(base: &'a Base, inputs: &'a mut Inputs, publish: bool) -> Result<Self, Error> {
        let scratch = tempfile::tempdir()?;
        let index = scratch.path().join("index");
        inputs.seed(&index)?;
        if !publish {
            fs::create_dir(scratch.path().join("objects"))?;
        }
        Ok(Self {
            base,
            inputs,
            scratch,
            index,
            publish,
        })
    }

    fn git(&self, args: &[&str], paths: &[Vec<u8>], cap: usize) -> Result<Vec<u8>, Error> {
        let root = &self.base.layout.root;
        let (mut git, shown) = if args.contains(&"update-index") || args.contains(&"restore") {
            super::guarded_command(root, args)?
        } else {
            command(root, args)
        };
        git.env("GIT_INDEX_FILE", &self.index);
        if !self.publish {
            let objects = self.base.layout.common.join("objects");
            // A colon would introduce a second object directory.
            if objects.as_os_str().as_bytes().contains(&b':') {
                return Err(Unsupported);
            }
            git.env("GIT_OBJECT_DIRECTORY", self.scratch.path().join("objects"))
                .env("GIT_ALTERNATE_OBJECT_DIRECTORIES", objects);
        }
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
        let result =
            cmd::run_interruptible(git, stdin, shown, Some(cap), Some(cmd::GIT_TIMEOUT), None);
        match result {
            Err(GitError::Command {
                status: Some(1), ..
            }) if ignore => Ok(Vec::new()),
            Err(_) => Err(Unavailable),
            Ok(_) if ignore => Err(Invalid),
            Ok(out) if out.truncated => Err(TooLarge),
            Ok(out) => Ok(out.bytes),
        }
    }

    fn attributes(&mut self, paths: &[Vec<u8>]) -> Result<(), Error> {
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
    fn standalone(&self) -> Result<(), Error> {
        let layout = &self.base.layout;
        fs::write(
            self.scratch.path().join("HEAD"),
            b"ref: refs/heads/preview\n",
        )?;
        let (mut git, shown) = command(&layout.root, &["rev-parse", "--shared-index-path"]);
        git.env("GIT_DIR", self.scratch.path())
            .env("GIT_INDEX_FILE", &self.index)
            .env("GIT_WORK_TREE", &layout.root)
            .env("GIT_COMMON_DIR", &layout.common);
        let output = cmd::run_interruptible(
            git,
            Stdio::null(),
            shown,
            Some(0),
            Some(cmd::GIT_TIMEOUT),
            None,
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
        let names = self.git(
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
        )?;
        let mut staged = vec![false; positions.len()];
        for name in names.split(|b| *b == 0) {
            if let Some(&i) = positions.get(name) {
                staged[i] = true;
            }
        }
        Ok(staged)
    }

    pub fn build(&mut self, action: Action, paths: &[Vec<u8>]) -> Result<Vec<Change>, Error> {
        self.standalone()?;
        let list = ["ls-files", "--sparse", "-v", "--stage", "-z"];
        let before = self.git(&list, &[], INDEX_BYTES)?;
        let positions: HashMap<_, _> = paths
            .iter()
            .enumerate()
            .map(|(i, p)| (p.as_slice(), i))
            .collect();
        let (mut old, rest) = entries(&before, &positions)?;
        let mut visibility = None;
        match (action, &self.base.oid) {
            (Action::Stage, _) => {
                self.attributes(paths)?;
                if old
                    .iter()
                    .enumerate()
                    .any(|(i, entry)| entry.is_some() && self.inputs.empty_file(i))
                {
                    let output = self.git(&["hash-object", "-t", "tree", "--stdin"], &[], 65)?;
                    let tree = std::str::from_utf8(&output)
                        .map_err(|_| Unavailable)?
                        .trim_end();
                    if !is_commit_sha(tree) {
                        return Err(Unavailable);
                    }
                    visibility = Some((tree.to_owned(), self.staged(tree, &positions)?));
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
            (Action::Unstage, Some(oid)) => {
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
            (Action::Unstage, None) => {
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
        if rest != remaining {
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

// Hold the untouched entries as slices. A large repository only allocates
// decoded stages for the requested names.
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
