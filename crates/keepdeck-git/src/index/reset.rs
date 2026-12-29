//! Reset has three independent inputs. HEAD alone cannot reconstruct a
//! staged blob, even when the working file looks exactly like HEAD.
mod apply;
mod restore;
mod saved;
use super::{
    discard, validate_paths, Base, Changed, Checkout, Edit, Error, Inputs, Invalid, Stage,
    TooLarge, Unsupported, INDEX_BYTES, NAME_BYTES, WORK_BYTES,
};
use crate::{commit, compare, operation, snapshot::Snapshot, status::StatusKind};
pub use apply::{restore, run};
use keepdeck_fs::beneath::open_dir;
pub use restore::preview_restore;
pub use saved::{copies, point, Point};
use std::collections::{BTreeSet, HashSet};
use std::sync::atomic::AtomicBool;

#[derive(Clone, Copy, Eq, PartialEq, Hash, Debug)]
pub enum Mode {
    Soft,
    Mixed,
    Hard,
}

#[derive(Eq, PartialEq, Hash)]
pub struct File {
    pub path: Vec<u8>,
    pub head: Option<Stage>,
    pub index: Option<Stage>,
    pub working: Option<Stage>,
    pub next_head: Option<Stage>,
    pub next_index: Option<Stage>,
    pub next_working: Option<Stage>,
}

#[derive(Eq, PartialEq)]
pub struct Plan {
    pub mode: Mode,
    pub branch: Option<Box<[u8]>>,
    pub before: String,
    pub after: String,
    pub files: Vec<File>,
    pub evidence: String,
}

fn context(c: &Checkout, base: &Base) -> Result<(), Error> {
    operation::plan::check_history(c).map_err(|_| Unsupported)?;
    if base.operation != operation::Operation::None
        || base.oid.is_none()
        || commit::hook(c.selected(), "reference-transaction")?
        || commit::hook(c.selected(), "post-index-change")?
    {
        return Err(Unsupported);
    }
    if let Some(raw) = &base.branch {
        let branch = std::str::from_utf8(raw).map_err(|_| Unsupported)?;
        let name = format!("refs/heads/{branch}");
        let direct = crate::guard::read(
            c.selected(),
            &["symbolic-ref", "--no-recurse", "HEAD"],
            65536,
        )?;
        if direct.truncated || direct.bytes.strip_suffix(b"\n") != Some(name.as_bytes()) {
            return Err(Unsupported);
        }
        operation::branch::worktrees::check(c, &[&name]).map_err(|_| Unsupported)?;
        operation::control::check_symbolic_users(c, &name).map_err(|_| Unsupported)?;
    }
    Ok(())
}

fn paths(
    edit: &Edit<'_>,
    snap: &Snapshot,
    head: &str,
    tree: &str,
    target: &str,
) -> Result<Vec<Vec<u8>>, Error> {
    let mut names = BTreeSet::new();
    for from in [head, tree] {
        let raw = edit.git(
            &[
                "diff-tree",
                "-r",
                "--no-renames",
                "--no-ext-diff",
                "--no-textconv",
                "--name-only",
                "-z",
                from,
                target,
                "--",
            ],
            &[],
            NAME_BYTES,
        )?;
        for path in raw.split_inclusive(|b| *b == 0) {
            names.insert(path.strip_suffix(&[0]).ok_or(Invalid)?.to_vec());
            if names.len() > discard::MAX_FILES {
                return Err(TooLarge);
            }
        }
    }
    for row in &snap.status.entries {
        if matches!(row.kind, StatusKind::Untracked) {
            continue;
        }
        names.insert(row.path.to_vec());
        if let Some(old) = &row.orig_path {
            names.insert(old.to_vec());
        }
        if names.len() > discard::MAX_FILES {
            return Err(TooLarge);
        }
    }
    let names = names.into_iter().collect::<Vec<_>>();
    validate_paths(&names)?;
    let mut folded = HashSet::new();
    if names.iter().any(|path| {
        !folded.insert(path.to_ascii_lowercase())
            || path
                .rsplit(|b| *b == b'/')
                .next()
                .is_some_and(|p| p.eq_ignore_ascii_case(b".gitattributes"))
    }) {
        return Err(Unsupported);
    }
    Ok(names)
}

// Rebuild a fresh stage-zero index in scratch space. A tree omits intent
// entries and significant flags, while stat-cache refreshes leave this
// logical comparison unchanged. Never silently flatten a special index.
fn inspect(
    edit: &mut Edit<'_>,
    paths: &[Vec<u8>],
    tree: &str,
) -> Result<Vec<Option<Stage>>, Error> {
    let index = edit.working_base(paths)?;
    let list = ["ls-files", "--sparse", "-v", "--stage", "-z"];
    let rows = edit.git(&list, &[], INDEX_BYTES)?;
    std::fs::remove_file(&edit.index)?;
    edit.git(&["read-tree", tree], &[], 0)?;
    if rows != edit.git(&list, &[], INDEX_BYTES)? {
        return Err(Unsupported);
    }
    Ok(index)
}

