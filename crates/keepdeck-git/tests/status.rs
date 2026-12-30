//! Integration tests for status/diff — a real `git` against a throwaway repo.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use keepdeck_git::status::StatusKind;
use keepdeck_git::{blob, diff, status};

static COUNTER: AtomicU64 = AtomicU64::new(0);

/// A unique temp dir under the system temp root (no `tempfile` dependency).
fn unique_dir(label: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "keepdeck-git-{label}-{}-{nanos}-{n}",
        std::process::id()
    ));
    fs::create_dir_all(&dir).unwrap();
    dir
}

/// Run a git command in `dir`, asserting it succeeds (test setup helper).
fn git(dir: &Path, args: &[&str]) {
    let status = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .status()
        .expect("run git");
    assert!(status.success(), "git {args:?} failed in {}", dir.display());
}

/// Initialize a repo with a single commit; returns its path.
fn init_repo() -> PathBuf {
    let dir = unique_dir("repo");
    git(&dir, &["init", "-q"]);
    git(&dir, &["config", "user.email", "test@keepdeck.ai"]);
    git(&dir, &["config", "user.name", "KeepDeck Test"]);
    // The machine's global excludes must not reach into the stand.
    git(&dir, &["config", "core.excludesfile", ""]);
    fs::write(dir.join("README.md"), "hello\n").unwrap();
    git(&dir, &["add", "."]);
    git(&dir, &["commit", "-q", "-m", "init"]);
    dir
}

#[test]
fn clean_repo_reports_branch_and_no_entries() {
    let repo = init_repo();

    let st = status::status(&repo).expect("status");
    assert!(st.branch.is_some(), "on a branch after init");
    assert!(!st.detached);
    assert!(st.oid.is_some(), "HEAD exists after the first commit");
    assert_eq!(st.upstream, None);
    assert_eq!(st.ahead, None);
    assert!(st.entries.is_empty(), "clean tree has no entries");

    fs::remove_dir_all(&repo).ok();
}

#[test]
fn sees_staged_unstaged_untracked_and_renames() {
    let repo = init_repo();

    // Unstaged edit, then a second staged file, an untracked file, and a
    // staged rename — the whole v1 entry zoo in one status call.
    fs::write(repo.join("README.md"), "hello world\n").unwrap();
    fs::write(repo.join("staged.txt"), "new\n").unwrap();
    git(&repo, &["add", "staged.txt"]);
    fs::write(repo.join("scratch.txt"), "wip\n").unwrap();

    let st = status::status(&repo).expect("status");
    let by_path = |p: &str| {
        st.entries
            .iter()
            .find(|e| e.path.as_ref() == p.as_bytes())
            .unwrap_or_else(|| panic!("entry for {p} in {:?}", st.entries))
    };

    let readme = by_path("README.md");
    assert_eq!((readme.staged, readme.unstaged), ('.', 'M'));

    let staged = by_path("staged.txt");
    assert_eq!(staged.staged, 'A');
    assert!(matches!(staged.kind, StatusKind::Ordinary(_)));

    let scratch = by_path("scratch.txt");
    assert!(matches!(scratch.kind, StatusKind::Untracked));

    // Commit, then a staged rename carries the old path.
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-q", "-m", "wip"]);
    git(&repo, &["mv", "staged.txt", "renamed.txt"]);
    let st = status::status(&repo).expect("status after mv");
    let renamed = st
        .entries
        .iter()
        .find(|e| e.path.as_ref() == b"renamed.txt")
        .expect("renamed entry");
    assert_eq!(renamed.staged, 'R');
    assert_eq!(renamed.orig_path.as_deref(), Some(b"staged.txt".as_slice()));

    fs::remove_dir_all(&repo).ok();
}

