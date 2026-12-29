//! Integration tests for the repo helpers around HEAD — a real `git` against
//! throwaway repositories in the states a changes view meets: unborn,
//! on a branch, detached.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use keepdeck_git::repo;

static COUNTER: AtomicU64 = AtomicU64::new(0);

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

fn git(dir: &Path, args: &[&str]) {
    let status = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .status()
        .expect("run git");
    assert!(status.success(), "git {args:?} failed in {}", dir.display());
}

/// `git init` and nothing else: HEAD names a branch no commit sits behind.
fn init_unborn() -> PathBuf {
    let dir = unique_dir("unborn");
    git(&dir, &["init", "-q", "-b", "main"]);
    git(&dir, &["config", "user.email", "test@keepdeck.ai"]);
    git(&dir, &["config", "user.name", "KeepDeck Test"]);
    // The machine's global excludes must not reach into the stand.
    git(&dir, &["config", "core.excludesfile", ""]);
    dir
}

fn commit_readme(dir: &Path) {
    fs::write(dir.join("README.md"), "hello\n").unwrap();
    git(dir, &["add", "."]);
    git(dir, &["commit", "-q", "-m", "init"]);
}

#[test]
fn an_unborn_branch_has_a_name_and_no_commit() {
    let dir = init_unborn();

    assert_eq!(repo::current_branch(&dir).unwrap().as_deref(), Some("main"));
    assert_eq!(repo::head_commit(&dir).unwrap(), None);
    assert!(repo::list_branches(&dir).unwrap().is_empty());
    // The strict resolver still refuses: for a caller naming a revision, an
    // absent one is an error.
    assert!(repo::resolve_commit(&dir, "HEAD").is_err());

    fs::remove_dir_all(&dir).ok();
}

#[test]
fn the_branch_listing_stops_at_its_cap_in_refname_order() {
    let dir = init_unborn();
    commit_readme(&dir);
    git(&dir, &["branch", "a-first"]);
    git(&dir, &["branch", "b-second"]);
    git(&dir, &["branch", "c-third"]);

    let all = repo::list_branches(&dir).unwrap();
    assert_eq!(all, vec!["a-first", "b-second", "c-third", "main"]);
    let capped = repo::list_branches_up_to(&dir, 2).unwrap();
    assert_eq!(capped, vec!["a-first", "b-second"]);

    fs::remove_dir_all(&dir).ok();
}

#[test]
fn ignore_rules_are_read_the_way_status_reads_them() {
    let dir = init_unborn();
    commit_readme(&dir);
    fs::write(dir.join(".gitignore"), "target/\n*.log\n").unwrap();
    fs::create_dir_all(dir.join("target")).unwrap();
    fs::create_dir_all(dir.join("src")).unwrap();
    fs::write(dir.join("target/keep.txt"), "kept\n").unwrap();

    assert!(repo::is_ignored(&dir, "target").unwrap());
    assert!(repo::is_ignored(&dir, "target/out.o").unwrap());
    assert!(repo::is_ignored(&dir, "build.log").unwrap());
    assert!(!repo::is_ignored(&dir, "src").unwrap());
    // A tracked file is never ignored, whatever the pattern says.
    assert!(!repo::is_ignored(&dir, "README.md").unwrap());

    assert!(!repo::has_tracked_files(&dir, "target").unwrap());
    git(&dir, &["add", "-f", "target/keep.txt"]);
    assert!(repo::has_tracked_files(&dir, "target").unwrap());
    assert!(repo::has_tracked_files(&dir, "README.md").unwrap());
    assert!(!repo::has_tracked_files(&dir, "src").unwrap());

    fs::remove_dir_all(&dir).ok();
}

#[test]
fn reading_head_does_not_fetch_a_promised_commit() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    git(dir, &["init", "-q", "-b", "main", "origin"]);
    let origin = dir.join("origin");
    git(
        &origin,
        &[
            "-c",
            "user.name=Test",
            "-c",
            "user.email=t@example.invalid",
            "commit",
            "-q",
            "--allow-empty",
            "-m",
            "seed",
        ],
    );
    git(&origin, &["config", "uploadpack.allowFilter", "true"]);
    git(dir, &["clone", "-q", "--no-local", "origin", "copy"]);
    let copy = dir.join("copy");
    git(&copy, &["config", "core.repositoryFormatVersion", "1"]);
    git(&copy, &["config", "extensions.partialClone", "origin"]);
    git(&copy, &["config", "remote.origin.promisor", "true"]);
    git(
        &copy,
        &["config", "remote.origin.partialCloneFilter", "blob:none"],
    );
    // Keep the ref and a reachable local remote, but remove the local objects.
    let objects = copy.join(".git/objects");
    fs::rename(&objects, dir.join("held")).unwrap();
    fs::create_dir(&objects).unwrap();

    assert!(repo::head_commit(&copy).is_err());
    assert!(fs::read_dir(objects).unwrap().next().is_none());
}

