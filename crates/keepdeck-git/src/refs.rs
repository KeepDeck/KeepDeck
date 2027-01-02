//! Local snapshots of branches, tracking references and tags. Names remain
//! bytes until a consumer chooses how to display or encode them.

#[cfg(unix)]
pub(crate) mod transaction;

use crate::worktree_base::{BASE_AT_CREATION_REF, BASE_REF, MANAGED_BRANCH_REF};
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
    Ok(Reader::new(repo).list(&[])?.public)
}

#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub struct BranchCreation {
    pub oid: String,
    /// Full local name of the base branch, when its symbolic ref resolves.
    pub branch: Option<Vec<u8>>,
}

#[derive(Default)]
pub(crate) struct Listing {
    pub public: Vec<Reference>,
    managed: Option<(Vec<u8>, String)>,
    pinned: Option<String>,
    base: Option<Vec<u8>>,
}

impl Listing {
    // A sibling branch can have the same tip. Match the complete symbolic
    // destination against the verified local branch before using the pin.
    #[cfg(unix)]
    pub(crate) fn creation(&self, current: &Reference) -> Option<BranchCreation> {
        self.creation_for(&current.name, &current.oid)
    }

    fn creation_for(&self, branch: &[u8], head: &str) -> Option<BranchCreation> {
        let (name, oid) = self.managed.as_ref()?;
        let pinned = self.pinned.as_ref()?;
        if name != branch || oid != head || pinned.len() != oid.len() {
            return None;
        }
        Some(BranchCreation {
            oid: pinned.clone(),
            branch: self.base.clone(),
        })
    }
}

impl BranchCreation {
    /// Recheck only the worktree-private records, including the managed
    /// branch identity even when a sibling branch has the same tip.
    pub fn matches(
        &self,
        repo: &Path,
        branch: &[u8],
        head: &str,
        cancelled: &AtomicBool,
    ) -> Result<bool, GitError> {
        let out = guard::read_with_cancel(
            repo,
            &[
                "for-each-ref",
                "--format=%(refname)%00%(objectname)%00%(symref)%00%(upstream)",
                MANAGED_BRANCH_REF,
                BASE_AT_CREATION_REF,
                BASE_REF,
            ],
            MAX_BYTES,
            Some(cancelled),
        )?;
        let name = [b"refs/heads/".as_slice(), branch].concat();
        Ok(!out.truncated && parse(&out.bytes)?.creation_for(&name, head).as_ref() == Some(self))
    }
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

    #[cfg(unix)]
    pub(crate) fn read(&self) -> Result<Listing, GitError> {
        self.list(&[MANAGED_BRANCH_REF, BASE_AT_CREATION_REF, BASE_REF])
    }

