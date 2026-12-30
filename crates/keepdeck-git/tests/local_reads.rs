//! The Git reads exposed to plugins must not run configured programs or
//! acquire missing objects. Only the test controls run unrestricted Git.
#![cfg(unix)]
mod support;

use keepdeck_git::{blob, diff, log, provenance, repo, GitError};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use support::git;

fn init(dir: &Path) {
    git(dir, &["init", "-q", "-b", "main"], b"");
    fs::create_dir_all(dir.join(".git/info")).unwrap();
    fs::write(dir.join("file"), "base\n").unwrap();
    git(dir, &["add", "file"], b"");
    git(dir, &["commit", "-qm", "base"], b"");
}

// Pin the complete-response contract independently of the reader.
const TEXT_LIMIT: usize = 8 * 1024 * 1024;

fn long_subject(dir: &Path, size: usize) {
    git(
        dir,
        &[
            "commit",
            "-q",
            "--allow-empty",
            "--cleanup=verbatim",
            "-F",
            "-",
        ],
        &vec![b'x'; size],
    );
}

#[test]
fn log_refuses_even_one_extra_byte_in_a_single_subject() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    init(dir);
    // Same author, hash width, timestamp width and four NUL separators.
    let base = log::log(dir, None, 1).unwrap().remove(0);
    let overhead = base.sha.len() + base.author.len() + base.timestamp.to_string().len() + 4;
    let room = TEXT_LIMIT - overhead;
    long_subject(dir, room);
    assert_eq!(log::log(dir, None, 1).unwrap()[0].subject.len(), room);
    long_subject(dir, room + 1);
    assert!(matches!(
        log::log(dir, None, 1),
        Err(GitError::InvalidInput(_))
    ));
}

#[test]
fn a_reflog_cut_before_its_oldest_entry_is_not_absent_creation_evidence() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    init(dir);
    let base = git(dir, &["rev-parse", "HEAD"], b"");
    for (branch, extra) in [("exact", 0), ("over", 1)] {
        git(dir, &["checkout", "-qb", branch], b"");
        let creation = git(dir, &["log", "-g", "--format=%H%x09%gs", branch], b"");
        let overhead = creation.len() + 1 + base.len() + "\tcommit: \n".len();
        long_subject(dir, TEXT_LIMIT - overhead + extra);
        let created = repo::branch_created_at(dir, branch);
        if extra == 0 {
            assert_eq!(created.unwrap().as_ref(), Some(&base));
        } else {
            assert!(matches!(created, Err(GitError::InvalidInput(_))));
        }
        git(dir, &["checkout", "-q", "main"], b"");
    }
    assert!(matches!(
        provenance::created_branches(dir, dir),
        Err(GitError::InvalidInput(_))
    ));
}

#[test]
fn tracked_and_untracked_paths_share_one_complete_response() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    git(dir, &["init", "-qb", "main"], b"");
    let blob = git(dir, &["hash-object", "-w", "--stdin"], b"x");
    let empty = support::tree(dir, &[]);
    // Reuse a single tree. Each deletion is D NUL <8>/<244> NUL,
    // 256 bytes. One shorter directory leaves 256 bytes for the tail.
    let names: Vec<_> = (0..256).map(|i| format!("{i:0244}")).collect();
    let rows: Vec<_> = names
        .iter()
        .map(|name| ("100644 blob", blob.as_str(), name.as_bytes()))
        .collect();
    let subtree = support::tree(dir, &rows);
    let mut dirs: Vec<_> = (0..128).map(|i| format!("{i:08}")).collect();
    dirs[0].pop();
    let tree = |length| {
        let tail = "z".repeat(length);
        let mut rows: Vec<_> = dirs
            .iter()
            .map(|name| ("040000 tree", subtree.as_str(), name.as_bytes()))
            .collect();
        rows.push(("100644 blob", &blob, tail.as_bytes()));
        support::tree(dir, &rows)
    };
    let exact = tree(253);
    assert_eq!(
        diff::changed_files(dir, &exact, Some(&empty))
            .unwrap()
            .len(),
        32769
    );
    assert!(matches!(
        diff::changed_files(dir, &tree(254), Some(&empty)),
        Err(GitError::InvalidInput(_))
    ));
    let mixed = tree(245);
    fs::write(dir.join("newfile"), "").unwrap();
    let files = diff::changed_files(dir, &mixed, None).unwrap();
    assert_eq!(files.len(), 32770);
    assert_eq!(files.last().unwrap().path, "newfile");
    fs::rename(dir.join("newfile"), dir.join("newfiles")).unwrap();
    assert!(matches!(
        diff::changed_files(dir, &mixed, None),
        Err(GitError::InvalidInput(_))
    ));
}

fn marker(dir: &Path, key: &str) {
    let path = dir.join(".git/probe");
    fs::write(&path, "#!/bin/sh\necho ran > .git/ran\nexit 1\n").unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    git(dir, &["config", key, ".git/probe"], b"");
}

