#![cfg(unix)]

use keepdeck_git::checkout::Checkout;
use keepdeck_git::operation::{read, Operation, Progress, RebaseBackend};
use keepdeck_git::snapshot;
use keepdeck_git::status::StatusKind;
use std::fs;
use std::os::unix::fs::symlink;
use std::path::Path;
use std::process::{Command, Output};
use tempfile::{tempdir, TempDir};

fn run(dir: &Path, args: &[&str]) -> Output {
    Command::new("git")
        .current_dir(dir)
        .env_clear()
        .env("PATH", keepdeck_env::augmented_path())
        .env("HOME", dir)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_TEMPLATE_DIR", "")
        .env("GIT_EDITOR", "true")
        .args([
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.invalid",
        ])
        .args(args)
        .output()
        .unwrap()
}

fn git(dir: &Path, args: &[&str]) -> String {
    let output = run(dir, args);
    assert!(
        output.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout)
        .unwrap()
        .trim_end()
        .to_owned()
}

fn fresh() -> TempDir {
    let dir = tempdir().unwrap();
    git(dir.path(), &["init", "-q", "-b", "main"]);
    dir
}

fn diverge(repo: &Path) {
    fs::write(repo.join("file"), "base\n").unwrap();
    git(repo, &["add", "file"]);
    git(repo, &["commit", "-qm", "root"]);
    git(repo, &["checkout", "-qb", "side"]);
    fs::write(repo.join("file"), "theirs\n").unwrap();
    git(repo, &["commit", "-qam", "private title"]);
    git(repo, &["checkout", "-q", "main"]);
    fs::write(repo.join("file"), "ours\n").unwrap();
    git(repo, &["commit", "-qam", "ours"]);
}

fn conflict(repo: &Path, args: &[&str]) {
    assert!(!run(repo, args).status.success());
    assert!(!git(repo, &["ls-files", "-u"]).is_empty());
}

fn resolve(repo: &Path) {
    fs::write(repo.join("file"), "resolved\n").unwrap();
    git(repo, &["add", "file"]);
    assert!(git(repo, &["ls-files", "-u"]).is_empty());
}

#[test]
fn merge_belongs_only_to_the_linked_checkout_and_survives_add() {
    let dir = fresh();
    let repo = dir.path();
    diverge(repo);
    git(repo, &["worktree", "add", "-q", "--detach", "copy"]);
    let copy = repo.join("copy");
    let main = Checkout::open(repo).unwrap();
    let linked = Checkout::open(&copy).unwrap();
    conflict(&copy, &["merge", "side"]);
    let expected = Operation::Merge {
        heads: vec![git(repo, &["rev-parse", "side"])],
    };
    assert_eq!(read(&linked).unwrap(), expected);
    assert_eq!(read(&main).unwrap(), Operation::None);
    resolve(&copy);
    assert_eq!(read(&linked).unwrap(), expected);
    git(&copy, &["merge", "--abort"]);
    assert_eq!(read(&linked).unwrap(), Operation::None);
}

#[test]
fn only_this_merges_confirmed_resolutions_survive_reopening_without_a_status_row() {
    let dir = fresh();
    let repo = dir.path();
    let name = "first\tline\nx";
    git(repo, &["commit", "--allow-empty", "-qm", "root"]);
    git(repo, &["checkout", "-qb", "side"]);
    for path in [name, "second", "automatic"] {
        fs::write(repo.join(path), "theirs").unwrap();
    }
    git(repo, &["add", "."]);
    git(repo, &["commit", "-qm", "side"]);
    git(repo, &["checkout", "-q", "main"]);
    for path in [name, "second"] {
        fs::write(repo.join(path), "ours").unwrap();
    }
    git(repo, &["add", "."]);
    git(repo, &["commit", "-qm", "main"]);
    conflict(repo, &["merge", "side"]);
    let reopen = || snapshot::read(&Checkout::open(repo).unwrap(), true).unwrap();
    let unresolved = |view: &snapshot::Snapshot| {
        view.status
            .entries
            .iter()
            .filter(|e| matches!(e.kind, StatusKind::Unmerged(_)))
            .count()
    };
    let initial = reopen();
    assert_eq!(unresolved(&initial), 2);
    assert!(initial.resolved.is_empty());
    git(repo, &["checkout", "--ours", "--", name]);
    git(repo, &["add", "--", name]);
    let partial = reopen();
    assert_eq!(unresolved(&partial), 1);
    assert_eq!(partial.resolved, [name.as_bytes()]);
    assert!(partial
        .status
        .entries
        .iter()
        .all(|e| e.path.as_ref() != name.as_bytes()));
    assert!(partial
        .status
        .entries
        .iter()
        .any(|e| e.path.as_ref() == b"automatic" && e.staged == 'A'));

    // Keep the index, including its undo records, but replace the marker.
    let marker = repo.join(".git/MERGE_HEAD");
    let previous = fs::read(&marker).unwrap();
    fs::write(&marker, git(repo, &["rev-parse", "HEAD^"])).unwrap();
    assert!(reopen().resolved.is_empty());
    fs::write(&marker, previous).unwrap();
    git(repo, &["update-index", "--clear-resolve-undo"]);
    let cleared = reopen();
    assert_eq!(partial.status, cleared.status);
    assert!(cleared.resolved.is_empty());
    assert_ne!(partial.version, cleared.version);
}