#[test]
fn subfolder_paths_round_trip_from_status_and_history_to_the_same_file() {
    let repo = init_repo();
    let app = repo.join("app");
    fs::create_dir_all(app.join("app")).unwrap();
    fs::write(app.join("x.txt"), "original\n").unwrap();
    fs::write(app.join("app/x.txt"), "nested\n").unwrap();
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-qm", "add both paths"]);

    fs::write(repo.join("README.md"), "outside\n").unwrap();
    fs::write(app.join("x.txt"), "staged\n").unwrap();
    git(&app, &["add", "x.txt"]);
    fs::write(app.join("x.txt"), "working\n").unwrap();
    fs::write(app.join("app/x.txt"), "other\n").unwrap();
    fs::write(app.join("new.txt"), "new\n").unwrap();

    let status = status::status(&app).unwrap();
    let paths: Vec<_> = status
        .entries
        .iter()
        .map(|e| std::str::from_utf8(&e.path).unwrap())
        .collect();
    assert_eq!(paths, ["app/x.txt", "x.txt", "new.txt"]);
    let file = paths[1];
    let patch = diff::diff_file(&app, file, false, None).unwrap();
    assert!(patch.text.contains("+working"), "{}", patch.text);
    assert_eq!(
        blob::file_at(&app, file, None).unwrap().unwrap().bytes,
        b"staged\n"
    );
    assert_eq!(
        blob::file_at(&app, file, Some("HEAD"))
            .unwrap()
            .unwrap()
            .bytes,
        b"original\n"
    );

    git(
        &app,
        &[
            "restore",
            "--source=HEAD",
            "--staged",
            "--worktree",
            "x.txt",
        ],
    );
    git(&app, &["mv", "x.txt", "moved.txt"]);
    let status = status::status(&app).unwrap();
    let moved = status
        .entries
        .iter()
        .find(|e| e.path.as_ref() == b"moved.txt")
        .unwrap();
    assert_eq!(moved.orig_path.as_deref(), Some(b"x.txt".as_slice()));
    let files = diff::changed_files(&app, "HEAD", None).unwrap();
    assert_eq!(
        files.iter().map(|f| f.path.as_str()).collect::<Vec<_>>(),
        ["app/x.txt", "moved.txt", "new.txt"]
    );
    assert_eq!(files[1].orig_path.as_deref(), Some("x.txt"));

    fs::remove_dir_all(&repo).ok();
}

#[test]
fn untracked_directories_expand_to_their_files() {
    let repo = init_repo();

    // A new directory with files: the status must name each FILE (the default
    // porcelain mode would collapse everything into one "pkg/" entry a changes
    // view can neither diff nor show).
    fs::create_dir_all(repo.join("pkg/src")).unwrap();
    fs::write(repo.join("pkg/README.md"), "hi\n").unwrap();
    fs::write(repo.join("pkg/src/lib.rs"), "fn main() {}\n").unwrap();
    // An empty directory is invisible to git — it must produce NO entry.
    fs::create_dir_all(repo.join("empty")).unwrap();

    let st = status::status(&repo).expect("status");
    let paths: Vec<&str> = st
        .entries
        .iter()
        .map(|e| std::str::from_utf8(&e.path).unwrap())
        .collect();

    assert!(paths.contains(&"pkg/README.md"), "files inside: {paths:?}");
    assert!(
        paths.contains(&"pkg/src/lib.rs"),
        "nested files too: {paths:?}"
    );
    assert!(
        st.entries.iter().all(|e| !e.path.ends_with(b"/")),
        "no collapsed directory entries: {paths:?}"
    );
    assert!(
        !paths.iter().any(|p| p.starts_with("empty")),
        "an empty dir produces nothing: {paths:?}"
    );
    assert!(st
        .entries
        .iter()
        .all(|e| matches!(e.kind, StatusKind::Untracked)));

    fs::remove_dir_all(&repo).ok();
}

#[test]
fn reports_ahead_behind_against_an_upstream() {
    let repo = init_repo();

    // Fake an upstream at HEAD (no real remote: the remote + tracking config is
    // written directly — `--set-upstream-to` insists on a configured remote,
    // and upstream resolution maps through the remote's fetch refspec).
    git(&repo, &["config", "remote.origin.url", "."]);
    git(
        &repo,
        &[
            "config",
            "remote.origin.fetch",
            "+refs/heads/*:refs/remotes/origin/*",
        ],
    );
    git(&repo, &["update-ref", "refs/remotes/origin/main", "HEAD"]);
    let branch = status::status(&repo).unwrap().branch.expect("on a branch");
    let branch = std::str::from_utf8(&branch).unwrap();
    git(
        &repo,
        &["config", &format!("branch.{branch}.remote"), "origin"],
    );
    git(
        &repo,
        &[
            "config",
            &format!("branch.{branch}.merge"),
            "refs/heads/main",
        ],
    );
    fs::write(repo.join("ahead.txt"), "x\n").unwrap();
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-q", "-m", "ahead"]);

    let st = status::status(&repo).expect("status");
    assert_eq!(st.upstream.as_deref(), Some(b"origin/main".as_slice()));
    assert_eq!(st.ahead, Some(1));
    assert_eq!(st.behind, Some(0));

    git(&repo, &["update-ref", "-d", "refs/remotes/origin/main"]);
    let gone = status::status(&repo).unwrap();
    assert_eq!(gone.upstream, st.upstream);
    assert_eq!((gone.ahead, gone.behind), (None, None));

    fs::remove_dir_all(&repo).ok();
}

