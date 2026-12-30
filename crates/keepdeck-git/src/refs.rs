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
    tags: OnceCell<Tags>,
}

impl<'a> Reader<'a> {
    pub(crate) fn new(repo: &'a Path) -> Self {
        Self {
            repo,
            tags: OnceCell::new(),
        }
    }

    pub(crate) fn read(&self) -> Result<Vec<Reference>, GitError> {
        let raw = records(
            self.repo,
            &[
                "for-each-ref",
                "--sort=refname",
                "--format=%(refname)%00%(objectname)%00%(symref)%00%(upstream)",
                "refs/heads/",
                "refs/remotes/",
                "refs/tags/",
            ],
        )?;
        let mut refs = parse(&raw)?;
        let tags = self.tags.get_or_init(|| {
            let names = refs.iter().filter(|r| r.commit.is_none());
            let mut tags =
                lookup(self.repo, names.clone().map(|r| r.oid.as_str()), None).unwrap_or_default();
            if let Some(dates) = dates(self.repo, names, &tags.missing) {
                tags.dates = dates;
            }
            tags
        });
        for r in &mut refs {
            if r.commit.is_none() {
                r.commit = tags.commits.get(&r.oid).cloned();
                r.tag_date = tags.dates.get(&r.oid).copied();
            }
        }
        Ok(refs)
    }
}

#[derive(Default)]
struct Tags {
    commits: HashMap<String, String>,
    dates: HashMap<String, i64>,
    missing: HashSet<String>,
}

// Creator dates require reading objects. Keep that work off branches and
// out of the second observation. Join by direct OID even if a ref moved.
fn dates<'a>(
    repo: &Path,
    mut tags: impl Iterator<Item = &'a Reference>,
    missing: &HashSet<String>,
) -> Option<HashMap<String, i64>> {
    let format = "--format=%(objectname) %(creatordate:unix)";
    let raw = if missing.is_empty() {
        tags.next()?;
        records(repo, &["for-each-ref", format, "refs/tags/"]).ok()?
    } else {
        // Git aborts on a missing object. Feed only known names, as literal
        // full ref names cannot contain Git's wildcard characters.
        let names: Vec<_> = tags
            .filter(|r| !missing.contains(&r.oid))
            .map(|r| r.name.as_slice())
            .collect();
        if names.is_empty() {
            return None;
        }
        named_dates(repo, format, &names)?
    };
    Some(
        std::str::from_utf8(&raw)
            .ok()?
            .lines()
            .filter_map(|line| {
                let (oid, stamp) = line.split_once(' ')?;
                Some((oid.to_owned(), stamp.parse().ok()?))
            })
            .collect(),
    )
}

fn named_dates(repo: &Path, format: &str, names: &[&[u8]]) -> Option<Vec<u8>> {
    // Apple Git 2.39 lacks for-each-ref --stdin. Use plain arguments
    // when they fit comfortably below the platform's exec limit.
    #[cfg(unix)]
    {
        use std::ffi::OsStr;
        use std::os::unix::ffi::OsStrExt;
        if names.iter().map(|name| name.len() + 1).sum::<usize>() <= 128 * 1024 {
            let args = [OsStr::new("for-each-ref"), OsStr::new(format)]
                .into_iter()
                .chain(names.iter().map(|name| OsStr::from_bytes(name)));
            let (git, shown) = guard::command_os(repo, args);
            let output = guard::run(git, shown, MAX_BYTES).ok()?;
            return (!output.truncated).then_some(output.bytes);
        }
    }
    batch(
        repo,
        &["for-each-ref", format, "--stdin"],
        MAX_BYTES,
        None,
        |writer| {
            for name in names {
                writer.write_all(name)?;
                writer.write_all(b"\n")?;
            }
            Ok(())
        },
    )
}

