//! The Git reads exposed to plugins must not run configured programs or
//! acquire missing objects. Only the test controls run unrestricted Git.
#![cfg(unix)]
mod support;

use keepdeck_git::{blob, diff, log, repo};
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
    assert!(diff::diff_file_range(&copy, "file", "HEAD^", Some("HEAD"), None).is_err());
    assert!(missing().lines().any(|line| line.starts_with('?')));
    assert_eq!(git(&copy, &["cat-file", "blob", "HEAD:file"], b""), "base");
}