#[test]
fn status_takes_no_index_lock() {
    let repo = init_repo();
    fs::write(repo.join("README.md"), "edited\n").unwrap();

    // A held index.lock means another git process is mid-write. Plain
    // `git status` would refresh the index and fail on the lock;
    // `--no-optional-locks` must read straight through it.
    let gitdir = repo.join(".git");
    fs::write(gitdir.join("index.lock"), "").unwrap();

    let st = status::status(&repo).expect("status must not need index.lock");
    assert!(st.entries.iter().any(|e| e.path.as_ref() == b"README.md"));

    fs::remove_dir_all(&repo).ok();
}

/// A diff of a generated file can run to hundreds of megabytes, and every
/// byte used to be held in memory and then shipped to the webview. The read
/// stops at the cap, on a whole line, and says it did.
#[test]
fn a_huge_diff_is_cut_at_the_cap_on_a_whole_line() {
    let repo = init_repo();
    // Well past the cap: ~1.6 MB of distinct lines, every one a `+` line in
    // the diff (README had one line).
    let big: String = (0..130_000).map(|n| format!("line {n}\n")).collect();
    assert!(big.len() > diff::DIFF_MAX_BYTES);
    fs::write(repo.join("README.md"), &big).unwrap();

    let capped = diff::diff_file(&repo, "README.md", false, None).expect("capped diff");
    assert!(capped.truncated);
    assert!(capped.text.len() <= diff::DIFF_MAX_BYTES, "{}", capped.text.len());
    assert!(capped.text.ends_with('\n'), "cut on a whole line");
    assert!(capped.text.contains("+line 0\n"), "the head of the diff is there");
    assert!(!capped.text.contains("+line 129999\n"), "the tail is not");
    // Git was killed mid-output, not reported as a failure.
    assert!(capped.text.starts_with("diff --git"), "{}", &capped.text[..60]);

    fs::remove_dir_all(&repo).ok();
}

#[test]
fn diffs_worktree_and_staged_changes() {
    let repo = init_repo();

    fs::write(repo.join("README.md"), "goodbye\n").unwrap();
    let unstaged = diff::diff_file(&repo, "README.md", false, None).expect("worktree diff");
    assert!(unstaged.text.contains("-hello"), "old line in diff: {}", unstaged.text);
    assert!(unstaged.text.contains("+goodbye"), "new line in diff: {}", unstaged.text);
    assert!(!unstaged.truncated);

    // Nothing staged yet → empty staged diff.
    let staged = diff::diff_file(&repo, "README.md", true, None).expect("staged diff");
    assert!(staged.text.is_empty());

    git(&repo, &["add", "README.md"]);
    let staged = diff::diff_file(&repo, "README.md", true, None).expect("staged diff");
    assert!(staged.text.contains("+goodbye"));
    let unstaged = diff::diff_file(&repo, "README.md", false, None).expect("worktree diff");
    assert!(unstaged.text.is_empty(), "everything staged → no worktree diff");

    fs::remove_dir_all(&repo).ok();
}

#[test]
fn distinguishes_a_literal_detached_branch_from_detached_head() {
    let repo = init_repo();
    git(&repo, &["checkout", "-qb", "(detached)"]);
    let branch = status::status(&repo).unwrap();
    assert_eq!(branch.branch.as_deref(), Some(b"(detached)".as_slice()));
    assert!(!branch.detached);
    git(&repo, &["checkout", "-q", "--detach"]);
    let detached = status::status(&repo).unwrap();
    assert_eq!(detached.branch, None);
    assert!(detached.detached);
    assert_eq!(branch.oid, detached.oid);
    fs::remove_dir_all(&repo).unwrap();
}

