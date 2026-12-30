//! Local snapshots of branches, tracking references and tags. Names remain
//! bytes until a consumer chooses how to display or encode them.

#[cfg(unix)]
pub(crate) mod transaction;

use crate::{cmd, guard, head::is_commit_sha, GitError};
use std::cell::OnceCell;
use std::collections::{HashMap, HashSet};
use std::io::{BufWriter, Seek, Write};
use std::path::Path;
use std::sync::atomic::AtomicBool;

#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub struct Reference {
    /// Fully qualified, including refs/heads/, refs/remotes/ or refs/tags/.
    pub name: Vec<u8>,
    /// Direct target. For an annotated tag this identifies the tag object.
    pub oid: String,
    /// Branch tip, or the locally available commit behind all tag layers.
    pub commit: Option<String>,
    /// Tagger time for an annotated tag, committer time for a lightweight
    /// commit tag. Unix seconds, absent for non-tags and unknown dates.
    pub tag_date: Option<i64>,
    /// Where a symbolic reference such as refs/remotes/origin/HEAD points.
    pub symbolic: Option<Vec<u8>>,
    /// The full tracking name, including when its last known ref is gone.
    pub upstream: Option<Vec<u8>>,
}

const MAX_BYTES: usize = 16 * 1024 * 1024;

fn records(repo: &Path, args: &[&str]) -> Result<Vec<u8>, GitError> {
    let output = guard::read(repo, args, MAX_BYTES)?;
    if output.truncated {
        return Err(GitError::InvalidInput(
            "reference list exceeds the byte limit".into(),
        ));
    }
    Ok(output.bytes)
}

/// Snapshot the names, identities and links together. One incomplete result
/// would make the missing refs look deleted, so never return a partial list.
pub fn read(repo: &Path) -> Result<Vec<Reference>, GitError> {
    Reader::new(repo).read()
}

/// One snapshot reads the names and direct targets twice. Reuse only the
/// immutable object lookup by OID, never names or results across refreshes.
pub(crate) struct Reader<'a> {
    repo: &'a Path,
    commits: OnceCell<HashMap<String, String>>,
}

impl<'a> Reader<'a> {
    pub(crate) fn new(repo: &'a Path) -> Self {
        Self {
            repo,
            commits: OnceCell::new(),
        }
    }

    pub(crate) fn read(&self) -> Result<Vec<Reference>, GitError> {
        let list = |date: &str| {
            records(
                self.repo,
                &[
                    "for-each-ref",
                    "--sort=refname",
                    &format!(
                        "--format=%(refname)%00%(objectname)%00%(symref)%00%(upstream)%00{date}"
                    ),
                    "refs/heads/",
                    "refs/remotes/",
                    "refs/tags/",
                ],
            )
        };
        // A missing direct object can abort the entire listing when Git
        // reads creator dates. Retry without reading objects, never use a prefix.
        let raw = match list("%(creatordate:unix)") {
            Err(GitError::Command {
                status: Some(128), ..
            }) => list("")?,
            result => result?,
        };
        let mut refs = parse(&raw)?;
        let commits = self.commits.get_or_init(|| {
            let tags = refs
                .iter()
                .filter(|r| r.commit.is_none())
                .map(|r| r.oid.as_str());
            peel(self.repo, tags, None).unwrap_or_default()
        });
        for r in &mut refs {
            if r.commit.is_none() {
                r.commit = commits.get(&r.oid).cloned();
            }
        }
        Ok(refs)
    }
}