#[test]
fn a_missing_commit_object_does_not_make_the_repository_unborn() {
    let dir = init_unborn();
    commit_readme(&dir);
    let head = repo::head_commit(&dir).unwrap().unwrap();
    let object = dir.join(".git/objects").join(&head[..2]).join(&head[2..]);
    fs::rename(object, dir.join("held")).unwrap();
    assert!(repo::head_commit(&dir).is_err());
    fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_branch_and_a_detached_head_read_as_themselves() {
    let dir = init_unborn();
    commit_readme(&dir);

    assert_eq!(repo::current_branch(&dir).unwrap().as_deref(), Some("main"));
    let head = repo::head_commit(&dir).unwrap().expect("a commit behind HEAD");
    assert_eq!(head, repo::resolve_commit(&dir, "HEAD").unwrap());

    git(&dir, &["checkout", "-q", "--detach"]);
    assert_eq!(repo::current_branch(&dir).unwrap(), None);
    assert_eq!(repo::head_commit(&dir).unwrap().as_deref(), Some(head.as_str()));

    fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_ref_is_created_where_none_is_and_never_moved_once_there() {
    let dir = init_unborn();
    commit_readme(&dir);
    let first = repo::resolve_commit(&dir, "HEAD").unwrap();
    git(&dir, &["commit", "-q", "--allow-empty", "-m", "next"]);
    let next = repo::resolve_commit(&dir, "HEAD").unwrap();

    repo::create_ref(&dir, "refs/tags/kept", &first).expect("created");
    assert_eq!(repo::resolve_commit(&dir, "refs/tags/kept").unwrap(), first);

    assert!(repo::create_ref(&dir, "refs/tags/kept", &next).is_err());
    assert_eq!(repo::resolve_commit(&dir, "refs/tags/kept").unwrap(), first);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn the_reference_snapshot_distinguishes_same_named_tags_tracking_and_local_heads() {
    for format in ["sha1", "sha256"] {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        git(dir, &["init", "-q", "-b", "main", &format!("--object-format={format}")]);
        assert!(keepdeck_git::refs::read(dir).unwrap().is_empty());
        git(dir, &["config", "user.email", "test@example.invalid"]);
        git(dir, &["config", "user.name", "Ref test"]);
        commit_readme(dir);
        git(dir, &["remote", "add", "origin", "."]);
        git(dir, &["update-ref", "refs/remotes/origin/main", "HEAD"]);
        git(dir, &["branch", "--set-upstream-to=origin/main", "main"]);
        git(dir, &["symbolic-ref", "refs/remotes/origin/HEAD", "refs/remotes/origin/main"]);
        git(dir, &["tag", "-a", "main", "-m", "annotated"]);
        git(dir, &["update-ref", "refs/private/hidden", "HEAD"]);
        let refs = keepdeck_git::refs::read(dir).unwrap();
        assert_eq!(refs.len(), 4);
        assert_eq!(refs[0].name, b"refs/heads/main");
        assert_eq!(refs[0].upstream.as_deref(), Some(&b"refs/remotes/origin/main"[..]));
        assert_eq!(refs[1].name, b"refs/remotes/origin/HEAD");
        assert_eq!(refs[1].symbolic.as_deref(), Some(&b"refs/remotes/origin/main"[..]));
        assert_eq!(refs[2].name, b"refs/remotes/origin/main");
        assert_eq!(refs[0].oid, refs[2].oid);
        assert_eq!(refs[0].oid.len(), if format == "sha1" { 40 } else { 64 });
        assert_eq!(refs[3].name, b"refs/tags/main");
        assert_ne!(refs[3].oid, refs[0].oid);
        git(dir, &["commit", "-q", "--allow-empty", "-m", "branch advanced"]);
        let tip = repo::resolve_commit(dir, "HEAD").unwrap();
        git(dir, &["checkout", "-q", "--detach", "refs/tags/main"]);
        assert_ne!(repo::resolve_commit(dir, "HEAD").unwrap(), tip);
        let choices = repo::list_branches(dir).unwrap();
        assert_eq!(choices.len(), 1);
        assert_eq!(repo::resolve_commit(dir, &choices[0]).unwrap(), tip);
        assert_eq!(
            repo::local_branch_ref(dir, &choices[0]).unwrap().as_deref(),
            Some("refs/heads/main")
        );
        assert!(repo::list_branches_up_to(dir, 0).unwrap().is_empty());
        git(dir, &["update-ref", "-d", "refs/remotes/origin/main"]);
        let removed = keepdeck_git::refs::read(dir).unwrap();
        assert_eq!(removed[0].upstream, refs[0].upstream);
    }
}