#[test]
fn a_sha256_rename_keeps_index_and_worktree_changes_even_when_renames_are_disabled() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path();
    git(
        repo,
        &["init", "-q", "--object-format=sha256", "-b", "main"],
    );
    git(repo, &["config", "status.renames", "false"]);
    git(repo, &["config", "user.email", "test@keepdeck.ai"]);
    git(repo, &["config", "user.name", "KeepDeck Test"]);
    fs::write(repo.join("old"), "initial\n").unwrap();
    git(repo, &["add", "old"]);
    git(repo, &["commit", "-qm", "root"]);
    git(repo, &["mv", "old", "new"]);
    fs::write(repo.join("new"), "edited after mv\n").unwrap();
    let st = status::status(repo).unwrap();
    assert_eq!(st.oid.unwrap().len(), 64);
    assert_eq!(st.entries.len(), 1);
    let e = &st.entries[0];
    assert_eq!((e.staged, e.unstaged), ('R', 'M'));
    assert_eq!(e.path.as_ref(), b"new");
    assert_eq!(e.orig_path.as_deref(), Some(b"old".as_slice()));
    let StatusKind::RenameOrCopy {
        tracked,
        code: 'R',
        score: 100,
    } = &e.kind
    else {
        panic!("{e:?}");
    };
    assert_eq!(tracked.head.oid.len(), 64);
    assert_eq!(tracked.head, tracked.index);
    assert_eq!(tracked.worktree_mode, 0o100644);
}

#[cfg(unix)]
#[test]
fn preserves_distinct_non_utf8_index_names_inside_a_subfolder() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;

    let dir = tempfile::tempdir().unwrap();
    git(dir.path(), &["init", "-q", "-b", "main"]);
    let sub = dir.path().join("sub\n");
    fs::create_dir(&sub).unwrap();
    // APFS rejects these names on disk. They can still arrive in the index.
    let hash = Command::new("git")
        .current_dir(dir.path())
        .args(["hash-object", "-w", "--stdin"])
        .output()
        .unwrap();
    assert!(hash.status.success());
    let oid = std::str::from_utf8(&hash.stdout).unwrap().trim();
    let names = [b" \t\n\xfe ".as_slice(), b" \t\n\xff ".as_slice()];
    for name in names {
        let added = Command::new("git")
            .current_dir(dir.path())
            .args(["update-index", "--add", "--cacheinfo", "100644", oid])
            .arg(Path::new("sub\n").join(OsStr::from_bytes(name)))
            .status()
            .unwrap();
        assert!(added.success());
    }
    fs::write(dir.path().join("outside"), "other").unwrap();
    let st = status::status(&sub).unwrap();
    assert_eq!(st.oid, None);
    let paths: Vec<_> = st.entries.iter().map(|e| e.path.as_ref()).collect();
    assert_eq!(paths, names);
}

#[test]
fn records_a_nested_repository_as_one_untracked_directory() {
    let dir = tempfile::tempdir().unwrap();
    git(dir.path(), &["init", "-q", "-b", "main"]);
    git(dir.path(), &["init", "-q", "-b", "nested", "child"]);
    let st = status::status(dir.path()).unwrap();
    assert_eq!(st.entries.len(), 1);
    assert_eq!(st.entries[0].path.as_ref(), b"child/");
    assert_eq!(st.entries[0].kind, StatusKind::Untracked);
}

#[test]
fn moves_across_a_subfolder_boundary_expose_only_the_selected_side() {
    let repo = init_repo();
    let sub = repo.join("app");
    fs::create_dir(&sub).unwrap();
    fs::write(sub.join("out"), "leaving\n").unwrap();
    git(&repo, &["add", "app/out"]);
    git(&repo, &["commit", "-qm", "start"]);
    git(&repo, &["mv", "app/out", "away"]);
    git(&repo, &["mv", "README.md", "app/in"]);
    let st = status::status(&sub).unwrap();
    let entries: Vec<_> = st
        .entries
        .iter()
        .map(|e| (e.path.as_ref(), e.staged, e.orig_path.as_deref()))
        .collect();
    assert_eq!(
        entries,
        [(b"in".as_slice(), 'A', None), (b"out".as_slice(), 'D', None)]
    );
    fs::remove_dir_all(&repo).unwrap();
}

