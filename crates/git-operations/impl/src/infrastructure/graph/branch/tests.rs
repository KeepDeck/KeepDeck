use super::*;
use crate::domain::wire::GitHistoryBase;
use crate::infrastructure::{snapshot, tests::git};
use keepdeck_git::worktree_base::{BASE_AT_CREATION_REF, MANAGED_BRANCH_REF};
use std::path::Path;
use std::sync::Arc;

fn capture(dir: &Path) -> (Pin, Arc<Tips>) {
    let pin = Pin::default();
    pin.checkout.set(Checkout::open(dir).unwrap()).unwrap();
    snapshot::read(&pin, None, "scope".into(), true, None).unwrap();
    let tips = pin.prepared.lock().unwrap().clone().unwrap();
    (pin, tips)
}

fn named(head: &str, name: &str, oid: &str) -> GitBranchTarget {
    GitBranchTarget {
        head: head.into(),
        base: GitHistoryBase::Ref {
            name: name.as_bytes().to_vec().into(),
            oid: oid.into(),
        },
    }
}

fn commit(head: &str, oid: &str) -> GitBranchTarget {
    GitBranchTarget {
        head: head.into(),
        base: GitHistoryBase::Commit { oid: oid.into() },
    }
}

#[test]
fn summary_rechecks_head_attachment_and_exact_refs_against_the_accepted_graph() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let run = |args: &[&str]| git(dir, args, b"");
    run(&["init", "-q", "-b", "main"]);
    let tree = run(&["mktree"]);
    let root = run(&["commit-tree", &tree, "-m", "root"]);
    let head = run(&["commit-tree", &tree, "-p", &root, "-m", "work"]);
    let hidden = run(&["commit-tree", &tree, "-m", "private"]);
    let remote = "refs/remotes/origin/trunk";
    run(&["update-ref", "HEAD", &head]);
    run(&["branch", "other", &head]);
    run(&["update-ref", remote, &root]);
    run(&["tag", "-am", "base", "trunk", &root]);
    let tag = run(&["rev-parse", "refs/tags/trunk"]);
    let (pin, tips) = capture(dir);
    let read = |t| summary(&pin, &tips, "scope".into(), t, &AtomicBool::new(false));
    let target = named(&head, remote, &root);
    let result = read(target.clone()).unwrap();
    assert_eq!((result.head_only, result.base_only), (1, 0));
    assert_eq!(
        result.merge_base,
        GitMergeBase::Unique { oid: root.clone() }
    );
    assert!(!result.shallow);
    run(&["branch", "later", &hidden]);
    for stale in [
        named(&root, remote, &root),
        named(&head, remote, &head),
        named(&head, "origin/trunk", &root),
        named(&head, "refs/tags/trunk", &tag),
        named(&head, "refs/heads/later", &hidden),
        commit(&head, &hidden),
        commit(&head, &tree),
        commit(&head, &tag),
        commit(&head, "HEAD"),
    ] {
        assert_eq!(read(stale), Err(GitFailure::Stale));
    }
    run(&["update-ref", remote, &head]);
    assert_eq!(read(target.clone()), Err(GitFailure::Stale));
    run(&["update-ref", remote, &root]);
    run(&["symbolic-ref", "HEAD", "refs/heads/other"]);
    assert_eq!(read(target), Err(GitFailure::Stale));
}

#[test]
fn a_private_creation_commit_is_bound_to_its_managed_branch_and_shallow_boundary() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let run = |args: &[&str]| git(dir, args, b"");
    run(&["init", "-q", "-b", "main"]);
    let tree = run(&["mktree"]);
    let root = run(&["commit-tree", &tree, "-m", "before"]);
    let head = run(&["commit-tree", &tree, "-p", &root, "-m", "after"]);
    run(&["update-ref", "HEAD", &head]);
    run(&["branch", "other", &head]);
    run(&["symbolic-ref", MANAGED_BRANCH_REF, "refs/heads/main"]);
    run(&["update-ref", BASE_AT_CREATION_REF, &root]);
    let shallow = dir.join(".git/shallow");
    std::fs::write(&shallow, format!("{head}\n")).unwrap();
    let (pin, tips) = capture(dir);
    let read = || {
        summary(
            &pin,
            &tips,
            "scope".into(),
            commit(&head, &root),
            &AtomicBool::new(false),
        )
    };
    let result = read().unwrap();
    assert!(result.shallow);
    assert_eq!(result.merge_base, GitMergeBase::None);
    run(&["symbolic-ref", MANAGED_BRANCH_REF, "refs/heads/other"]);
    assert_eq!(read(), Err(GitFailure::Stale));
    run(&["symbolic-ref", MANAGED_BRANCH_REF, "refs/heads/main"]);
    run(&["update-ref", BASE_AT_CREATION_REF, &head]);
    assert_eq!(read(), Err(GitFailure::Stale));
    run(&["update-ref", BASE_AT_CREATION_REF, &root]);
    std::fs::remove_file(shallow).unwrap();
    assert_eq!(read(), Err(GitFailure::Stale));
}
