use super::{guard, Error, Person};
use crate::head::is_commit_sha;
use std::path::Path;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Amend {
    pub replaced: String,
    pub parents: Vec<String>,
    /// Positive evidence from local remote-tracking refs only. A negative
    /// result cannot establish that the commit has never been published.
    pub published: bool,
}

impl Amend {
    pub(super) fn read(root: &Path, oid: &str) -> Result<(Self, Person), Error> {
        // A log walk can hide parents at a shallow boundary. Preserve the
        // original object's actual ordered parents and exact author date.
        let raw = guard::read(root, &["cat-file", "commit", oid], guard::TEXT_MAX_BYTES)?;
        if raw.truncated {
            return Err(Error::Unsupported);
        }
        let mut lines = raw.bytes.split(|b| *b == b'\n');
        let id = |bytes: &[u8]| {
            std::str::from_utf8(bytes)
                .ok()
                .filter(|s| is_commit_sha(s) && s.len() == oid.len())
                .map(str::to_owned)
                .ok_or(Error::Unsupported)
        };
        id(lines
            .next()
            .and_then(|line| line.strip_prefix(b"tree "))
            .ok_or(Error::Unsupported)?)?;
        let mut parents = Vec::new();
        let author = loop {
            let line = lines.next().ok_or(Error::Unsupported)?;
            if let Some(raw) = line.strip_prefix(b"parent ") {
                let parent = id(raw)?;
                // commit-tree silently drops duplicates.
                if parents.len() == 128 || parents.contains(&parent) {
                    return Err(Error::Unsupported);
                }
                parents.push(parent);
            } else {
                break Person::parse(line.strip_prefix(b"author ").ok_or(Error::Unsupported)?)?;
            }
        };
        if !lines
            .next()
            .is_some_and(|line| line.starts_with(b"committer "))
        {
            return Err(Error::Unsupported);
        }
        check_parents(root, &parents)?;
        let published = contains(root, oid)?;
        Ok((
            Self {
                replaced: oid.into(),
                parents,
                published,
            },
            author,
        ))
    }

    pub(super) fn verify(&self, root: &Path) -> Result<(), Error> {
        check_parents(root, &self.parents)?;
        if contains(root, &self.replaced)? != self.published {
            return Err(Error::Changed);
        }
        Ok(())
    }
}

// An object header can name parents outside a shallow checkout. Check
// all of them locally in one batch before offering or consuming approval.
fn check_parents(root: &Path, parents: &[String]) -> Result<(), Error> {
    let commits = crate::refs::peel(root, parents.iter().map(String::as_str), None)
        .ok_or(Error::Unavailable)?;
    if parents.iter().any(|oid| commits.get(oid) != Some(oid)) {
        return Err(Error::Unsupported);
    }
    Ok(())
}

fn contains(root: &Path, oid: &str) -> Result<bool, Error> {
    let output = guard::read(
        root,
        &[
            "for-each-ref",
            "--count=1",
            "--format=seen",
            &format!("--contains={oid}"),
            "refs/remotes/",
        ],
        5,
    )?;
    match output.bytes.as_slice() {
        b"seen\n" if !output.truncated => Ok(true),
        b"" if !output.truncated => Ok(false),
        _ => Err(Error::Unavailable),
    }
}