// Keep direct references even when peeling fails.
pub(crate) fn peel<'a>(
    repo: &Path,
    oids: impl Iterator<Item = &'a str>,
    cancelled: Option<&AtomicBool>,
) -> Option<HashMap<String, String>> {
    let mut seen = HashSet::new();
    let unique: Vec<_> = oids.filter(|oid| seen.insert(*oid)).collect();
    if unique.is_empty() {
        return Some(HashMap::new());
    }
    // Both requests and replies use full hex OIDs, never revision or ref names.
    let mut input = tempfile::tempfile().ok()?;
    {
        let mut writer = BufWriter::new(&mut input);
        for oid in &unique {
            writeln!(writer, "{oid}^{{}}").ok()?;
        }
        writer.flush().ok()?;
    }
    input.rewind().ok()?;
    let (git, shown) = guard::command(
        repo,
        &[
            "cat-file",
            "--buffer",
            "--batch-check=%(objectname) %(objecttype)",
        ],
    );
    let output = cmd::run_interruptible(
        git,
        input.into(),
        shown,
        Some(MAX_BYTES.min(unique.len() * 80)),
        Some(cmd::GIT_TIMEOUT),
        cancelled,
    )
    .ok()?;
    if output.truncated {
        return None;
    }
    let mut rows = std::str::from_utf8(output.bytes.strip_suffix(b"\n")?)
        .ok()?
        .split('\n');
    let mut commits = HashMap::new();
    for oid in unique {
        let row = rows.next()?;
        if let Some(target) = row.strip_suffix(" commit") {
            if target.len() == oid.len()
                && is_commit_sha(target)
                && !target.bytes().all(|b| b == b'0')
            {
                commits.insert(oid.to_owned(), target.to_owned());
            }
        }
    }
    rows.next().is_none().then_some(commits)
}

/// The picker sends these strings back as revisions, just like a typed
/// base. Let Git retain enough of the namespace to disambiguate a tag.
pub(crate) fn branches(repo: &Path, count: usize) -> Result<Vec<String>, GitError> {
    if count == 0 {
        return Ok(Vec::new());
    }
    let bytes = records(
        repo,
        &[
            "-c",
            "core.warnAmbiguousRefs=true",
            "for-each-ref",
            "--sort=refname",
            "--format=%(refname:short)",
            &format!("--count={count}"),
            "refs/heads/",
        ],
    )?;
    let names = String::from_utf8(bytes)
        .map_err(|_| GitError::InvalidInput("invalid UTF-8 in branch name".into()))?;
    Ok(names.lines().map(str::to_owned).collect())
}

fn invalid() -> GitError {
    GitError::InvalidInput("malformed Git reference record".into())
}

fn optional(bytes: &[u8]) -> Option<Vec<u8>> {
    (!bytes.is_empty()).then(|| bytes.to_vec())
}

fn parse(raw: &[u8]) -> Result<Vec<Reference>, GitError> {
    if raw.is_empty() {
        return Ok(Vec::new());
    }
    // Git excludes LF and NUL from reference names. Never split on slash
    // or interpret a branch literally named HEAD as a symbolic reference.
    raw.strip_suffix(b"\n")
        .ok_or_else(invalid)?
        .split(|b| *b == b'\n')
        .map(|record| {
            let mut fields = record.split(|b| *b == 0);
            let name = fields
                .next()
                .filter(|name| name.starts_with(b"refs/"))
                .ok_or_else(invalid)?;
            let oid = fields
                .next()
                .and_then(|b| std::str::from_utf8(b).ok())
                .filter(|oid| is_commit_sha(oid))
                .ok_or_else(invalid)?;
            let symbolic = fields.next().ok_or_else(invalid)?;
            let upstream = fields.next().ok_or_else(invalid)?;
            let date = fields.next().ok_or_else(invalid)?;
            let tag = name.starts_with(b"refs/tags/");
            if fields.next().is_some() {
                return Err(invalid());
            }
            Ok(Reference {
                name: name.to_vec(),
                oid: oid.to_owned(),
                commit: (!tag).then(|| oid.to_owned()),
                tag_date: if tag {
                    std::str::from_utf8(date).ok().and_then(|s| s.parse().ok())
                } else {
                    None
                },
                symbolic: optional(symbolic),
                upstream: optional(upstream),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_distinct_non_utf8_names_cannot_collapse_to_one_label() {
        let mut raw = vec![];
        for byte in [0xfe, 0xff] {
            raw.extend(b"refs/heads/feature/");
            raw.push(byte);
            raw.push(0);
            raw.extend([b'1'; 64]);
            raw.extend(b"\0\0\0\n");
        }
        let refs = parse(&raw).unwrap();
        assert_ne!(refs[0].name, refs[1].name);
        assert!(parse(&raw[..raw.len() - 1]).is_err());
    }
}
