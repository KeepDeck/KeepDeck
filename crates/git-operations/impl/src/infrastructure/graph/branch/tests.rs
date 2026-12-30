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
fn branch_pages_and_text_share_the_same_exclusion_beyond_the_first_page() {
    use crate::domain::{wire::GitSearch, GRAPH_PAGE_SIZE};
    use crate::infrastructure::graph::{read, Walk};
    use std::fmt::Write;
    for format in ["sha1", "sha256"] {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let run = |args: &[&str]| git(dir, args, b"");
        run(&[
            "init",
            "-q",
            "-b",
            "main",
            &format!("--object-format={format}"),
        ]);
        let mut commits = String::new();
        for i in 0..=GRAPH_PAGE_SIZE + 1 {
            let message = if i < 2 { "needle" } else { "ordinary" };
            writeln!(
                commits,
                "commit refs/heads/main\ncommitter Test <t@example.invalid> {} +0000\ndata {}\n{message}\n",
                1700000000 + i,
                message.len(),
            ).unwrap();
        }
        git(dir, &["fast-import", "--quiet"], commits.as_bytes());
        let head = run(&["rev-parse", "HEAD"]);
        let root = run(&["rev-list", "--max-parents=0", "HEAD"]);
        let first = run(&["rev-parse", &format!("HEAD~{GRAPH_PAGE_SIZE}")]);
        let base = run(&["commit-tree", "HEAD^{tree}", "-p", &root, "-m", "needle"]);
        let name = "refs/heads/base";
        run(&["update-ref", name, &base]);
        let (pin, tips) = capture(dir);
        let target = named(&head, name, &base);
        let totals = summary(
            &pin,
            &tips,
            "scope".into(),
            target.clone(),
            &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!(
            (totals.head_only, totals.base_only),
            (GRAPH_PAGE_SIZE as u64 + 1, 1)
        );
        let page = |walk: &Walk, target: &GitBranchTarget, filter: Option<&str>| {
            read(
                &pin,
                &tips,
                &walk.shared,
                "scope".into(),
                Some(GitSearch::BranchRange {
                    target: target.clone(),
                    filter: filter.map(str::to_owned),
                }),
            )
        };
        let walk = Walk::default();
        let top = page(&walk, &target, None).unwrap();
        assert!(top.tag_range.is_none() && top.next.is_some());
        assert_eq!(top.rows.len(), GRAPH_PAGE_SIZE);
        assert_eq!(top.rows[0].oid, head);
        let last = page(&walk, &target, None).unwrap();
        assert!(last.next.is_none());
        assert_eq!((top.rows.len() + last.rows.len()) as u64, totals.head_only);
        assert_eq!(last.rows[0].oid, first);
        assert_eq!(last.rows[0].parents, std::slice::from_ref(&root));
        let hits = page(&Walk::default(), &target, Some("NeEdLe")).unwrap();
        assert_eq!(hits.rows, last.rows);
        assert!(hits.next.is_none());
        // A full SHA in the query is a text filter, never another start.
        assert!(page(&Walk::default(), &target, Some(&base))
            .unwrap()
            .rows
            .is_empty());
        let explicit = commit(&head, &root);
        assert_eq!(
            page(&Walk::default(), &explicit, Some("needle"))
                .unwrap()
                .rows,
            last.rows
        );
        for (reference, old) in [(name, &base), ("HEAD", &head)] {
            let walk = Walk::default();
            assert!(page(&walk, &target, None).unwrap().next.is_some());
            run(&["update-ref", reference, &root]);
            assert_eq!(page(&walk, &target, None), Err(GitFailure::Stale));
            run(&["update-ref", reference, old]);
        }
    }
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
