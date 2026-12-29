//! Accept the original or the installed value independently on each axis.
//! Any third value belongs to a later editor, even after an interrupted run.
use super::{saved::Saved, *};
use crate::trusted::Scratch;
use std::path::Path;

pub fn preview_restore(c: &Checkout, version: &str, path: &Path) -> Result<Plan, Error> {
    Ok(prepare(c, version, path)?.job.plan)
}

pub(super) struct Restore {
    pub job: Job,
    pub store: Scratch,
    pub hash: String,
    pub checksum: [u8; 32],
    pub raw: Vec<u8>,
}

pub(super) fn prepare(c: &Checkout, version: &str, path: &Path) -> Result<Restore, Error> {
    let base = Base::read(c)?;
    context(c, &base)?;
    let head = base.oid.as_deref().ok_or(Unsupported)?;
    let mut inputs = Inputs::index_only(&base.layout)?;
    let digest = inputs.index_digest()?.ok_or(Changed)?;
    let mut edit = Edit::new(&base, &mut inputs, false)?;
    // As in build(), reject a split index before status reads it.
    let tree = edit.tree()?;
    discard::snapshot(c, version)?;
    let saved = Saved::load(c, path)?;
    let point = &saved.point;
    if base.branch != point.branch || head != point.before && head != point.after {
        return Err(Changed);
    }
    if tree != saved.tree && tree != saved.next_tree {
        return Err(Changed);
    }
    let paths = saved
        .work
        .iter()
        .map(|e| e.path.clone())
        .collect::<Vec<_>>();
    let index = inspect(&mut edit, &paths, &tree)?;
    let (store, hash) = saved.verify()?;
    edit.include(&store)?;
    let from = stages(&edit, &paths, head)?;
    let to = stages(&edit, &paths, &point.before)?;
    let restored = stages(&edit, &paths, &saved.tree)?;
    let root = open_dir(c.selected())?;
    let mut remaining = WORK_BYTES;
    let mut files = Vec::new();
    let mut work = Vec::new();
    for ((((e, index), current), next_head), next_index) in saved
        .work
        .into_iter()
        .zip(index)
        .zip(from)
        .zip(to)
        .zip(restored)
    {
        let (parent, live) = read_work(&root, &e.path, point.mode, &mut remaining)?;
        if parent != e.parent
            || live != e.original && (point.mode != Mode::Hard || live != e.discarded)
        {
            return Err(Changed);
        }
        let working = discard::working_stage(&edit, live.as_ref())?;
        let next_working = discard::working_stage(&edit, e.original.as_ref())?;
        files.push(File {
            path: e.path.clone(),
            head: current,
            index,
            working,
            next_head,
            next_index,
            next_working,
        });
        work.push(discard::Entry {
            path: e.path,
            parent: e.parent,
            original: live,
            discarded: e.original,
        });
    }
    let config = edit.fingerprint();
    let proof =
        operation::fingerprint((version, head, digest, config, saved.digest, &files, &work));
    inputs.verify(&base.layout, &[])?;
    base.verify(c)?;
    discard::snapshot(c, version)?;
    let plan = Plan {
        mode: point.mode,
        branch: base.branch,
        before: head.into(),
        after: point.before.clone(),
        files,
        evidence: format!("{proof:016x}"),
    };
    Ok(Restore {
        job: Job {
            plan,
            tree,
            next_tree: saved.tree,
            work,
            digest,
            config,
        },
        store,
        hash,
        checksum: saved.digest,
        raw: saved.raw,
    })
}
