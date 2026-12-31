//! Gitlinks belong to the parent index. Their working commits and local
//! edits belong to separate checkouts, even when parent status is unchanged.
use crate::{checkout::Checkout, guard, index, operation, snapshot, status::StatusKind, GitError};
use keepdeck_fs::beneath::{open_beneath, open_dir, stat_beneath, stat_of, Kind, Stat};
use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::io::{ErrorKind, Read};
use std::os::unix::ffi::OsStrExt;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use Error::*;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    Changed,
    Unsupported,
    Unavailable,
    Limit,
    Cancelled,
}

impl From<GitError> for Error {
    fn from(_: GitError) -> Self {
        Unavailable
    }
}

impl From<std::io::Error> for Error {
    fn from(_: std::io::Error) -> Self {
        Unavailable
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub struct Module {
    pub path: Vec<u8>,
    /// None means that the parent has unmerged gitlink stages only.
    pub index: Option<String>,
    pub head: Option<String>,
    pub state: State,
}

#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub enum State {
    Uninitialized,
    Unknown,
    Checkout {
        oid: String,
        staged: bool,
        unstaged: bool,
        untracked: bool,
        conflicted: bool,
        nested_unchecked: bool,
        absorbed: bool,
    },
}

// Keep all four slots for the final consistency check, even though only
// stage zero is ever a target for Update.
type Links = BTreeMap<Vec<u8>, [Option<String>; 4]>;

pub(crate) fn links(c: &Checkout, head: Option<&str>) -> Result<Links, Error> {
    scan(c.selected(), head, 128)
}

fn scan(selected: &Path, head: Option<&str>, limit: usize) -> Result<Links, Error> {
    let args = match head {
        Some(oid) => ["-c", "submodule.recurse=false", "ls-tree", "-r", "-z", oid, "--", "."],
        None => ["-c", "submodule.recurse=false", "ls-files", "--stage", "--cached", "-z", "--", "."],
    };
    let output = guard::read(selected, &args, 16 * 1024 * 1024)?;
    if output.truncated {
        return Err(Limit);
    }
    let mut result = Links::new();
    for row in output.bytes.split_inclusive(|&b| b == 0) {
        let row = row.strip_suffix(&[0]).ok_or(Unavailable)?;
        let Some(link) = row.strip_prefix(b"160000 ") else {
            continue;
        };
        let mut parts = link.splitn(2, |&b| b == b'\t');
        let header = parts.next().ok_or(Unavailable)?;
        let path = parts.next().ok_or(Unavailable)?;
        let (oid, stage) = if head.is_some() {
            (header.strip_prefix(b"commit ").ok_or(Unavailable)?, 0)
        } else {
            let [oid @ .., b' ', stage @ b'0'..=b'3'] = header else {
                return Err(Unavailable);
            };
            (oid, usize::from(*stage - b'0'))
        };
        if !matches!(oid.len(), 40 | 64) {
            return Err(Unavailable);
        }
        let oid = operation::oid(oid, oid.len()).ok_or(Unavailable)?;
        let slots = result.entry(path.to_vec()).or_default();
        if (stage == 0 && slots[1..].iter().any(Option::is_some))
            || (stage != 0 && slots[0].is_some())
            || slots[stage].replace(oid).is_some()
        {
            return Err(Unavailable);
        }
        if result.len() > limit {
            return Err(Limit);
        }
    }
    Ok(result)
}

pub(crate) fn current(c: &Checkout, version: &str) -> Result<snapshot::Snapshot, Error> {
    let snap = snapshot::read(c, c.selected() == c.layout().root).map_err(|error| match error {
        snapshot::SnapshotError::Changed => Changed,
        snapshot::SnapshotError::Unavailable | snapshot::SnapshotError::ExternalFilter => Unavailable,
    })?;
    if snap.version != version {
        return Err(Changed);
    }
    Ok(snap)
}

// A standard absorbed gitdir is below the parent's private modules/
// directory. Reject an arbitrary gitfile before asking Git to discover it.
fn absorbed(private: &Path, root: &Path, file: std::fs::File) -> Result<PathBuf, Error> {
    let mut raw = Vec::new();
    file.take(4097).read_to_end(&mut raw)?;
    if raw.len() > 4096 {
        return Err(Unsupported);
    }
    let line = raw.strip_suffix(b"\n").unwrap_or(&raw);
    let path = line.strip_prefix(b"gitdir: ").ok_or(Unsupported)?;
    let mut target = root.to_path_buf();
    let mut descending = false;
    for part in Path::new(OsStr::from_bytes(path)).components() {
        match part {
            Component::RootDir => target = PathBuf::from("/"),
            Component::ParentDir if !descending && target.pop() => (),
            Component::Normal(name) => {
                descending = true;
                target.push(name);
            }
            _ => return Err(Unsupported),
        }
    }
    let relative = target.strip_prefix(private).map_err(|_| Unsupported)?;
    if !relative.starts_with("modules")
        || relative == Path::new("modules")
        || stat_beneath(&open_dir(private)?, relative)?.kind != Kind::Dir
    {
        return Err(Unsupported);
    }
    Ok(target)
}

fn gitdir(
    private: &Path,
    root: &Path,
    dir: &std::fs::File,
) -> Result<Option<PathBuf>, Error> {
    let dot = Path::new(".git");
    let expected = match stat_beneath(dir, dot) {
        Ok(s) if s.kind == Kind::Dir => root.join(dot),
        Ok(s) if s.kind == Kind::File => absorbed(private, root, open_beneath(dir, dot)?)?,
        Err(e) if e.kind() == ErrorKind::NotFound => {
            return Ok(None);
        }
        _ => return Err(Unsupported),
    };
    let private = if expected == root.join(dot) {
        open_beneath(dir, dot)?
    } else {
        let relative = expected.strip_prefix(private).map_err(|_| Unsupported)?;
        open_beneath(&open_dir(private)?, relative)?
    };
    match stat_beneath(&private, Path::new("commondir")) {
        Err(e) if e.kind() == ErrorKind::NotFound => (),
        _ => return Err(Unsupported),
    }
    Ok(Some(expected))
}

// Status can resolve even a dirty-only gitlink through its gitfile before
// the catalog sees it. Check the indexed byte paths using the same routing
// rules as child(), without asking Git to discover any nested repository.
pub(crate) struct StatusLinks {
    links: Links,
    routes: BTreeMap<Vec<u8>, Route>,
}

#[derive(Eq, PartialEq)]
enum Route {
    Missing,
    File(Stat),
    Local(Stat, Option<Stat>),
    Excluded,
}

fn route(parent: &std::fs::File, selected: &Path, private: &Path, path: &Path) -> Result<Route, Error> {
    let before = match stat_beneath(parent, path) {
        Ok(stat) if stat.kind == Kind::Dir => stat,
        // A regular file cannot supply a nested .git. Let porcelain
        // compare its mode, then recheck the same leaf in finish.
        Ok(stat) if stat.kind == Kind::File => return Ok(Route::File(stat)),
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Route::Missing),
        _ => return Ok(Route::Excluded),
    };
    let dir = open_beneath(parent, path)?;
    if stat_of(&dir)? != before {
        return Err(Changed);
    }
    let marker = stat_beneath(&dir, Path::new(".git")).ok();
    let local = gitdir(private, &selected.join(path), &dir).is_ok();
    if marker != stat_beneath(&dir, Path::new(".git")).ok()
        || stat_beneath(parent, path)? != before
    {
        return Err(Changed);
    }
    Ok(if local { Route::Local(before, marker) } else { Route::Excluded })
}

