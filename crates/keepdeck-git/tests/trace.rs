#![cfg(unix)]
mod support;

use keepdeck_git::{graph::trace, layout};
use std::fs;
use std::sync::atomic::AtomicBool;
use support::git;

#[test]
fn the_selected_revision_survives_rename_deletion_and_worktree_edits() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let run = |args: &[&str]| git(root, args, b"");
    run(&["init", "-q"]);
    fs::write(root.join("old"), "a\nb\nc\n").unwrap();
    run(&["add", "old"]);
    run(&["commit", "-qm", "root"]);
    let first = run(&["rev-parse", "HEAD"]);
    fs::create_dir(root.join("dir")).unwrap();
    fs::write(root.join("dir/a"), "one").unwrap();
    fs::write(root.join("dir/b"), "two").unwrap();
    run(&["add", "dir"]);
    run(&["mv", "old", "new"]);
    run(&["commit", "-qm", "move"]);
    let moved = run(&["rev-parse", "HEAD"]);
    fs::write(root.join("new"), "a\nnew\nc\n").unwrap();
    run(&["commit", "-qam", "edit"]);
    let edited = run(&["rev-parse", "HEAD"]);
    run(&["rm", "new"]);
    run(&["commit", "-qm", "delete"]);
    let deleted = run(&["rev-parse", "HEAD"]);

    fs::write(root.join("new"), "uncommitted").unwrap();
    fs::write(root.join(".mailmap"), "Wrong <test@example.invalid>\n").unwrap();
    fs::create_dir_all(root.join(".git/info")).unwrap();
    fs::write(root.join(".git/info/attributes"), "* diff=custom\n").unwrap();
    let marker = root.join("ran");
    let script = format!("touch '{}'", marker.display());
    for key in ["diff.custom.textconv", "diff.external", "core.fsmonitor"] {
        run(&["config", key, &script]);
    }
    run(&["config", "log.mailmap", "true"]);
    let ignored = root.join("ignored");
    fs::write(&ignored, format!("{edited}\n")).unwrap();
    run(&["config", "blame.ignoreRevsFile", ignored.to_str().unwrap()]);
    let repo = layout::discover(root).unwrap();
    let stop = AtomicBool::new(false);
    let history = |oid: &str, offset| trace::history(&repo, oid, b"new", offset, &stop).unwrap();
    let page = history(&deleted, 0);
    assert_eq!(
        page.rows.iter().map(|r| &r.commit.sha).collect::<Vec<_>>(),
        [&deleted, &edited, &moved, &first]
    );
    assert!(!page.has_more);
    assert_eq!(history(&edited, 2).rows[0].commit.sha, first);
    let blame = trace::blame(&repo, &edited, b"new", 0, &stop).unwrap();
    assert_eq!(blame.lines, [0, 1, 0]);
    assert_eq!(blame.rows[0].commit.sha, first);
    assert_eq!(blame.rows[1].commit.sha, edited);
    assert_eq!(blame.rows[1].parents, [moved]);
    assert!(blame.rows.iter().all(|row| row.commit.author == "Test"));
    assert!(!marker.exists());
    // At the selected commit this is a directory, even if a worktree
    // file now occupies its name. A missing entry above remains traceable.
    fs::remove_dir_all(root.join("dir")).unwrap();
    fs::write(root.join("dir"), "now a file").unwrap();
    assert!(trace::history(&repo, &deleted, b"dir", 0, &stop).is_err());
    assert!(trace::blame(&repo, &deleted, b"new", 0, &stop).is_err());
    assert!(trace::history(&repo, "HEAD", b"new", 0, &stop).is_err());
    assert!(trace::history(&repo, &edited, b"../new", 0, &stop).is_err());
    assert!(trace::history(&repo, &edited, b"new", 0, &AtomicBool::new(true)).is_err());
}

#[test]
fn a_merge_deletion_can_trace_the_second_parents_file() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let run = |args: &[&str]| git(root, args, b"");
    run(&["init", "-qb", "main"]);
    run(&["commit", "--allow-empty", "-qm", "root"]);
    run(&["switch", "-qc", "other"]);
    fs::write(root.join("gone"), "second parent\n").unwrap();
    run(&["add", "gone"]);
    run(&["commit", "-qm", "add-gone"]);
    let added = run(&["rev-parse", "HEAD"]);
    run(&["switch", "main"]);
    run(&["merge", "--no-ff", "-s", "ours", "-m", "merge", "other"]);
    let parent = run(&["rev-parse", "HEAD^2"]);
    assert_eq!(run(&["diff", "--name-status", &parent, "HEAD"]), "D\tgone");
    let repo = layout::discover(root).unwrap();
    let stop = AtomicBool::new(false);
    let history = trace::history(&repo, &parent, b"gone", 0, &stop).unwrap();
    assert_eq!(history.rows.len(), 1);
    assert_eq!(history.rows[0].commit.sha, added);
    let blame = trace::blame(&repo, &parent, b"gone", 0, &stop).unwrap();
    assert_eq!(blame.rows[0].commit.sha, added);
}

#[test]
fn raw_path_and_line_numbers_are_literal_across_pages() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    git(root, &["init", "-q"], b"");
    let blob = git(
        root,
        &["hash-object", "-w", "--stdin"],
        "a\n".repeat(130).as_bytes(),
    );
    let name = b":* \xff\n";
    let tree = support::tree(root, &[("100644 blob", &blob, name)]);
    let id = git(root, &["commit-tree", &tree], b"new file");
    let repo = layout::discover(root).unwrap();
    let stop = AtomicBool::new(false);
    assert_eq!(
        trace::history(&repo, &id, name, 0, &stop)
            .unwrap()
            .rows
            .len(),
        1
    );
    let first = trace::blame(&repo, &id, name, 0, &stop).unwrap();
    assert!(first.has_more);
    assert_eq!(first.lines, vec![0; 128]);
    let last = trace::blame(&repo, &id, name, 128, &stop).unwrap();
    assert_eq!(last.lines, [0, 0]);
    assert!(!last.has_more);
    assert_eq!(last.rows[0].commit.sha, id);
}