#[test]
fn configured_stash_count_never_changes_the_porcelain_headers() {
    let repo = init_repo();
    let sub = repo.join("app");
    fs::create_dir(&sub).unwrap();
    fs::write(sub.join("file"), "first\n").unwrap();
    git(&repo, &["add", "app/file"]);
    git(&repo, &["commit", "-qm", "file"]);
    git(&repo, &["config", "status.showStash", "true"]);
    fs::write(repo.join("README.md"), "stashed\n").unwrap();
    git(&repo, &["stash", "push", "-q"]);
    let before = keepdeck_git::spawns();
    assert!(status::status(&repo).unwrap().entries.is_empty());
    let clean_cost = keepdeck_git::spawns() - before;
    fs::write(sub.join("file"), "changed\n").unwrap();
    let before = keepdeck_git::spawns();
    let st = status::status(&sub).unwrap();
    // On Unix an ASCII subdirectory reuses the checkout's discovered root.
    let dirty_cost = keepdeck_git::spawns() - before;
    assert_eq!(dirty_cost, clean_cost + u64::from(cfg!(not(unix))));
    assert_eq!(st.entries.len(), 1);
    let entry = &st.entries[0];
    assert_eq!(entry.path.as_ref(), b"file");
    assert_eq!((entry.staged, entry.unstaged), ('.', 'M'));
    fs::remove_dir_all(&repo).unwrap();
}

#[cfg(unix)]
#[test]
fn ascii_status_only_discovers_layout_before_and_after_each_read() {
    use std::env;
    use std::os::unix::fs::PermissionsExt;

    const CHILD: &str = "KEEPDECK_TEST_STATUS_TRACE";
    if let Some(trace) = env::var_os(CHILD) {
        let repo = init_repo();
        let check = |dir: &Path, entries| {
            // Probe the supported spelling independently of the traced
            // command. An option typo also returns usage on current Git.
            let probe = Command::new(env::var_os("REAL_GIT").unwrap())
                .current_dir(dir)
                .args([
                    "-c",
                    "submodule.recurse=false",
                    "ls-files",
                    "--format=%(objectmode)",
                    "-z",
                    "--",
                    ".",
                ])
                .output()
                .unwrap();
            let fallback = match probe.status.code() {
                Some(0) => 0,
                Some(129) => 1,
                other => panic!("ls-files probe {other:?} {:?}", probe.stderr),
            };
            fs::write(&trace, "").unwrap();
            let result = status::status(dir).unwrap();
            assert_eq!(result.entries.len(), entries);
            let calls = fs::read_to_string(&trace).unwrap();
            let count = |arg: &str| calls.lines().filter(|line| *line == arg).count();
            assert_eq!(count("--show-toplevel"), 2, "{calls}");
            assert_eq!(count("--show-prefix"), 0, "{calls}");
            assert_eq!(count("--format=%(objectmode)"), 1, "{calls}");
            assert_eq!(count("exit 129"), fallback, "{calls}");
            assert_eq!(count("--stage"), fallback, "{calls}");
            assert_eq!(count("ls-files"), 1 + fallback, "{calls}");
            // Two layout probes, filter configuration, porcelain and file modes.
            assert_eq!(count("call"), 5 + fallback, "{calls}");
        };
        check(&repo, 0);
        let sub = repo.join("app");
        fs::create_dir(&sub).unwrap();
        fs::write(sub.join("file"), "new").unwrap();
        check(&sub, 1);
        fs::remove_dir_all(repo).unwrap();
        return;
    }

    // Keep the wrapper and its PATH private to this test.
    let tmp = tempfile::tempdir().unwrap();
    let script = tmp.path().join("git");
    fs::write(
        &script,
        r#"#!/bin/sh
printf '%s\n' call "$@" >> "$KEEPDECK_TEST_STATUS_TRACE"
"$REAL_GIT" "$@"
code=$?
echo "exit $code" >> "$KEEPDECK_TEST_STATUS_TRACE"
exit "$code"
"#,
    )
    .unwrap();
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
    let path = keepdeck_env::augmented_path();
    let trace = tmp.path().join("trace");
    let result = Command::new(env::current_exe().unwrap())
        .args([
            "--exact",
            "ascii_status_only_discovers_layout_before_and_after_each_read",
        ])
        .env_clear()
        .env("HOME", tmp.path())
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("REAL_GIT", keepdeck_env::find_program("git", path).unwrap())
        .env(
            "PATH",
            env::join_paths(std::iter::once(tmp.path().to_owned()).chain(env::split_paths(path)))
                .unwrap(),
        )
        .env("TMPDIR", tmp.path())
        .env(CHILD, &trace)
        .output()
        .unwrap();
    assert!(
        result.status.success() && trace.exists(),
        "{}",
        String::from_utf8_lossy(&result.stdout)
    );
}
