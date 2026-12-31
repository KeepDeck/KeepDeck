#[cfg(unix)]
use keepdeck_fs::beneath::{open_dir, stat_beneath, Kind, Stat};
use std::path::Path;
use std::str;

use crate::cmd::{probe_paths, CappedBytes};
use crate::guard;
use crate::head::is_commit_sha;
use crate::GitError;

// Many short untracked names can cost much more to index than to read.
const MAX_BYTES: usize = 16 * 1024 * 1024;
pub(crate) const MAX_ENTRIES: usize = 100_000;

/// Git reports an absent stage as mode zero and a full-width zero OID.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Stage {
    pub mode: u32,
    pub oid: Box<str>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Tracked {
    pub sub: [u8; 4],
    pub head: Stage,
    pub index: Stage,
    pub worktree_mode: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Conflict {
    pub sub: [u8; 4],
    pub base: Stage,
    pub ours: Stage,
    pub theirs: Stage,
    pub worktree_mode: u32,
}

/// Keep tracked metadata out of the allocation for each untracked file.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum StatusKind {
    Untracked,
    Ordinary(Box<Tracked>),
    RenameOrCopy {
        tracked: Box<Tracked>,
        code: char,
        score: u8,
    },
    Unmerged(Box<Conflict>),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct StatusEntry {
    /// Both names are relative to the selected directory, in Git's encoding.
    pub path: Box<[u8]>,
    pub orig_path: Option<Box<[u8]>>,
    /// The porcelain X and Y codes. Untracked files have no XY pair.
    pub staged: char,
    pub unstaged: char,
    pub kind: StatusKind,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RepoStatus {
    pub branch: Option<Box<[u8]>>,
    pub detached: bool,
    /// Absent on an unborn branch.
    pub oid: Option<String>,
    /// An upstream name can outlive the ref needed to compute divergence.
    pub upstream: Option<Box<[u8]>>,
    pub ahead: Option<u32>,
    pub behind: Option<u32>,
    /// The selection contains a gitlink or we could not rule one out.
    /// Its commit is visible, but status never checks nested working files.
    pub submodules_unchecked: bool,
    pub entries: Vec<StatusEntry>,
}

fn invalid() -> GitError {
    GitError::InvalidInput("invalid Git status output".into())
}

/// Read without refreshing the index or taking index.lock. A truncated
/// listing must never make the missing paths appear clean.
pub fn status(path: &Path) -> Result<RepoStatus, GitError> {
    #[cfg(not(unix))]
    {
        let unchecked = submodules_unchecked(path, &|_| {});
        let (git, args) = guard::guarded_command(path, STATUS)?;
        let output = guard::run(git, args, MAX_BYTES).map_err(|_| invalid())?;
        return read_inner(path, None, unchecked, &output);
    }

    #[cfg(unix)]
    crate::checkout::Checkout::read_once(path, |selected, layout| {
        let private = open_dir(&layout.private).map_err(|_| invalid())?;
        let before = index_stamp(&private).map_err(|_| invalid())?;
        let (result, _) = read(selected, layout, None)?;
        if index_stamp(&private).map_err(|_| invalid())? != before {
            return Err(GitError::InvalidInput("index changed during status".into()));
        }
        Ok(result)
    })
}

/// An unborn checkout may have no index. A link cannot stand in for its
/// target's identity, and an unreadable stamp cannot prove stability.
#[cfg(unix)]
pub(crate) fn index_stamp(private: &std::fs::File) -> std::io::Result<Option<Stat>> {
    match stat_beneath(private, Path::new("index")) {
        Ok(stat) if stat.kind == Kind::File => Ok(Some(stat)),
        Ok(_) => Err(std::io::ErrorKind::InvalidData.into()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

/// Only a complete listing of ordinary modes establishes that the selection
/// has no gitlinks. Older Git may lack --format. Never retry with recursion.
fn submodules_unchecked(path: &Path, configure: &impl Fn(&mut std::process::Command)) -> bool {
    let list = |format| {
        let (mut git, args) = guard::command(
            path,
            &["-c", "submodule.recurse=false", "ls-files", format, "-z", "--", "."],
        );
        configure(&mut git);
        guard::run(git, args, MAX_BYTES)
    };
    match list("--format=%(objectmode)") {
        Ok(output) => unchecked_modes(&output),
        // Git older than --format exits with usage. The same byte cap
        // applies to the wider listing, including every conflict stage.
        Err(GitError::Command {
            status: Some(129), ..
        }) => match list("--stage") {
            Ok(output) => unchecked_stages(&output),
            Err(_) => true,
        },
        Err(_) => true,
    }
}

fn unchecked_stages(output: &CappedBytes) -> bool {
    if output.truncated || output.bytes.is_empty() {
        return output.truncated;
    }
    let Some(bytes) = output.bytes.strip_suffix(&[0]) else {
        return true;
    };
    let mut width = None;
    bytes.split(|b| *b == 0).any(|mut record| {
        !matches!(mode(&mut record), Some(0o100644 | 0o100755 | 0o120000))
            || field(&mut record)
                .and_then(|oid| object_id(oid, &mut width))
                .is_none()
            || !matches!(record, [b'0'..=b'3', b'\t', _, ..])
    })
}

fn unchecked_modes(output: &CappedBytes) -> bool {
    output.truncated
        || output
            .bytes
            .chunks(7)
            .any(|mode| !matches!(mode, b"100644\0" | b"100755\0" | b"120000\0"))
}

// Porcelain paths are relative to the checkout root even for a pathspec.
// Ask Git for the exact prefix if it might precompose Unicode on macOS.
fn prefix(path: &Path, root: Option<&Path>, output: &CappedBytes) -> Result<Vec<u8>, GitError> {
    if Some(path) == root
        || output
            .bytes
            .split(|b| *b == 0)
            .all(|r| r.is_empty() || r.starts_with(b"# "))
    {
        return Ok(Vec::new());
    }
    if let Some(root) = root {
        let relative = path.strip_prefix(root).map_err(|_| invalid())?;
        let bytes = relative.as_os_str().as_encoded_bytes();
        if bytes.is_ascii() {
            return Ok([bytes, b"/"].concat());
        }
    }
    let mut prefix = probe_paths(path, &["--show-prefix"], None)?;
    if prefix.pop() != Some(b'\n') {
        return Err(invalid());
    }
    Ok(prefix)
}

#[cfg(unix)]
pub(crate) fn read(
    path: &Path,
    layout: &crate::layout::Layout,
    cached_modes: Option<bool>,
) -> Result<(RepoStatus, [u8; 32]), GitError> {
    let config = guard::Frozen::capture(path, layout)?;
    let configure = |git: &mut std::process::Command| config.configure(git, layout);
    let unchecked = cached_modes.unwrap_or_else(|| submodules_unchecked(path, &configure));
    let links = unchecked
        .then(|| crate::submodule::StatusLinks::inspect(path, &layout.private))
        .transpose()
        .map_err(|_| invalid())?;
    let command = || {
        let (mut git, args) = guard::command(path, STATUS);
        configure(&mut git);
        if let Some(links) = &links {
            links.restrict(&mut git);
        }
        (git, args)
    };
    let (git, args) = command();
    let output = match guard::run(git, args, MAX_BYTES) {
        Ok(output) => output,
        Err(GitError::Command { status: Some(128), .. })
            if config.needs_clean(path, layout, command, MAX_BYTES) =>
        {
            config.verify()?;
            return Err(GitError::ExternalFilter);
        }
        Err(_) => return Err(invalid()),
    };
    let mut result = read_inner(path, Some(&layout.root), unchecked, &output)?;
    if let Some(links) = links {
        links.finish(path, &layout.private, &mut result).map_err(|_| invalid())?;
    }
    config.verify()?;
    Ok((result, config.fingerprint))
}

const STATUS: &[&str] = &[
    "status",
    "--ignore-submodules=dirty",
    "--porcelain=v2",
    "--branch",
    "-z",
    "--untracked-files=all",
    "--find-renames=50%",
    "--ahead-behind",
    "--no-show-stash",
    "--",
    ".",
];

fn read_inner(
    path: &Path,
    root: Option<&Path>,
    unchecked: bool,
    output: &CappedBytes,
) -> Result<RepoStatus, GitError> {
    let mut result = parse_status(output, &prefix(path, root, output)?)?;
    result.submodules_unchecked = unchecked;
    // A real branch can also be named "(detached)".
    if result.branch.as_deref() == Some(b"(detached)") {
        let branch = crate::repo::current_branch_bytes(path)?;
        if branch.is_some() && branch != result.branch || branch.is_none() && result.oid.is_none() {
            return Err(invalid());
        }
        result.detached = branch.is_none();
        result.branch = branch;
    }
    Ok(result)
}

fn parse_status(output: &CappedBytes, prefix: &[u8]) -> Result<RepoStatus, GitError> {
    if output.truncated {
        return Err(GitError::InvalidInput(
            "Git status exceeds the byte limit".into(),
        ));
    }
    if !prefix.is_empty() && !prefix.ends_with(b"/") {
        return Err(invalid());
    }
    let bytes = output.bytes.strip_suffix(&[0]).ok_or_else(invalid)?;
    let mut records = bytes.split(|b| *b == 0).peekable();
    let mut width = None;
    let oid = match records
        .next()
        .and_then(|r| r.strip_prefix(b"# branch.oid "))
    {
        Some(b"(initial)") => None,
        Some(raw) => Some(object_id(raw, &mut width).ok_or_else(invalid)?.to_owned()),
        None => return Err(invalid()),
    };
    let branch = records
        .next()
        .and_then(|r| r.strip_prefix(b"# branch.head "))
        .and_then(reference)
        .ok_or_else(invalid)?;
    let mut result = RepoStatus {
        branch: Some(branch),
        detached: false,
        oid,
        upstream: None,
        ahead: None,
        behind: None,
        submodules_unchecked: true,
        entries: Vec::new(),
    };
    if let Some(name) = records
        .peek()
        .and_then(|r| r.strip_prefix(b"# branch.upstream "))
    {
        result.upstream = Some(reference(name).ok_or_else(invalid)?);
        records.next();
        if let Some(mut counts) = records
            .peek()
            .and_then(|r| r.strip_prefix(b"# branch.ab +"))
        {
            let ahead = field(&mut counts).and_then(number).ok_or_else(invalid)?;
            let behind = counts
                .strip_prefix(b"-")
                .and_then(number)
                .ok_or_else(invalid)?;
            result.ahead = Some(ahead);
            result.behind = Some(behind);
            records.next();
        }
    }
    while let Some(record) = records.next() {
        if result.entries.len() == MAX_ENTRIES {
            return Err(GitError::InvalidInput(
                "Git status exceeds the entry limit".into(),
            ));
        }
        let mut entry = parse_entry(record, prefix, &mut width).ok_or_else(invalid)?;
        if matches!(entry.kind, StatusKind::RenameOrCopy { .. }) {
            // The old name occupies its own NUL record, even if it looks like a header.
            entry.orig_path = Some(
                records
                    .next()
                    .and_then(|p| relative(p, prefix, false))
                    .ok_or_else(invalid)?,
            );
        }
        result.entries.push(entry);
    }
    Ok(result)
}

fn reference(raw: &[u8]) -> Option<Box<[u8]>> {
    if raw.is_empty() || raw.iter().any(|b| b.is_ascii_control() || *b == b' ') {
        return None;
    }
    Some(raw.into())
}

fn relative(raw: &[u8], prefix: &[u8], untracked: bool) -> Option<Box<[u8]>> {
    let path = raw.strip_prefix(prefix)?;
    // Even --untracked-files=all leaves a nested repository as dir/.
    let name = if untracked {
        path.strip_suffix(b"/").unwrap_or(path)
    } else {
        path
    };
    if name
        .split(|b| *b == b'/')
        .any(|part| matches!(part, b"" | b"." | b".."))
    {
        return None;
    }
    Some(path.into())
}

fn number(bytes: &[u8]) -> Option<u32> {
    if !bytes.iter().all(u8::is_ascii_digit) {
        return None;
    }
    str::from_utf8(bytes).ok()?.parse().ok()
}

fn object_id<'a>(raw: &'a [u8], width: &mut Option<usize>) -> Option<&'a str> {
    let oid = str::from_utf8(raw).ok()?;
    (is_commit_sha(oid) && *width.get_or_insert(oid.len()) == oid.len()).then_some(oid)
}

// Consume exactly one field. The remaining name may start with spaces.
fn field<'a>(rest: &mut &'a [u8]) -> Option<&'a [u8]> {
    let end = rest.iter().position(|b| *b == b' ')?;
    let value = &rest[..end];
    *rest = &rest[end + 1..];
    Some(value)
}

fn mode(rest: &mut &[u8]) -> Option<u32> {
    let raw = field(rest)?;
    match raw {
        b"000000" | b"040000" | b"100644" | b"100755" | b"120000" | b"160000" => {
            u32::from_str_radix(str::from_utf8(raw).ok()?, 8).ok()
        }
        _ => None,
    }
}

fn stage(rest: &mut &[u8], mode: u32, width: &mut Option<usize>) -> Option<Stage> {
    let oid = object_id(field(rest)?, width)?;
    Some(Stage {
        mode,
        oid: oid.into(),
    })
}

fn parse_entry(mut rest: &[u8], prefix: &[u8], width: &mut Option<usize>) -> Option<StatusEntry> {
    let tag = field(&mut rest)?;
    if tag == b"?" {
        return Some(StatusEntry {
            path: relative(rest, prefix, true)?,
            orig_path: None,
            staged: '.',
            unstaged: '.',
            kind: StatusKind::Untracked,
        });
    }
    let xy = field(&mut rest)?;
    let &[x, y] = xy else { return None };
    let sub = match field(&mut rest)? {
        raw @ (b"N..." | [b'S', b'.' | b'C', b'.' | b'M', b'.' | b'U']) => raw.try_into().ok()?,
        _ => return None,
    };
    let first = mode(&mut rest)?;
    let second = mode(&mut rest)?;
    let third = mode(&mut rest)?;
    let kind = match tag {
        b"u" if matches!(xy, b"DD" | b"AU" | b"UD" | b"UA" | b"DU" | b"AA" | b"UU") => {
            StatusKind::Unmerged(Box::new(Conflict {
                sub,
                worktree_mode: mode(&mut rest)?,
                base: stage(&mut rest, first, width)?,
                ours: stage(&mut rest, second, width)?,
                theirs: stage(&mut rest, third, width)?,
            }))
        }
        b"1" | b"2" if xy != b".." && xy.iter().all(|c| b".MTADRC".contains(c)) => {
            let tracked = Box::new(Tracked {
                sub,
                worktree_mode: third,
                head: stage(&mut rest, first, width)?,
                index: stage(&mut rest, second, width)?,
            });
            if tag == b"1" {
                if xy.iter().any(|c| matches!(c, b'R' | b'C')) {
                    return None;
                }
                StatusKind::Ordinary(tracked)
            } else {
                let (&code, digits) = field(&mut rest)?.split_first()?;
                let score = number(digits)?;
                if !matches!(code, b'R' | b'C') || !xy.contains(&code) || score > 100 {
                    return None;
                }
                StatusKind::RenameOrCopy {
                    tracked,
                    code: code.into(),
                    score: score as u8,
                }
            }
        }
        _ => return None,
    };
    Some(StatusEntry {
        path: relative(rest, prefix, false)?,
        orig_path: None,
        staged: x.into(),
        unstaged: y.into(),
        kind,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn incomplete_or_unknown_modes_never_certify_the_absence_of_submodules() {
        let mut output = CappedBytes {
            bytes: b"100644\x00100755\x00120000\0".to_vec(),
            truncated: false,
        };
        assert!(!unchecked_modes(&output));
        output.truncated = true;
        assert!(unchecked_modes(&output));
        output.truncated = false;
        output.bytes.extend_from_slice(b"10064");
        assert!(unchecked_modes(&output));
        output.bytes = b"040000\0".to_vec();
        assert!(unchecked_modes(&output));
        output.bytes = format!("100644 {A} 0\tlib\nname\0").into_bytes();
        assert!(!unchecked_stages(&output));
        output
            .bytes
            .extend_from_slice(format!("160000 {B} 2\tlib\0").as_bytes());
        assert!(unchecked_stages(&output));
    }

    const HEAD: &str =
        "# branch.oid 1234567890123456789012345678901234567890\0# branch.head main\0";
    const A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
    const ZERO: &str = "0000000000000000000000000000000000000000";

    fn read(bytes: &[u8], prefix: &[u8]) -> Result<RepoStatus, GitError> {
        parse_status(
            &CappedBytes {
                bytes: bytes.to_vec(),
                truncated: false,
            },
            prefix,
        )
    }

    #[test]
    fn keeps_an_upstream_without_divergence_and_raw_ref_names() {
        let st = read(
            b"# branch.oid (initial)\0# branch.head m\xff\0# branch.upstream origin/m\xfe\0",
            b"",
        )
        .unwrap();
        assert_eq!(st.branch.as_deref(), Some(b"m\xff".as_slice()));
        assert_eq!(st.upstream.as_deref(), Some(b"origin/m\xfe".as_slice()));
        assert_eq!((st.ahead, st.behind), (None, None));
    }

    #[test]
    fn keeps_both_edits_and_all_three_unmerged_stages_in_order() {
        let raw = format!("{HEAD}1 MM N... 100644 100755 100644 {A} {B}  spaced \0u UD N... 100755 100644 000000 100644 {B} {A} {ZERO} x\0");
        let st = read(raw.as_bytes(), b"").unwrap();
        let entry = &st.entries[0];
        assert_eq!(entry.path.as_ref(), b" spaced ");
        assert_eq!((entry.staged, entry.unstaged), ('M', 'M'));
        let StatusKind::Ordinary(pair) = &entry.kind else {
            panic!("{entry:?}")
        };
        assert_eq!((pair.head.mode, pair.head.oid.as_ref()), (0o100644, A));
        assert_eq!((pair.index.mode, pair.index.oid.as_ref()), (0o100755, B));
        assert_eq!(pair.worktree_mode, 0o100644);
        let conflict = &st.entries[1];
        assert_eq!((conflict.staged, conflict.unstaged), ('U', 'D'));
        let StatusKind::Unmerged(stages) = &conflict.kind else {
            panic!("{conflict:?}")
        };
        assert_eq!((stages.base.mode, stages.base.oid.as_ref()), (0o100755, B));
        assert_eq!((stages.ours.mode, stages.ours.oid.as_ref()), (0o100644, A));
        assert_eq!((stages.theirs.mode, stages.theirs.oid.as_ref()), (0, ZERO));
        assert_eq!(stages.worktree_mode, 0o100644);
    }

    #[test]
    fn checks_each_side_of_a_copy_and_consumes_only_one_extra_record() {
        let header = format!("{HEAD}2 C. SCMU 160000 160000 160000 {A} {B} C75 ");
        let parse = |new: &str, old: &str| {
            let raw = format!("{header}{new}\0{old}\0? sub/file\0");
            read(raw.as_bytes(), b"sub/")
        };
        let st = parse("sub/new", "sub/? old\n").unwrap();
        assert_eq!(st.entries[0].path.as_ref(), b"new");
        assert_eq!(
            st.entries[0].orig_path.as_deref(),
            Some(b"? old\n".as_slice())
        );
        assert!(
            matches!(&st.entries[0].kind, StatusKind::RenameOrCopy { code: 'C', score: 75, tracked } if tracked.sub == *b"SCMU")
        );
        assert_eq!(st.entries[1].path.as_ref(), b"file");
        for bad in [
            "elsewhere",
            "sub2/file",
            "sub/",
            "sub/../x",
            "sub//x",
            "sub/./file",
        ] {
            assert!(parse("sub/new", bad).is_err());
            assert!(parse(bad, "sub/old").is_err());
        }
    }

    #[test]
    fn refuses_even_a_record_aligned_cut_and_partial_or_unexpected_output() {
        let cut = CappedBytes {
            bytes: HEAD.as_bytes().to_vec(),
            truncated: true,
        };
        assert!(parse_status(&cut, b"").is_err());
        for malformed in [
            "",
            "# branch.oid (initial)\0",
            "# branch.oid abc\0# branch.head m\0",
            "# branch.oid (initial)\0# branch.head m",
        ] {
            assert!(read(malformed.as_bytes(), b"").is_err());
        }
        let rename = format!("2 R. N... 100644 100644 100644 {A} {B} R100 x\0");
        for malformed in [
            "\0",
            "# branch.head another\0",
            "# branch.ab +1 -2\0",
            "# branch.upstream o\0# branch.ab +1 -\0",
            "! ignored\0",
            "? \0",
            "? no terminator",
            "? seen\0x bad\0",
            "1 M. N... 100644\0",
            "u UU N... 100644 100644 100644 100644 file\0",
            &rename,
            &format!("{rename}\0"),
            &format!("{rename}old"),
            &format!("{}old\0", rename.replace("R100", "R101")),
            &format!("{}old\0", rename.replace("R100", "C100")),
            &format!("{}old\0", rename.replace("R.", "R")),
            &format!("{}old\0", rename.replace("N...", "bad!")),
            &format!("{}old\0", rename.replace("100644", "123456")),
            &format!("{}old\0", rename.replace(A, &"a".repeat(64))),
        ] {
            assert!(
                read(format!("{HEAD}{malformed}").as_bytes(), b"").is_err(),
                "{malformed:?}"
            );
        }
    }
}
