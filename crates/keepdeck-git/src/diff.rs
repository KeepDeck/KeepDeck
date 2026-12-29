use std::collections::HashSet;
use std::path::Path;

use crate::cmd::{self, Capped};
use crate::error::GitError;
use crate::guard;
use crate::repo::resolve_commit;
use crate::status::MAX_ENTRIES;

/// How much of one file's diff crosses into the webview. A diff of a
/// generated file can run to hundreds of megabytes; the reader needs its
/// head and a word that it was cut, not the whole of it. The same order as
/// the host's default file-read cap.
pub const DIFF_MAX_BYTES: usize = 1024 * 1024;

/// Unified diff for one tracked path — worktree vs index by default, index vs
/// HEAD with `staged`. Returns git's raw diff text; hunk parsing is the
/// consumer's concern (it stays presentation logic, not git logic).
///
/// Untracked files are NOT diffable here: `git diff --no-index` exits non-zero
/// on any difference, which the runner treats as failure — callers
/// render an untracked file from its plain content instead.
///
/// `--no-optional-locks` keeps this a pure read (see [`crate::status::status`]);
/// `--no-ext-diff` and `--no-textconv` pin output to git's own format — a
/// user-configured diff driver or textconv filter could emit anything, block,
/// or spawn a child that outlives the git we kill past the output cap.
///
/// `orig` is the file's path before a rename (the status entry's old path).
/// Git can only pair a rename when BOTH paths are in the pathspec: limited to
/// the new one, it reports the file as added in full. See [`pathspec`].
pub fn diff_file(
    repo: &Path,
    file: &str,
    staged: bool,
    orig: Option<&str>,
) -> Result<Capped, GitError> {
    let mut args = diff_args();
    if staged {
        args.push("--cached");
    }
    if orig.is_some() {
        args.push("-M");
    }
    pathspec(&mut args, file, orig);
    patch(repo, &args)
}

/// Use literal names in the selected directory. Report gitlink changes
/// without running a nested status or a configured submodule diff.
fn diff_args() -> Vec<&'static str> {
    vec![
        "--literal-pathspecs",
        "diff",
        "--relative",
        "--no-color",
        "--no-ext-diff",
        "--no-textconv",
        "--ignore-submodules=dirty",
        "--submodule=short",
    ]
}

fn patch(repo: &Path, args: &[&str]) -> Result<Capped, GitError> {
    let (git, shown) = guard::guarded_command(repo, args)?;
    guard::run(git, shown, DIFF_MAX_BYTES).map(cmd::CappedBytes::lossy)
}

/// Append `--` and the pathspec: the file, preceded by its old path when the
/// caller knows one. Git pairs a rename only when both names are in the
/// pathspec (the caller turns `-M` on beside this); limited to the new one it
/// reports the file as added in full. `--` ends option parsing — the paths
/// come from git's own status output, but the guard matches the crate's
/// other path-taking commands.
///
/// The old path is trusted as the caller's latest word. Should the repo move
/// between the status read that named it and this diff (the rename undone,
/// the old path reborn as a file of its own), git answers with two files'
/// diffs in one text; the next status refresh re-reads with current names.
fn pathspec<'a>(args: &mut Vec<&'a str>, file: &'a str, orig: Option<&'a str>) {
    args.push("--");
    if let Some(orig) = orig {
        args.push(orig);
    }
    args.push(file);
}

/// A commit is compared with its first parent (`<rev>^`). Only a missing
/// parent of a known commit calls for the empty tree. Ask git for its ID in
/// this repository's object format. The runner gives stdin EOF and without
/// `-w` hash-object writes nothing to the object store.
fn range_base(repo: &Path, from: &str) -> Result<String, GitError> {
    let Some(commit) = from.strip_suffix('^') else {
        return Ok(from.to_owned());
    };
    match resolve_commit(repo, from) {
        Err(GitError::Command {
            status: Some(1),
            stderr,
            ..
        }) if stderr.is_empty() => {
            resolve_commit(repo, commit)?;
            let tree = guard::text(repo, &["hash-object", "-t", "tree", "--stdin"])?;
            Ok(tree.trim().to_owned())
        }
        result => result,
    }
}

/// Unified diff for one path across a REVISION range: `from..to`, or `from`
/// against the working tree when `to` is `None` (the "everything since the
/// fork, committed or not" view). Same flags and guards as [`diff_file`].
///
/// `--end-of-options` sits between the flags and the revisions: git reads
/// options up to `--`, so a revision spelled `--output=<path>` would otherwise
/// be obeyed — and write the diff to any path, outside every containment the
/// caller checked. Behind the guard such a spelling is a bad revision.
pub fn diff_file_range(
    repo: &Path,
    file: &str,
    from: &str,
    to: Option<&str>,
    orig: Option<&str>,
) -> Result<Capped, GitError> {
    let from = range_base(repo, from)?;
    let mut args = diff_args();
    // `-M` is an option, so it must precede `--end-of-options`.
    if orig.is_some() {
        args.push("-M");
    }
    args.extend(["--end-of-options", &from]);
    args.extend(to);
    pathspec(&mut args, file, orig);
    patch(repo, &args)
}