#[test]
fn a_stopped_rebase_keeps_its_progress_independently_of_conflicts() {
    let dir = fresh();
    let repo = dir.path();
    git(repo, &["commit", "--allow-empty", "-qm", "root"]);
    git(repo, &["checkout", "-qb", "side"]);
    fs::write(repo.join("file"), "theirs").unwrap();
    git(repo, &["add", "file"]);
    git(repo, &["commit", "-qm", "theirs"]);
    let onto = git(repo, &["rev-parse", "HEAD"]);
    git(repo, &["checkout", "-q", "main"]);
    for path in ["clean", "file"] {
        fs::write(repo.join(path), "ours").unwrap();
        git(repo, &["add", path]);
        git(repo, &["commit", "-qm", path]);
    }
    let checkout = Checkout::open(repo).unwrap();
    let original = git(repo, &["rev-parse", "HEAD"]);
    for (flag, backend) in [
        ("--merge", RebaseBackend::Merge),
        ("--apply", RebaseBackend::Apply),
    ] {
        conflict(repo, &["rebase", flag, "side"]);
        let expected = Operation::Rebase {
            backend,
            progress: Progress { step: 2, total: 2 },
            head: Some(original.clone()),
            onto: Some(onto.clone()),
        };
        assert_ne!(git(repo, &["rev-parse", "HEAD"]), onto);
        assert_eq!(read(&checkout).unwrap(), expected);
        resolve(repo);
        assert_eq!(read(&checkout).unwrap(), expected);
        assert_eq!(snapshot::read(&checkout, true).unwrap().resolved, [b"file"]);
        git(repo, &["rebase", "--abort"]);
        assert_eq!(read(&checkout).unwrap(), Operation::None);
    }
}

#[test]
fn exact_root_refs_on_reftable_ignore_a_branch_of_the_same_name() {
    let dir = tempdir().unwrap();
    let repo = dir.path();
    let init = run(
        repo,
        &[
            "init",
            "-q",
            "-b",
            "main",
            "--ref-format=reftable",
            "--object-format=sha256",
        ],
    );
    if init.status.code() == Some(129) {
        return; // Git without the reftable option.
    }
    assert!(init.status.success());
    diverge(repo);
    let checkout = Checkout::open(repo).unwrap();
    git(repo, &["branch", "CHERRY_PICK_HEAD"]);
    assert_eq!(read(&checkout).unwrap(), Operation::None);
    conflict(repo, &["cherry-pick", "side"]);
    assert!(!checkout.layout().private.join("CHERRY_PICK_HEAD").exists());
    let head = git(repo, &["rev-parse", "side"]);
    assert_eq!(head.len(), 64);
    assert_eq!(
        read(&checkout).unwrap(),
        Operation::CherryPick {
            head: Some(head),
            sequenced: false
        }
    );
}

