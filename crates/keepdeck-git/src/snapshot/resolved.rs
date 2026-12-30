//! Resolve-undo survives a completed operation. Only report an entry when
//! its original stages match the trees involved in this specific step.
use crate::{
    compare::{self, Side},
    guard,
    head::is_commit_sha,
    operation::Operation,
    status::{RepoStatus, StatusKind},
};
use std::collections::{BTreeMap, HashMap};
use std::path::Path;

type Stages<'a> = [Option<&'a [u8]>; 3];

fn undo(bytes: &[u8]) -> Option<BTreeMap<&[u8], Stages<'_>>> {
    let mut paths = BTreeMap::<_, Stages>::new();
    if bytes.is_empty() {
        return Some(paths);
    }
    for row in bytes.strip_suffix(&[0])?.split(|b| *b == 0) {
        let tab = row.iter().position(|b| *b == b'\t')?;
        let path = &row[tab + 1..];
        // Keep "mode oid" as bytes until an exact tree match is available.
        let (stage, fields) = row[..tab].split_last()?;
        if !matches!(stage, b'1'..=b'3') {
            return None;
        }
        let slots = paths.entry(path).or_default();
        if slots[usize::from(stage - b'1')]
            .replace(fields.strip_suffix(b" ")?)
            .is_some()
        {
            return None;
        }
        if paths.len() > compare::MAX_CHANGES {
            return None;
        }
    }
    Some(paths)
}

fn matches_stage(raw: Option<&[u8]>, side: Option<&Side>) -> bool {
    match (raw, side) {
        (None, None) => true,
        (Some(fields), Some(entry)) => {
            fields == format!("{:06o} {}", entry.mode, entry.oid).as_bytes()
        }
        _ => false,
    }
}

pub(super) fn read(dir: &Path, operation: &Operation, status: &RepoStatus) -> Option<Vec<Vec<u8>>> {
    let ours = status.oid.as_deref()?;
    let other = match operation {
        Operation::Merge { heads } if heads.len() == 1 => &heads[0],
        Operation::Rebase {
            head: Some(head), ..
        }
        | Operation::CherryPick {
            head: Some(head), ..
        }
        | Operation::Revert {
            head: Some(head), ..
        } => head,
        _ => return None,
    };
    let output = guard::read(
        dir,
        &["ls-files", "--resolve-undo", "-z"],
        compare::MAX_BYTES,
    )
    .ok()?;
    if output.truncated {
        return None;
    }
    let mut paths = undo(&output.bytes)?;
    for item in &status.entries {
        if matches!(item.kind, StatusKind::Unmerged(_)) {
            paths.remove(item.path.as_ref());
        }
    }
    if paths.is_empty() {
        return None;
    }

    // A merge compares their tip to the common base. A replay compares the
    // stopped commit to its parent, never to the rebase's destination.
    let base = if matches!(operation, Operation::Merge { .. }) {
        let out = guard::read(dir, &["merge-base", "--all", "--", ours, other], 65).ok()?;
        let id = std::str::from_utf8(out.bytes.strip_suffix(b"\n")?).ok()?;
        if out.truncated || id.len() != ours.len() || !is_commit_sha(id) {
            return None;
        }
        Some(id.to_owned())
    } else {
        None
    };
    // A revert swaps the base and incoming stages. Two raw diffs establish
    // all three sides without opening blobs or spawning Git once per file.
    let (parent, tip) = if matches!(operation, Operation::Revert { .. }) {
        (2, 0)
    } else {
        (0, 2)
    };
    // A merge commit can be replayed against a selected parent. Git's
    // resolve-undo records the exact preimage but not its parent number.
    let parents = if matches!(
        operation,
        Operation::CherryPick {
            sequenced: false,
            ..
        } | Operation::Revert {
            sequenced: false,
            ..
        }
    ) {
        crate::operation::plan::parents(dir, other).ok()?
    } else {
        Vec::new()
    };
    if parents.len() > 16 {
        return None;
    }
    let bases = if parents.is_empty() {
        vec![base.as_deref()]
    } else {
        parents.iter().map(|p| Some(p.as_str())).collect()
    };
    for (from, slot) in [(vec![Some(ours)], 1), (bases, parent)] {
        let mut matched = std::collections::BTreeSet::new();
        for from in from {
            let changes = compare::paths(dir, from, other).ok()?;
            let mut sides = HashMap::new();
            for change in &changes {
                let path = &change.before.as_ref().or(change.after.as_ref())?.path;
                sides.insert(path.as_slice(), change);
            }
            for (name, stages) in &paths {
                if sides.get(name).is_some_and(|change| {
                    matches_stage(stages[slot], change.before.as_ref())
                        && matches_stage(stages[tip], change.after.as_ref())
                }) {
                    matched.insert(*name);
                }
            }
        }
        paths.retain(|name, _| matched.contains(name));
        if paths.is_empty() {
            return None;
        }
    }
    Some(paths.into_keys().map(<[u8]>::to_vec).collect())
}