fn stages(edit: &Edit<'_>, paths: &[Vec<u8>], oid: &str) -> Result<Vec<Option<Stage>>, Error> {
    edit.git(&["read-tree", oid], &[], 0)?;
    let stages = edit.selected(paths)?;
    if stages
        .iter()
        .flatten()
        .any(|s| !matches!(s.mode, 0o100644 | 0o100755))
    {
        return Err(Unsupported);
    }
    Ok(stages)
}

type Working = ((u64, u64), Option<discard::Image>);

fn read_work(
    root: &std::fs::File,
    path: &[u8],
    mode: Mode,
    budget: &mut usize,
) -> Result<Working, Error> {
    match discard::directory_if_present(root, path)? {
        Some((dir, name)) => Ok((discard::id(&dir)?, discard::working(&dir, name, budget)?)),
        // Only a nested path can lack its parent. Record the root identity
        // so a directory appearing later invalidates the approval.
        None if mode != Mode::Hard => Ok((discard::id(root)?, None)),
        None => Err(Unsupported),
    }
}

struct Job {
    plan: Plan,
    tree: String,
    next_tree: String,
    work: Vec<discard::Entry>,
    digest: [u8; 32],
    config: [u8; 32],
}

pub fn preview(c: &Checkout, version: &str, target: &str, mode: Mode) -> Result<Plan, Error> {
    Ok(build(c, version, target, mode)?.plan)
}

fn build(c: &Checkout, version: &str, target: &str, mode: Mode) -> Result<Job, Error> {
    let base = Base::read(c)?;
    context(c, &base)?;
    let head = base.oid.as_deref().ok_or(Unsupported)?;
    compare::range::reachable(c, target, &AtomicBool::new(false)).map_err(|_| Unsupported)?;
    let mut inputs = Inputs::index_only(&base.layout)?;
    let digest = inputs.index_digest()?.ok_or(Unsupported)?;
    let mut edit = Edit::new(&base, &mut inputs, false)?;
    // tree() rejects a split index in scratch space. A live status
    // snapshot before that probe would freshen sharedindex.* on refusal.
    let tree = edit.tree()?;
    let snap = discard::snapshot(c, version)?;
    let paths = paths(&edit, &snap, head, &tree, target)?;
    let index = inspect(&mut edit, &paths, &tree)?;
    let from = stages(&edit, &paths, head)?;
    let to = stages(&edit, &paths, target)?;
    let next_tree = if mode == Mode::Soft {
        tree.clone()
    } else {
        edit.tree()?
    };
    let root = open_dir(c.selected())?;
    let mut remaining = WORK_BYTES;
    let mut files = Vec::new();
    let mut work = Vec::new();
    for (((path, index), old), next) in paths.into_iter().zip(index).zip(from).zip(to) {
        if index.as_ref().is_some_and(|s| s.mode == 0o120000) {
            return Err(Unsupported);
        }
        let (parent, original) = read_work(&root, &path, mode, &mut remaining)?;
        let working = discard::working_stage(&edit, original.as_ref())?;
        let discarded = if mode == Mode::Hard {
            // A staged deletion may already have an untracked replacement.
            if index.is_none() && original.is_some() {
                return Err(Unsupported);
            }
            next.as_ref()
                .map(|s| discard::target(&edit, s, original.as_ref(), 0, &mut remaining))
                .transpose()?
        } else {
            None
        };
        files.push(File {
            path: path.clone(),
            head: old,
            next_index: if mode == Mode::Soft {
                index.clone()
            } else {
                next.clone()
            },
            next_working: if mode == Mode::Hard {
                next.clone()
            } else {
                working.clone()
            },
            next_head: next,
            index,
            working,
        });
        work.push(discard::Entry {
            path,
            parent,
            original,
            discarded,
        });
    }
    let config = edit.fingerprint();
    let proof = operation::fingerprint((
        discard::identity(c)?,
        version,
        &base.branch,
        head,
        target,
        mode,
        digest,
        edit.fingerprint(),
        &files,
        &work,
    ));
    inputs.verify(&base.layout, &[])?;
    base.verify(c)?;
    discard::snapshot(c, version)?;
    let plan = Plan {
        mode,
        branch: base.branch,
        before: head.into(),
        after: target.into(),
        files,
        evidence: format!("{proof:016x}"),
    };
    Ok(Job {
        plan,
        tree,
        next_tree,
        digest,
        config,
        work,
    })
}