impl StatusLinks {
    pub(crate) fn inspect(selected: &Path, private: &Path) -> Result<Self, Error> {
        let links = scan(selected, None, index::MAX_PATHS)?;
        index::validate_paths(&links.keys().cloned().collect::<Vec<_>>()).map_err(|_| Unsupported)?;
        let parent = open_dir(selected)?;
        let mut routes = BTreeMap::new();
        for name in links.keys() {
            let path = Path::new(OsStr::from_bytes(name));
            routes.insert(name.clone(), route(&parent, selected, private, path)?);
        }
        Ok(Self { links, routes })
    }

    pub(crate) fn restrict(&self, git: &mut std::process::Command) {
        for (name, route) in &self.routes {
            if *route != Route::Excluded {
                continue;
            }
            let mut spec = std::ffi::OsString::from(":(exclude,literal)");
            spec.push(OsStr::from_bytes(name));
            git.arg(spec);
        }
    }

    pub(crate) fn finish(
        self,
        selected: &Path,
        private: &Path,
        status: &mut crate::status::RepoStatus,
    ) -> Result<(), Error> {
        use crate::status::{Stage, StatusEntry, Tracked, MAX_ENTRIES};
        let parent = open_dir(selected)?;
        let mut excluded = Vec::new();
        for (name, expected) in self.routes {
            let path = Path::new(OsStr::from_bytes(&name));
            if route(&parent, selected, private, path)? != expected {
                return Err(Changed);
            }
            if expected == Route::Excluded {
                excluded.push(name);
            }
        }
        if excluded.is_empty() {
            return Ok(());
        }
        // Excluding a path also suppresses its staged change. Rebuild an
        // exact gitlink modification from the parent alone. Fail closed
        // for unresolved stages, additions, renames or type transitions.
        let head = scan(selected, Some(status.oid.as_deref().ok_or(Unsupported)?), index::MAX_PATHS)?;
        for name in excluded {
            let before = head.get(&name).and_then(|row| row[0].as_ref()).ok_or(Unsupported)?;
            let after = self.links[&name][0].as_ref().ok_or(Unsupported)?;
            if before == after {
                continue;
            }
            if status.entries.len() >= MAX_ENTRIES {
                return Err(Limit);
            }
            let stage = |oid: &str| Stage { mode: 0o160000, oid: oid.into() };
            status.entries.push(StatusEntry {
                path: name.into(),
                orig_path: None,
                staged: 'M',
                unstaged: '.',
                kind: StatusKind::Ordinary(Box::new(Tracked {
                    sub: *b"S...",
                    head: stage(before),
                    index: stage(after),
                    worktree_mode: 0o160000,
                })),
            });
        }
        Ok(())
    }
}