// Asking for objecttype in for-each-ref can fail the entire listing on
// a missing object. Keep direct references even when peeling fails.
pub(crate) fn peel<'a>(
    repo: &Path,
    oids: impl Iterator<Item = &'a str>,
    cancelled: Option<&AtomicBool>,
) -> Option<HashMap<String, String>> {
    lookup(repo, oids, cancelled).map(|tags| tags.commits)
}

fn lookup<'a>(
    repo: &Path,
    oids: impl Iterator<Item = &'a str>,
    cancelled: Option<&AtomicBool>,
) -> Option<Tags> {
    let mut seen = HashSet::new();
    let unique: Vec<_> = oids.filter(|oid| seen.insert(*oid)).collect();
    if unique.is_empty() {
        return Some(Tags::default());
    }
    // Both requests and replies use full hex OIDs, never revision or ref names.
    let raw = batch(
        repo,
        &[
            "cat-file",
            "--buffer",
            "--batch-check=%(objectname) %(objecttype)",
        ],
        MAX_BYTES.min(unique.len() * 80),
        cancelled,
        |writer| {
            for oid in &unique {
                writeln!(writer, "{oid}^{{}}")?;
            }
            Ok(())
        },
    )?;
    let mut rows = std::str::from_utf8(raw.strip_suffix(b"\n")?)
        .ok()?
        .split('\n');
    let mut tags = Tags::default();
    for oid in unique {
        let row = rows.next()?;
        if let Some(target) = row.strip_suffix(" commit") {
            if target.len() == oid.len()
                && is_commit_sha(target)
                && !target.bytes().all(|b| b == b'0')
            {
                tags.commits.insert(oid.to_owned(), target.to_owned());
            }
        } else if row.ends_with(" missing") {
            tags.missing.insert(oid.to_owned());
        }
    }
    rows.next().is_none().then_some(tags)
}

fn batch(
    repo: &Path,
    args: &[&str],
    limit: usize,
    cancelled: Option<&AtomicBool>,
    write: impl FnOnce(&mut dyn Write) -> std::io::Result<()>,
) -> Option<Vec<u8>> {
    let mut input = tempfile::tempfile().ok()?;
    {
        let mut writer = BufWriter::new(&mut input);
        write(&mut writer).ok()?;
        writer.flush().ok()?;
    }
    input.rewind().ok()?;
    let (git, shown) = guard::command(repo, args);
    let output = cmd::run_interruptible(
        git,
        input.into(),
        shown,
        Some(limit),
        Some(cmd::GIT_TIMEOUT),
        cancelled,
    )
    .ok()?;
    (!output.truncated).then_some(output.bytes)
}

/// Compare direct targets by exact, fully qualified names, without listing
/// the namespace or interpreting a name as a revision.
#[cfg(unix)]
pub fn matches<'a>(
    repo: &Path,
    refs: impl IntoIterator<Item = (&'a [u8], &'a str)>,
    cancelled: &AtomicBool,
) -> Result<bool, GitError> {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;
    let mut args = vec!["show-ref", "--verify", "--hash", "--"]
        .into_iter()
        .map(OsStr::new)
        .collect::<Vec<_>>();
    let mut expected = Vec::new();
    for (name, oid) in refs {
        if !name.starts_with(b"refs/") || !is_commit_sha(oid) {
            return Ok(false);
        }
        args.push(OsStr::from_bytes(name));
        expected.extend_from_slice(oid.as_bytes());
        expected.push(b'\n');
    }
    if expected.is_empty() {
        return Ok(false);
    }
    let (git, shown) = guard::command_os(repo, args);
    let result = cmd::run_interruptible(
        git,
        std::process::Stdio::null(),
        shown,
        Some(expected.len()),
        Some(cmd::GIT_TIMEOUT),
        Some(cancelled),
    );
    match result {
        Ok(output) => Ok(!output.truncated && output.bytes == expected),
        Err(GitError::Command { .. }) => Ok(false),
        Err(error) => Err(error),
    }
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
                commit: (!name.starts_with(b"refs/tags/")).then(|| oid.to_owned()),
                tag_date: None,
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