#[test]
fn index_and_range_reads_skip_fsmonitor_and_diff_drivers() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    init(dir);
    fs::write(dir.join("file"), "staged\n").unwrap();
    git(dir, &["add", "file"], b"");
    fs::write(dir.join("file"), "working\n").unwrap();
    fs::write(dir.join(".git/info/attributes"), "file diff=probe\n").unwrap();
    marker(dir, "core.fsmonitor");
    git(dir, &["config", "diff.probe.command", ".git/probe"], b"");
    git(dir, &["config", "diff.probe.textconv", ".git/probe"], b"");

    for (staged, expected) in [(true, "+staged"), (false, "+working")] {
        let patch = diff::diff_file(dir, "file", staged, None).unwrap();
        assert!(patch.text.contains(expected) && !patch.truncated);
    }
    let root = diff::diff_file_range(dir, "file", "HEAD^", Some("HEAD"), None).unwrap();
    assert!(root.text.contains("+base"));
    assert_eq!(diff::changed_files(dir, "HEAD", None).unwrap().len(), 1);
    assert_eq!(
        blob::file_at(dir, "file", None).unwrap().unwrap().bytes,
        b"staged\n"
    );
    assert!(!dir.join(".git/ran").exists());
    git(dir, &["ls-files", "--modified"], b"");
    assert!(dir.join(".git/ran").exists());
}

#[test]
fn stored_diffs_require_a_complete_bounded_filter_probe() {
    // The test consumes all 128 filter slots. Inherit no system or user
    // drivers, and leave the environment of parallel tests alone.
    const CHILD: &str = "KEEPDECK_TEST_FILTER_PROBE";
    let Some(done) = std::env::var_os(CHILD) else {
        let home = tempfile::tempdir().unwrap();
        let marker = home.path().join("done");
        let result = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "stored_diffs_require_a_complete_bounded_filter_probe",
            ])
            .env_clear()
            .env("HOME", home.path())
            .env("TMPDIR", home.path())
            .env("PATH", keepdeck_env::augmented_path())
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env(CHILD, &marker)
            .output()
            .unwrap();
        assert!(
            result.status.success() && marker.is_file(),
            "{}{}",
            String::from_utf8_lossy(&result.stdout),
            String::from_utf8_lossy(&result.stderr)
        );
        return;
    };
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    init(dir);
    fs::write(dir.join("file"), "committed\n").unwrap();
    git(dir, &["commit", "-qam", "second"], b"");
    fs::write(dir.join("file"), "staged\n").unwrap();
    git(dir, &["add", "file"], b"");
    fs::write(dir.join("file"), "working\n").unwrap();
    fs::write(dir.join(".git/info/attributes"), "file filter=probe\n").unwrap();
    git(
        dir,
        &["config", "filter.probe.clean", "echo ran > .git/ran; cat"],
        b"",
    );
    git(dir, &["config", "include.path", "filters"], b"");
    let filters = dir.join(".git/filters");
    let staged = || diff::diff_file(dir, "file", true, None);
    let range = || diff::diff_file_range(dir, "file", "HEAD~1", Some("HEAD"), None);
    let paths = || diff::changed_files(dir, "HEAD~1", Some("HEAD"));
    let refused = || {
        assert!(matches!(staged(), Err(GitError::InvalidInput(_))));
        assert!(matches!(range(), Err(GitError::InvalidInput(_))));
        assert!(matches!(paths(), Err(GitError::InvalidInput(_))));
    };

    // The active clean driver and the included process drivers share a limit.
    let included: String = (0..127)
        .map(|i| format!("[filter \"f{i}\"]\nprocess = cat\n"))
        .collect();
    fs::write(&filters, &included).unwrap();
    assert!(staged().unwrap().text.contains("+staged"));
    assert!(range().unwrap().text.contains("+committed"));
    assert_eq!(paths().unwrap()[0].path, "file");
    fs::write(&filters, included + "[filter \"extra\"]\nclean = cat\n").unwrap();
    refused();

    // Repeated keys exceed the byte budget even with a single driver.
    fs::write(&filters, "[filter \"probe\"]\nsmudge = cat\n".repeat(1024)).unwrap();
    refused();
    assert!(!dir.join(".git/ran").exists());
    git(dir, &["hash-object", "--path=file", "--stdin"], b"check");
    assert!(dir.join(".git/ran").exists());
    fs::File::create_new(done).unwrap();
}

