#![cfg(unix)]
mod support;

use keepdeck_git::checkout::Checkout;
use keepdeck_git::reflog::{read, Error, Reason};
use keepdeck_git::spawns;
use std::fs;
use std::os::unix::fs::symlink;
use std::path::Path;
use std::sync::atomic::AtomicBool;
use support::git;

const MAIN: Option<&str> = Some("refs/heads/main");

fn commit(root: &Path, text: &str) -> String {
    fs::write(root.join("file"), text).unwrap();
    git(root, &["add", "file"], b"");
    git(root, &["commit", "-qm", text], b"");
    git(root, &["rev-parse", "HEAD"], b"")
}

#[test]
fn first_reset_after_expiry_keeps_the_old_tip_even_after_pruning() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    git(
        root,
        &["init", "-qb", "main", "--object-format=sha256"],
        b"",
    );
    let base = commit(root, "first");
    let tip = commit(root, "second");
    git(root, &["reflog", "expire", "--expire=all", "--all"], b"");
    git(root, &["reset", "--soft", &base], b"");
    fs::write(root.join("file"), "unstaged").unwrap();
    let checkout = Checkout::open(root).unwrap();
    let log = root.join(".git/logs/refs/heads/main");
    let index = root.join(".git/index");
    let before = fs::read(&index).unwrap();
    let original = fs::read(&log).unwrap();
    let flag = AtomicBool::new(false);
    let page = read(&checkout, MAIN, &flag).unwrap();
    assert!(!page.truncated);
    assert_eq!(page.entries.len(), 1);
    let reset = &page.entries[0];
    assert_eq!(reset.oid, base);
    assert_eq!(reset.previous.as_ref(), Some(&tip));
    assert!(reset.previous_available && reset.available);
    assert_eq!(reset.reason, Reason::Reset);
    assert_eq!(reset.author.as_deref(), Some("Test"));
    assert!(reset.timestamp > 0);
    assert_eq!(read(&checkout, None, &flag).unwrap(), page);

    // Expiry can leave just the removal side of a rename.
    let zero = "0".repeat(base.len());
    let removal = std::str::from_utf8(&original).unwrap().replace(&base, &zero);
    let head_log = root.join(".git/logs/HEAD");
    fs::write(&head_log, &removal).unwrap();
    let row = &read(&checkout, None, &flag).unwrap().entries[0];
    assert_eq!(row.previous.as_ref(), Some(&tip));
    assert!(row.previous_available && !row.available);
    assert_eq!(row.oid, zero);
    fs::write(&head_log, removal.replace(&tip, &zero)).unwrap();
    assert_eq!(read(&checkout, None, &flag), Err(Error::Unavailable));

    fs::remove_file(root.join(".git/objects").join(&tip[..2]).join(&tip[2..])).unwrap();
    let missing = read(&checkout, MAIN, &flag).unwrap();
    assert_eq!(missing.entries[0].previous.as_ref(), Some(&tip));
    assert!(!missing.entries[0].previous_available && missing.entries[0].available);
    assert_eq!(git(root, &["rev-parse", "HEAD"], b""), base);
    assert_eq!(fs::read(index).unwrap(), before);
    assert_eq!(fs::read(log).unwrap(), original);
    assert_eq!(fs::read(root.join("file")).unwrap(), b"unstaged");
}

#[test]
fn head_is_private_branches_are_shared_and_messages_and_mail_stay_local() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    git(root, &["init", "-qb", "main"], b"");
    let base = commit(root, "https://name:secret@example.invalid/repo");
    git(
        root,
        &["worktree", "add", "-qb", "nested/topic", "linked"],
        b"",
    );
    let linked = root.join("linked");
    let tip = commit(&linked, "private subject");
    let main = Checkout::open(root).unwrap();
    let other = Checkout::open(&linked).unwrap();
    let flag = AtomicBool::new(false);
    let topic = read(&main, Some("refs/heads/nested/topic"), &flag).unwrap();
    let local = read(&other, None, &flag).unwrap();
    assert_eq!(local.entries[0].oid, tip);
    assert_eq!(local.entries[0].reason, Reason::Commit);
    assert_eq!(topic.entries[0], local.entries[0]);
    let first = read(&other, MAIN, &flag).unwrap();
    assert_eq!(first, read(&main, None, &flag).unwrap());
    assert_eq!(first.entries[0].oid, base);
    assert_eq!(first.entries[0].previous, None);
    assert!(!first.entries[0].previous_available);
    git(
        root,
        &[
            "-c",
            "user.name=token_123",
            "update-ref",
            "-m",
            "fetch https://name:secret@example.invalid: forced-update",
            "refs/heads/main",
            &tip,
        ],
        b"",
    );
    let moved = read(&other, MAIN, &flag).unwrap();
    assert_eq!(moved.entries[0].author, None);
    assert_eq!(moved.entries[0].reason, Reason::Fetch);
    let shown = format!("{moved:?}{local:?}");
    for private in ["token", "example.invalid", "subject", "secret"] {
        assert!(!shown.contains(private));
    }
}

#[test]
fn both_limits_keep_only_complete_newest_rows_and_batch_the_commit_checks() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    git(root, &["init", "-qb", "main"], b"");
    let base = commit(root, "first");
    let tip = commit(root, "second");
    let checkout = Checkout::open(root).unwrap();
    let log = root.join(".git/logs/HEAD");
    let original = fs::read_to_string(&log).unwrap();
    let flag = AtomicBool::new(false);
    fs::write(&log, original.repeat(51)).unwrap();
    let before = spawns();
    let page = read(&checkout, None, &flag).unwrap();
    assert!(page.truncated);
    assert_eq!(page.entries.len(), 100);
    assert!(spawns() - before <= 4);
    assert_eq!(page.entries[0].oid, tip);
    assert_eq!(page.entries[99].oid, base);

    let tree = support::tree(root, &[]);
    let line = original.lines().last().unwrap().replace(&tip, &tree);
    fs::write(&log, format!("{}\n{line}\n", "x".repeat(300_000))).unwrap();
    let page = read(&checkout, None, &flag).unwrap();
    assert!(page.truncated);
    assert_eq!(page.entries.len(), 1);
    assert_eq!(page.entries[0].oid, tree);
    assert!(!page.entries[0].available && page.entries[0].previous_available);
}

#[test]
fn missing_is_empty_but_invalid_names_links_and_incomplete_writes_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    git(root, &["init", "-qb", "main"], b"");
    let checkout = Checkout::open(root).unwrap();
    let flag = AtomicBool::new(false);
    assert!(read(&checkout, None, &flag).unwrap().entries.is_empty());
    assert_eq!(
        read(&checkout, MAIN, &AtomicBool::new(true)),
        Err(Error::Cancelled)
    );
    for name in [
        "HEAD",
        "refs/tags/foo",
        "refs/heads/../../HEAD",
        "refs/heads/main@{1}",
    ] {
        assert_eq!(read(&checkout, Some(name), &flag), Err(Error::Invalid));
    }
    commit(root, "first");
    let logs = root.join(".git/logs");
    fs::rename(logs.join("refs"), logs.join("saved")).unwrap();
    symlink("saved", logs.join("refs")).unwrap();
    assert_eq!(read(&checkout, MAIN, &flag), Err(Error::Unavailable));
    fs::write(logs.join("HEAD"), "partial").unwrap();
    assert_eq!(read(&checkout, None, &flag), Err(Error::Changed));
    fs::write(logs.join("HEAD"), "partial\n").unwrap();
    assert_eq!(read(&checkout, None, &flag), Err(Error::Unavailable));
}