    fn list(&self, private: &[&str]) -> Result<Listing, GitError> {
        let mut args = vec![
            "for-each-ref",
            "--sort=refname",
            "--format=%(refname)%00%(objectname)%00%(symref)%00%(upstream)",
            "refs/heads/",
            "refs/remotes/",
            "refs/tags/",
        ];
        args.extend_from_slice(private);
        let raw = records(self.repo, &args)?;
        let mut listing = parse(&raw)?;
        let refs = &mut listing.public;
        let tags = self.tags.get_or_init(|| {
            let names = refs.iter().filter(|r| r.commit.is_none());
            let mut tags =
                lookup(self.repo, names.clone().map(|r| r.oid.as_str()), None).unwrap_or_default();
            if let Some(dates) = dates(self.repo, names, &tags.missing) {
                tags.dates = dates;
            }
            tags
        });
        for r in refs {
            if r.commit.is_none() {
                r.commit = tags.commits.get(&r.oid).cloned();
                r.tag_date = tags.dates.get(&r.oid).copied();
            }
        }
        Ok(listing)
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
        // A missing peeled commit does not imply a missing annotation.
        // Only query the direct objects whose peeling failed.
        let direct = batch(
            repo,
            &[
                "cat-file",
                "--buffer",
                "--batch-check=%(objectname) %(objecttype)",
            ],
            MAX_BYTES.min(missing.len() * 80),
            None,
            |writer| {
                for oid in missing {
                    writeln!(writer, "{oid}")?;
                }
                Ok(())
            },
        )?;
        let annotations: HashSet<_> = std::str::from_utf8(&direct)
            .ok()?
            .lines()
            .filter_map(|row| row.strip_suffix(" tag"))
            .collect();
        // One full ref name per available object. Git aborts the entire
        // request if any of the named objects is absent.
        let mut seen = HashSet::new();
        let names: Vec<_> = tags
            .filter(|r| !missing.contains(&r.oid) || annotations.contains(r.oid.as_str()))
            .filter(|r| seen.insert(&r.oid))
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

// Apple Git 2.39 lacks for-each-ref --stdin. Keep each argument list
// bounded and share the output budget across all batches.
#[cfg(unix)]
fn named_dates(repo: &Path, format: &str, mut names: &[&[u8]]) -> Option<Vec<u8>> {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;
    let mut raw = Vec::new();
    while !names.is_empty() {
        let mut bytes = 0;
        let count = names
            .iter()
            .take_while(|name| {
                bytes += name.len() + 1 + std::mem::size_of::<usize>();
                bytes <= 128 * 1024
            })
            .count();
        if count == 0 {
            return None;
        }
        let (chunk, rest) = names.split_at(count);
        let args = [OsStr::new("for-each-ref"), OsStr::new(format)]
            .into_iter()
            .chain(chunk.iter().map(|name| OsStr::from_bytes(name)));
        let (git, shown) = guard::command_os(repo, args);
        let output = guard::run(git, shown, MAX_BYTES - raw.len()).ok()?;
        if output.truncated {
            return None;
        }
        raw.extend(output.bytes);
        names = rest;
    }
    Some(raw)
}

#[cfg(not(unix))]
fn named_dates(repo: &Path, format: &str, names: &[&[u8]]) -> Option<Vec<u8>> {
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
        if (name != b"HEAD" && !name.starts_with(b"refs/")) || !is_commit_sha(oid) {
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

/// Check a canonical ref's target and ensure the ref is still direct.
#[cfg(unix)]
pub fn matches_direct(
    repo: &Path,
    name: &[u8],
    oid: &str,
    cancelled: &AtomicBool,
) -> Result<bool, GitError> {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;
    let args = [
        "for-each-ref",
        "--count=1",
        "--format=%(refname)%00%(objectname)%00%(symref)",
        "--",
    ]
    .map(OsStr::new)
    .into_iter()
    .chain([OsStr::from_bytes(name)]);
    let expected = [name, b"\0", oid.as_bytes(), b"\0\n"].concat();
    let (git, shown) = guard::command_os(repo, args);
    let out = cmd::run_interruptible(
        git,
        std::process::Stdio::null(),
        shown,
        Some(expected.len()),
        Some(cmd::GIT_TIMEOUT),
        Some(cancelled),
    )?;
    // The pattern can also match descendant names after the ref is removed.
    Ok(!out.truncated && out.bytes == expected)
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

fn parse(raw: &[u8]) -> Result<Listing, GitError> {
    let mut listing = Listing::default();
    if raw.is_empty() {
        return Ok(listing);
    }
    // Git excludes LF and NUL from reference names. Never split on slash
    // or interpret a branch literally named HEAD as a symbolic reference.
    let raw = raw.strip_suffix(b"\n").ok_or_else(invalid)?;
    for record in raw.split(|b| *b == b'\n') {
        let mut fields = record.split(|b| *b == 0);
        let name = fields.next().ok_or_else(invalid)?;
        let oid = fields
            .next()
            .and_then(|b| std::str::from_utf8(b).ok())
            .filter(|oid| is_commit_sha(oid));
        let symbolic = fields.next();
        let upstream = fields.next();
        // A pattern also matches children. Never expose private rows or
        // let incomplete metadata discard an otherwise valid public list.
        if name.starts_with(b"refs/worktree/") {
            let (Some(oid), Some(target), Some(_), None) = (oid, symbolic, upstream, fields.next())
            else {
                continue;
            };
            if oid.bytes().all(|b| b == b'0') {
                continue;
            }
            if name == BASE_AT_CREATION_REF.as_bytes() && target.is_empty() {
                listing.pinned = Some(oid.to_owned());
            } else if target.starts_with(b"refs/heads/") && target.len() > b"refs/heads/".len() {
                if name == MANAGED_BRANCH_REF.as_bytes() {
                    listing.managed = Some((target.to_vec(), oid.to_owned()));
                } else if name == BASE_REF.as_bytes() {
                    listing.base = Some(target.to_vec());
                }
            }
            continue;
        }
        if !name.starts_with(b"refs/") || fields.next().is_some() {
            return Err(invalid());
        }
        let oid = oid.ok_or_else(invalid)?;
        listing.public.push(Reference {
            name: name.to_vec(),
            oid: oid.to_owned(),
            commit: (!name.starts_with(b"refs/tags/")).then(|| oid.to_owned()),
            tag_date: None,
            symbolic: optional(symbolic.ok_or_else(invalid)?),
            upstream: optional(upstream.ok_or_else(invalid)?),
        });
    }
    Ok(listing)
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
        let refs = parse(&raw).unwrap().public;
        assert_ne!(refs[0].name, refs[1].name);
        assert!(parse(&raw[..raw.len() - 1]).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn creation_requires_the_exact_branch_bytes_and_a_full_direct_oid() {
        let tip = "1".repeat(64);
        let mut rows = Vec::new();
        for byte in [0xfe, 0xff] {
            rows.extend(b"refs/heads/");
            rows.push(byte);
            rows.extend(format!("\0{tip}\0\0\n").bytes());
        }
        rows.extend(format!("{MANAGED_BRANCH_REF}\0{tip}\0refs/heads/").bytes());
        rows.extend(b"\xff\0\n");
        let valid = "2".repeat(64);
        for oid in [
            "broken".to_owned(),
            "2".repeat(40),
            "0".repeat(64),
            valid.clone(),
        ] {
            let mut raw = rows.clone();
            raw.extend(format!("{BASE_AT_CREATION_REF}\0{oid}\0\0\n").bytes());
            let listing = parse(&raw).unwrap();
            assert_eq!(listing.public.len(), 2);
            assert!(listing.creation(&listing.public[0]).is_none());
            let point = listing.creation(&listing.public[1]);
            assert_eq!(point.map(|p| p.oid), (oid == valid).then_some(oid));
        }
    }
}