#[test]
fn working_diffs_refuse_required_conversions_without_starting_them() {
    for key in ["filter.probe.clean", "filter.probe.process"] {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        init(dir);
        fs::write(dir.join("file"), "changed\n").unwrap();
        fs::write(dir.join(".git/info/attributes"), "file filter=probe\n").unwrap();
        git(dir, &["config", key, "echo ran > .git/ran; cat"], b"");
        git(dir, &["config", "filter.probe.required", "true"], b"");
        assert!(diff::diff_file(dir, "file", false, None).is_err());
        assert!(diff::diff_file_range(dir, "file", "HEAD", None, None).is_err());
        // A name-only diff can sometimes answer using just stat information.
        if let Ok(files) = diff::changed_files(dir, "HEAD", None) {
            assert_eq!(files.len(), 1);
            assert_eq!(files[0].path, "file");
        }
        let stored = blob::file_at(dir, "file", Some("HEAD")).unwrap().unwrap();
        assert_eq!(stored.bytes, b"base\n");
        assert!(!dir.join(".git/ran").exists(), "{key}");
    }
}

#[test]
fn diff_reports_a_moved_gitlink_without_inspecting_the_nested_worktree() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    init(dir);
    let sub = dir.join("sub");
    fs::create_dir(&sub).unwrap();
    init(&sub);
    let oid = git(&sub, &["rev-parse", "HEAD"], b"");
    let link = format!("160000,{oid},sub");
    git(dir, &["update-index", "--add", "--cacheinfo", &link], b"");
    git(dir, &["commit", "-qm", "link"], b"");
    git(dir, &["config", "diff.submodule", "diff"], b"");
    fs::write(sub.join("file"), "nested edit\n").unwrap();
    fs::write(sub.join(".git/info/attributes"), "file filter=inner\n").unwrap();
    git(
        &sub,
        &["config", "filter.inner.clean", "echo ran > .git/ran; cat"],
        b"",
    );

    assert!(diff::diff_file(dir, "sub", false, None)
        .unwrap()
        .text
        .is_empty());
    assert!(diff::changed_files(dir, "HEAD", None).unwrap().is_empty());
    let tree = git(&sub, &["rev-parse", "HEAD^{tree}"], b"");
    let next = git(&sub, &["commit-tree", &tree, "-p", &oid], b"next");
    git(&sub, &["update-ref", "HEAD", &next], b"");
    let patch = diff::diff_file_range(dir, "sub", "HEAD", None, None).unwrap();
    assert!(patch.text.contains(&format!("+Subproject commit {next}")));
    assert_eq!(
        diff::changed_files(dir, "HEAD", None).unwrap()[0].path,
        "sub"
    );
    assert!(!sub.join(".git/ran").exists());
}

#[test]
fn history_and_fork_reflogs_do_not_invoke_the_signature_verifier() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    init(dir);
    let parent = git(dir, &["rev-parse", "HEAD"], b"");
    let tree = support::tree(dir, &[]);
    let author = "Test <test@example.invalid> 1700000000 +0000";
    let commit = format!(
        "tree {tree}\nparent {parent}\nauthor {author}\ncommitter {author}\n\
         gpgsig -----BEGIN PGP SIGNATURE-----\n fake\n -----END PGP SIGNATURE-----\n\nsigned\n"
    );
    let oid = git(
        dir,
        &["hash-object", "-w", "-t", "commit", "--stdin"],
        commit.as_bytes(),
    );
    git(dir, &["update-ref", "HEAD", &oid], b"");
    git(dir, &["config", "log.showSignature", "true"], b"");
    marker(dir, "gpg.program");

    let commits = log::log(dir, None, 1).unwrap();
    assert_eq!(commits.len(), 1);
    assert_eq!(commits[0].subject, "signed");
    assert_eq!(log::count_range(dir, "HEAD^..HEAD").unwrap(), 1);
    repo::branch_created_at(dir, "main").unwrap();
    assert!(!dir.join(".git/ran").exists());
    git(dir, &["log", "-1", "--format=%s"], b"");
    assert!(dir.join(".git/ran").exists());
}

#[test]
fn stored_diffs_and_blobs_do_not_fetch_from_a_reachable_promisor() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let origin = dir.join("origin");
    fs::create_dir(&origin).unwrap();
    init(&origin);
    git(&origin, &["config", "uploadpack.allowFilter", "true"], b"");
    git(
        dir,
        &[
            "clone",
            "-q",
            "--no-local",
            "--no-checkout",
            "--filter=blob:none",
            "origin",
            "copy",
        ],
        b"",
    );
    let copy = dir.join("copy");
    let missing = || {
        git(
            &copy,
            &["rev-list", "--objects", "--missing=print", "HEAD"],
            b"",
        )
    };
    assert!(missing().lines().any(|line| line.starts_with('?')));
    assert!(blob::file_at(&copy, "file", Some("HEAD")).is_err());
    // With no checkout the index is empty. The staged deletion needs the blob.
    assert!(diff::diff_file(&copy, "file", true, None).is_err());
    assert!(diff::diff_file_range(&copy, "file", "HEAD^", Some("HEAD"), None).is_err());
    assert!(missing().lines().any(|line| line.starts_with('?')));
    assert_eq!(git(&copy, &["cat-file", "blob", "HEAD:file"], b""), "base");
}