#[test]
fn a_series_does_not_infer_the_current_commit_from_todo() {
    let dir = fresh();
    let repo = dir.path();
    diverge(repo);
    git(repo, &["checkout", "-q", "side"]);
    git(repo, &["commit", "--allow-empty", "-qm", "second"]);
    git(repo, &["checkout", "-q", "main"]);
    let checkout = Checkout::open(repo).unwrap();
    git(repo, &["branch", "CHERRY_PICK_HEAD"]);
    assert_eq!(read(&checkout).unwrap(), Operation::None);
    conflict(repo, &["cherry-pick", "main..side"]);
    let head = git(repo, &["rev-parse", "side~1"]);
    assert_eq!(
        read(&checkout).unwrap(),
        Operation::CherryPick {
            head: Some(head),
            sequenced: true
        }
    );
    resolve(repo);
    git(repo, &["commit", "-qm", "manual"]);
    assert_eq!(
        read(&checkout).unwrap(),
        Operation::CherryPick {
            head: None,
            sequenced: true
        }
    );
}

#[test]
fn distinguishes_multiple_merge_heads_nested_operations_and_partial_markers() {
    let dir = fresh();
    let checkout = Checkout::open(dir.path()).unwrap();
    let private = &checkout.layout().private;
    let first = "a".repeat(40);
    let second = "b".repeat(40);
    fs::write(private.join("MERGE_MSG"), "private").unwrap();
    assert_eq!(read(&checkout).unwrap(), Operation::None);
    fs::write(private.join("MERGE_HEAD"), format!("{first}\n{second}\n")).unwrap();
    assert_eq!(
        read(&checkout).unwrap(),
        Operation::Merge {
            heads: vec![first, second]
        }
    );
    let rebase = private.join("rebase-merge");
    fs::create_dir(&rebase).unwrap();
    fs::write(rebase.join("msgnum"), "2\n").unwrap();
    fs::write(rebase.join("end"), "3\n").unwrap();
    assert_eq!(read(&checkout).unwrap(), Operation::Ambiguous);
    fs::remove_file(private.join("MERGE_HEAD")).unwrap();
    assert_eq!(
        read(&checkout).unwrap(),
        Operation::Rebase {
            backend: RebaseBackend::Merge,
            progress: Progress { step: 2, total: 3 },
            head: None,
            onto: None,
        }
    );
    for bad in ["0".repeat(40), "f".repeat(64), "HEAD".into()] {
        fs::write(rebase.join("onto"), bad).unwrap();
        assert!(matches!(
            read(&checkout).unwrap(),
            Operation::Rebase { onto: None, .. }
        ));
    }
    fs::write(rebase.join("end"), "1\n").unwrap();
    assert_eq!(read(&checkout).unwrap(), Operation::Incomplete);
    fs::remove_file(rebase.join("end")).unwrap();
    assert_eq!(read(&checkout).unwrap(), Operation::Incomplete);
}

#[test]
fn applying_is_not_rebasing_and_missing_or_both_flags_are_explicit() {
    let dir = fresh();
    let checkout = Checkout::open(dir.path()).unwrap();
    let apply = checkout.layout().private.join("rebase-apply");
    fs::create_dir(&apply).unwrap();
    fs::write(apply.join("next"), "1\n").unwrap();
    fs::write(apply.join("last"), "2\n").unwrap();
    assert_eq!(read(&checkout).unwrap(), Operation::Incomplete);
    fs::write(apply.join("applying"), "").unwrap();
    assert_eq!(
        read(&checkout).unwrap(),
        Operation::Am {
            progress: Progress { step: 1, total: 2 }
        }
    );
    fs::write(apply.join("rebasing"), "").unwrap();
    assert_eq!(read(&checkout).unwrap(), Operation::Ambiguous);
}

#[test]
fn refuses_symlinks_at_either_component_and_oversized_or_malformed_input() {
    let dir = fresh();
    let checkout = Checkout::open(dir.path()).unwrap();
    let private = &checkout.layout().private;
    let target = dir.path().join("outside");
    fs::write(&target, "a".repeat(40)).unwrap();
    let merge = private.join("MERGE_HEAD");
    symlink(&target, &merge).unwrap();
    assert!(read(&checkout).is_err());
    fs::remove_file(&merge).unwrap();
    fs::write(&merge, vec![b'a'; 65537]).unwrap();
    assert!(read(&checkout).is_err());
    fs::write(&merge, "private text").unwrap();
    assert_eq!(read(&checkout).unwrap(), Operation::Incomplete);
    fs::remove_file(&merge).unwrap();
    symlink(dir.path(), private.join("sequencer")).unwrap();
    assert!(read(&checkout).is_err());
}