pub(crate) fn child(c: &Checkout, name: &[u8]) -> Result<Option<Checkout>, Error> {
    let path = Path::new(OsStr::from_bytes(name));
    let parent = open_dir(c.selected())?;
    let root = c.selected().join(path);
    let before = match stat_beneath(&parent, path) {
        Ok(stat) if stat.kind == Kind::Dir => stat,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        _ => return Err(Unsupported),
    };
    let dir = open_beneath(&parent, path)?;
    if stat_of(&dir)? != before {
        return Err(Changed);
    }
    let Some(expected) = gitdir(&c.layout().private, &root, &dir)? else {
        return if root.read_dir()?.next().is_none() {
            Ok(None)
        } else {
            Err(Unsupported)
        };
    };
    let checkout = Checkout::open(&root)?;
    let layout = checkout.layout();
    if layout.root != root
        || layout.private != expected
        || layout.common != expected
        || stat_of(&dir)? != stat_beneath(&parent, path)?
    {
        return Err(Changed);
    }
    Ok(Some(checkout))
}

fn observe(c: &Checkout, name: &[u8]) -> Result<State, Error> {
    let Some(child) = child(c, name)? else {
        return Ok(State::Uninitialized);
    };
    let status = snapshot::read(&child, false)
        .map_err(|_| Unavailable)?
        .status;
    let mut staged = false;
    let mut unstaged = false;
    let mut untracked = false;
    let mut conflicted = false;
    for row in status.entries {
        match row.kind {
            StatusKind::Untracked => untracked = true,
            StatusKind::Unmerged(_) => conflicted = true,
            _ => {
                staged |= row.staged != '.';
                unstaged |= row.unstaged != '.';
            }
        }
    }
    Ok(State::Checkout {
        oid: status.oid.ok_or(Unavailable)?,
        staged,
        unstaged,
        untracked,
        conflicted,
        nested_unchecked: status.submodules_unchecked,
        absorbed: child.layout().private != child.selected().join(".git"),
    })
}

