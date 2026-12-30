//! Construct the ordinary two- or three-parent Git stash shape from HEAD
//! plus the selected entries. A pathspec on 'stash push' can also capture
//! unrelated staged rows in both trees.
use super::*;
use crate::{commit::Person, index::Edit};

fn commit(
    edit: &Edit<'_>,
    identity: &[u8],
    parents: &[&str],
    message: &str,
) -> Result<String, Error> {
    let mut raw = format!("tree {}\n", edit.tree()?).into_bytes();
    for oid in parents {
        raw.extend(format!("parent {oid}\n").as_bytes());
    }
    raw.extend(b"author ");
    raw.extend(identity);
    raw.extend(b"\ncommitter ");
    raw.extend(identity);
    raw.extend(format!("\n\n{message}\n").as_bytes());
    edit.stash_object(&raw, true)
}

pub(super) fn create(
    c: &Checkout,
    edit: &Edit<'_>,
    head: &str,
    files: &[File],
    message: &str,
    seconds: Option<u64>,
) -> Result<(String, u64), Error> {
    let person = Person::read(c.selected(), "GIT_COMMITTER_IDENT").map_err(|_| Unsupported)?;
    let (now, zone) = person.date.split_once(' ').ok_or(Invalid)?;
    let time = seconds.unwrap_or(now.parse().map_err(|_| Invalid)?);
    let mut identity = person.name;
    identity.extend(b" <");
    identity.extend(person.email);
    identity.extend(format!("> {time} {zone}").as_bytes());
    let mut untracked = None;
    let (other, images): (Vec<_>, Vec<_>) = files
        .iter()
        .filter(|f| f.untracked)
        .map(|f| (f.path.clone(), f.working.clone()))
        .unzip();
    if !other.is_empty() {
        edit.git(&["read-tree", "--empty"], &[], 0)?;
        edit.overlay(&other, &images, head.len())?;
        untracked = Some(commit(edit, &identity, &[], message)?);
    }
    edit.git(&["read-tree", head], &[], 0)?;
    let (tracked, stages): (Vec<_>, Vec<_>) = files
        .iter()
        .filter(|f| !f.untracked)
        .map(|f| (f.path.clone(), f.index.clone()))
        .unzip();
    if !tracked.is_empty() {
        edit.overlay(&tracked, &stages, head.len())?;
    }
    let index = commit(edit, &identity, &[head], message)?;
    if !tracked.is_empty() {
        let working = files
            .iter()
            .filter(|f| !f.untracked)
            .map(|f| f.working.clone())
            .collect::<Vec<_>>();
        edit.overlay(&tracked, &working, head.len())?;
    }
    let mut parents = vec![head, index.as_str()];
    parents.extend(untracked.as_deref());
    Ok((commit(edit, &identity, &parents, message)?, time))
}