/// One changed path from a revision-range diff (`--name-status`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangedFile {
    /// Path relative to the requested directory (the NEW side for renames/copies).
    pub path: String,
    /// The old path, for renames and copies.
    pub orig_path: Option<String>,
    /// The status letter: `M`/`A`/`D`/`R`/`C`/`T` (similarity scores dropped),
    /// or `?` for an untracked file in a working-tree range.
    pub code: char,
}

/// The paths changed across a revision range — `from..to`, or `from` against
/// the working tree when `to` is `None`. `-M` detects renames so a moved file
/// is one entry with both names, matching what status shows for staged moves.
/// `--end-of-options` guards the revisions the way [`diff_file_range`] does.
///
/// The working-tree form means "everything since `from`, committed or not",
/// and untracked files are part of that work: `git diff` never lists them
/// (it only knows tracked paths), so they are appended from `ls-files`, each
/// as an entry with code `?` — the status letter for untracked. Ignored files
/// stay out, as they do in status. A path git reports on both sides — a file
/// removed from the index but left on disk is `D` to the diff and untracked
/// to `ls-files` — is listed once, as the tracked change: that is the fact
/// with a diff behind it.
pub fn changed_files(
    repo: &Path,
    from: &str,
    to: Option<&str>,
) -> Result<Vec<ChangedFile>, GitError> {
    let from = range_base(repo, from)?;
    let mut args = diff_args();
    args.extend(["--name-status", "-M", "-z", "--end-of-options", &from]);
    args.extend(to);
    args.push("--");
    let (git, shown) = guard::guarded_command(repo, &args)?;
    let tracked = guard::complete_text(git, shown, guard::TEXT_MAX_BYTES)?;
    let mut files = collect_files(name_status(&tracked), MAX_ENTRIES)?;
    if to.is_none() {
        let remaining = guard::TEXT_MAX_BYTES - tracked.len();
        let (git, shown) =
            guard::command(repo, &["ls-files", "--others", "--exclude-standard", "-z"]);
        let out = guard::complete_text(git, shown, remaining)?;
        let known: HashSet<_> = files.iter().map(|file| file.path.as_str()).collect();
        let fresh = out
            .split_terminator('\0')
            .filter(|path| !path.is_empty() && !known.contains(path))
            .map(|path| ChangedFile {
                path: path.to_owned(),
                orig_path: None,
                code: '?',
            });
        files.extend(collect_files(fresh, MAX_ENTRIES - files.len())?);
    }
    Ok(files)
}

fn collect_files(
    files: impl Iterator<Item = ChangedFile>,
    limit: usize,
) -> Result<Vec<ChangedFile>, GitError> {
    let files: Vec<_> = files.take(limit + 1).collect();
    if files.len() > limit {
        return Err(GitError::InvalidInput(
            "Git path list exceeds the entry limit".into(),
        ));
    }
    Ok(files)
}

/// Parse `diff --name-status -z` output. Pure: tokens alternate
/// `status, path[, path2]` — renames/copies (`R###`/`C###`) carry the OLD path
/// first, then the new one.
pub fn parse_name_status(out: &str) -> Vec<ChangedFile> {
    name_status(out).collect()
}

fn name_status(out: &str) -> impl Iterator<Item = ChangedFile> + '_ {
    let mut tokens = out.split('\0');
    std::iter::from_fn(move || {
        let code = tokens.find(|s| !s.is_empty())?.chars().next()?;
        let first = tokens.next()?;
        let (path, orig_path) = match code {
            'R' | 'C' => (tokens.next()?, Some(first.to_owned())),
            _ => (first, None),
        };
        Some(ChangedFile {
            path: path.to_owned(),
            orig_path,
            code,
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rename_counts_once_and_excess_entries_cannot_look_complete() {
        let paths = "R100\0old\0new\0M\0other\0";
        assert_eq!(collect_files(name_status(paths), 2).unwrap().len(), 2);
        assert!(collect_files(name_status(paths), 1).is_err());
    }

    #[test]
    fn parses_name_status_with_renames() {
        let out = "M\0src/app.ts\0R100\0old name.ts\0new name.ts\0A\0added.md\0";
        let files = parse_name_status(out);
        assert_eq!(files.len(), 3);

        assert_eq!(files[0].code, 'M');
        assert_eq!(files[0].path, "src/app.ts");
        assert_eq!(files[0].orig_path, None);

        assert_eq!(files[1].code, 'R');
        assert_eq!(files[1].path, "new name.ts");
        assert_eq!(files[1].orig_path.as_deref(), Some("old name.ts"));

        assert_eq!(files[2].code, 'A');
    }

    #[test]
    fn empty_output_is_no_files() {
        assert!(parse_name_status("").is_empty());
    }
}