pub fn list(c: &Checkout, version: &str, cancelled: &AtomicBool) -> Result<Vec<Module>, Error> {
    if cancelled.load(Ordering::Acquire) {
        return Err(Cancelled);
    }
    let snap = current(c, version)?;
    let index = links(c, None)?;
    index::validate_paths(&index.keys().cloned().collect::<Vec<_>>()).map_err(|_| Unsupported)?;
    let mut head = match snap.status.oid {
        Some(oid) => links(c, Some(&oid))?,
        None => Links::new(),
    };
    let mut modules = Vec::new();
    for (path, stages) in &index {
        if cancelled.load(Ordering::Acquire) {
            return Err(Cancelled);
        }
        modules.push(Module {
            head: head.remove(path).and_then(|mut slots| slots[0].take()),
            index: stages[0].clone(),
            state: observe(c, path).unwrap_or(State::Unknown),
            path: path.clone(),
        });
    }
    if links(c, None)? != index {
        return Err(Changed);
    }
    current(c, version)?;
    verify_heads(c, &modules, cancelled)?;
    Ok(modules)
}

// The parent can report the same modified gitlink for two different
// commits. Check the actual child after the last parent snapshot.
fn verify_heads(c: &Checkout, modules: &[Module], cancelled: &AtomicBool) -> Result<(), Error> {
    for module in modules {
        if cancelled.load(Ordering::Acquire) {
            return Err(Cancelled);
        }
        let expected = match &module.state {
            State::Unknown => continue,
            State::Uninitialized => None,
            State::Checkout { oid, .. } => Some(oid),
        };
        let observed = child(c, &module.path).map_err(|_| Changed)?;
        match (&observed, expected) {
            (None, None) => (),
            (Some(current), Some(oid)) => {
                let actual = crate::repo::head_commit(current.selected()).map_err(|_| Changed)?;
                if actual.as_ref() != Some(oid) {
                    return Err(Changed);
                }
                current.verify_with_cancel(Some(cancelled)).map_err(|_| {
                    if cancelled.load(Ordering::Acquire) {
                        Cancelled
                    } else {
                        Changed
                    }
                })?;
            }
            _ => return Err(Changed),
        }
    }
    if cancelled.load(Ordering::Acquire) {
        return Err(Cancelled);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::support::git;

    #[test]
    fn final_catalog_check_rejects_a_second_dirty_tip_and_late_cancellation() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        git(root, &["init", "-qb", "main"], b"");
        git(root, &["init", "-qb", "main", "lib"], b"");
        let lib = root.join("lib");
        let advance = || git(&lib, &["commit", "--allow-empty", "-qm", "advance"], b"");
        advance();
        let oid = git(&lib, &["rev-parse", "HEAD"], b"");
        git(
            root,
            &["update-index", "--add", "--cacheinfo", &format!("160000,{oid},lib")],
            b"",
        );
        git(root, &["commit", "-qm", "pin"], b"");
        let parent = Checkout::open(root).unwrap();
        advance();
        let version = snapshot::read(&parent, true).unwrap().version;
        let cancelled = AtomicBool::new(false);
        let rows = list(&parent, &version, &cancelled).unwrap();
        advance();
        current(&parent, &version).unwrap();
        assert_eq!(verify_heads(&parent, &rows, &cancelled), Err(Changed));
        cancelled.store(true, Ordering::Release);
        assert_eq!(verify_heads(&parent, &[], &cancelled), Err(Cancelled));
    }
}
