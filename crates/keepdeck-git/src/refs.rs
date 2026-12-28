//! Local snapshots of branches, tracking references and tags. Names remain
//! bytes until a consumer chooses how to display or encode them.

use crate::cmd::run_git_capped_bytes;
use crate::head::is_commit_sha;
use crate::GitError;
use std::path::Path;

#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub struct Reference {
    /// Fully qualified, including refs/heads/, refs/remotes/ or refs/tags/.
    pub name: Vec<u8>,
    /// Direct target. For an annotated tag this identifies the tag object.
    pub oid: String,
    /// Where a symbolic reference such as refs/remotes/origin/HEAD points.
    pub symbolic: Option<Vec<u8>>,
    /// The full tracking name, including when its last known ref is gone.
    pub upstream: Option<Vec<u8>>,
}

const MAX_BYTES: usize = 16 * 1024 * 1024;

fn records(repo: &Path, args: &[&str]) -> Result<Vec<u8>, GitError> {
    let output = run_git_capped_bytes(repo, args, MAX_BYTES)?;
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
    let raw = records(
        repo,
        &[
            "for-each-ref",
            "--sort=refname",
            "--format=%(refname)%00%(objectname)%00%(symref)%00%(upstream)",
            "refs/heads/",
            "refs/remotes/",
            "refs/tags/",
        ],
    )?;
    parse(&raw)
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
            if fields.next().is_some() {
                return Err(invalid());
            }
            Ok(Reference {
                name: name.to_vec(),
                oid: oid.to_owned(),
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
            raw.extend(b"\0\0\n");
        }
        let refs = parse(&raw).unwrap();
        assert_ne!(refs[0].name, refs[1].name);
        assert!(parse(&raw[..raw.len() - 1]).is_err());
    }
}
