use super::*;
use crate::support::git;
use std::fs;

fn change(dir: &Path, file: &str, text: &str) -> String {
    fs::write(dir.join(file), text).unwrap();
    git(dir, &["add", file], b"");
    git(dir, &["commit", "-qm", text], b"");
    git(dir, &["rev-parse", "HEAD"], b"")
}

fn fixture(dir: &Path) -> (Checkout, String, String, String, String) {
    git(dir, &["init", "-qb", "main"], b"");
    git(dir, &["config", "user.name", "Writer"], b"");
    git(
        dir,
        &["config", "user.email", "writer@example.invalid"],
        b"",
    );
    git(dir, &["config", "core.editor", "touch editor-ran"], b"");
    fs::write(dir.join("keep"), "keep").unwrap();
    git(dir, &["add", "keep"], b"");
    let base = change(dir, "one", "base");
    let a = change(dir, "one", "A");
    let b = change(dir, "two", "B");
    let c = change(dir, "one", "C");
    (Checkout::open(dir).unwrap(), base, a, b, c)
}

#[test]
fn reordered_groups_keep_their_parent_tree_author_and_literal_message() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let (checkout, base, a, b, c) = fixture(root);
    let replay = Replay {
        checkout: &checkout,
        branch: "main",
        original: &c,
    };
    let version = snapshot::read_for_index(&checkout).unwrap().version;
    replay
        .prepare(&version, &base, &[a.clone(), b.clone(), c.clone()])
        .unwrap();
    let start = replay.detach(&version, &base).unwrap();
    let next = replay.apply(&start, &b).unwrap().unwrap();
    let first = replay.commit(&next, &b, "B\n").unwrap();
    let second = replay.apply(&first, &a).unwrap().unwrap();
    let last = replay.apply(&second, &c).unwrap().unwrap();
    let msg = "A and C\n\nexec touch injected\n";
    let ready = replay.commit(&last, &a, msg).unwrap();
    assert_eq!(git(root, &["rev-parse", "main"], b""), c);
    replay.publish(&ready).unwrap();
    assert_eq!(git(root, &["symbolic-ref", "HEAD"], b""), "refs/heads/main");
    assert_eq!(git(root, &["rev-parse", "main^"], b""), first.tip);
    assert_eq!(git(root, &["rev-parse", "main^^"], b""), base);
    assert_eq!(
        git(root, &["rev-parse", "main^{tree}"], b""),
        git(root, &["rev-parse", &format!("{c}^{{tree}}")], b"")
    );
    assert_eq!(
        git(root, &["log", "-1", "--format=%an %cn %B"], b""),
        format!("Test Writer {}", msg.trim())
    );
    assert!(!root.join("injected").exists() && !root.join("editor-ran").exists());
}

#[test]
fn abort_restores_only_the_recorded_conflict_and_rejects_an_external_todo() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let (checkout, base, _, _, c) = fixture(root);
    let replay = Replay {
        checkout: &checkout,
        branch: "main",
        original: &c,
    };
    let version = snapshot::read_for_index(&checkout).unwrap().version;
    let start = replay.detach(&version, &base).unwrap();
    let stop = replay.apply(&start, &c).unwrap().unwrap();
    assert!(stop.conflict);
    let foreign = root.join(".git/rebase-merge");
    fs::create_dir(&foreign).unwrap();
    fs::write(foreign.join("git-rebase-todo"), "exec touch injected\n").unwrap();
    assert!(replay.restore(&stop, stop.proof).is_err());
    assert!(!root.join("injected").exists());
    fs::remove_dir_all(foreign).unwrap();
    replay.restore(&stop, stop.proof).unwrap();
    assert_eq!(fs::read_to_string(root.join("one")).unwrap(), "C");
    assert_eq!(git(root, &["symbolic-ref", "HEAD"], b""), "refs/heads/main");
    assert_eq!(git(root, &["rev-parse", "HEAD@{0}"], b""), c);
    assert_eq!(git(root, &["rev-parse", "HEAD@{1}"], b""), base);
}

#[test]
fn a_refreshed_conflict_cannot_restore_an_unrelated_deleted_file() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let (checkout, base, _, _, c) = fixture(root);
    let replay = Replay {
        checkout: &checkout,
        branch: "main",
        original: &c,
    };
    let version = snapshot::read_for_index(&checkout).unwrap().version;
    let start = replay.detach(&version, &base).unwrap();
    let stop = replay.apply(&start, &c).unwrap().unwrap();
    assert!(stop.conflict);
    fs::remove_file(root.join("keep")).unwrap();
    let refreshed = replay.observe(&base).unwrap();
    assert_eq!(replay.restore(&refreshed, stop.proof), Err(Changed));
    assert!(!root.join("keep").exists());
    assert_eq!(git(root, &["rev-parse", "HEAD"], b""), base);
    assert!(replay.observe(&base).unwrap().conflict);
}

#[test]
fn moved_branch_and_worktree_edits_are_never_reset() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let (checkout, base, a, _, c) = fixture(root);
    let replay = Replay {
        checkout: &checkout,
        branch: "main",
        original: &c,
    };
    let version = snapshot::read_for_index(&checkout).unwrap().version;
    let start = replay.detach(&version, &base).unwrap();
    let stop = replay.apply(&start, &a).unwrap().unwrap();
    fs::write(root.join("one"), "mine").unwrap();
    assert!(replay.restore(&stop, stop.proof).is_err());
    git(root, &["update-ref", "refs/heads/main", &a], b"");
    assert!(replay.observe(&base).is_err());
    assert_eq!(fs::read_to_string(root.join("one")).unwrap(), "mine");
}
