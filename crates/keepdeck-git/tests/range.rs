#![cfg(unix)]
mod support;
use keepdeck_git::{
    blob::Body,
    checkout::Checkout,
    compare::range::{prepare, Choice, Error},
    snapshot,
};
use std::{
    fs,
    os::unix::fs::{symlink, PermissionsExt},
    path::Path,
    sync::atomic::AtomicBool,
};
use support::{git, tree};

fn apply(dir: &Path, patch: &[u8], target: &str) {
    git(dir, &["apply", "--check", "--index", "-"], patch);
    git(dir, &["apply", "--index", "-"], patch);
    assert_eq!(git(dir, &["write-tree"], b""), target);
}

#[test]
fn export_rebuilds_the_selected_tree_in_an_empty_repository() {
    for format in ["sha1", "sha256"] {
        let src = tempfile::tempdir().unwrap();
        let dst = tempfile::tempdir().unwrap();
        let root = src.path();
        for dir in [root, dst.path()] {
            git(
                dir,
                &[
                    "init",
                    "-q",
                    "-b",
                    "main",
                    &format!("--object-format={format}"),
                ],
                b"",
            );
        }
        let run = |args: &[&str]| git(root, args, b"");
        fs::write(root.join("file"), b"\xff\r\nbefore").unwrap();
        fs::write(root.join("binary"), b"\0old").unwrap();
        fs::write(root.join("gone"), b"delete me").unwrap();
        fs::write(root.join("old"), b"renamed").unwrap();
        run(&["add", "."]);
        run(&["commit", "-qm", "root"]);
        let a = run(&["rev-parse", "HEAD"]);
        fs::write(root.join("binary"), b"\0new").unwrap();
        fs::write(root.join("file"), b"\xff\r\nafter").unwrap();
        fs::set_permissions(root.join("file"), fs::Permissions::from_mode(0o755)).unwrap();
        fs::remove_file(root.join("gone")).unwrap();
        fs::rename(root.join("old"), root.join("new name")).unwrap();
        symlink("file", root.join("link")).unwrap();
        run(&["add", "."]);
        run(&["commit", "-qm", "tip"]);
        let b = run(&["rev-parse", "HEAD"]);
        let obj = git(root, &["hash-object", "-w", "--stdin"], b"other");
        let other = tree(root, &[("100644 blob", &obj, b"other")]);
        let c = run(&["commit-tree", &other, "-p", &a]);
        let orphan = run(&["commit-tree", &other]);
        let first = run(&["commit-tree", &other, "-p", &b, "-p", &c]);
        let second = run(&["commit-tree", &other, "-p", &c, "-p", &b]);
        for (name, id) in [("first", &first), ("second", &second), ("other", &orphan)] {
            run(&["branch", name, id]);
        }
        let checkout = Checkout::open(root).unwrap();
        let graph = snapshot::read_for_index(&checkout)
            .unwrap()
            .graph_version
            .unwrap();
        let cancel = AtomicBool::new(false);
        let compare = |choice| prepare(&checkout, &graph, choice, &cancel);
        let root_diff = compare(Choice::Parent {
            commit: &a,
            parent: None,
        })
        .unwrap();
        apply(
            dst.path(),
            &root_diff.patch(&checkout, &cancel).unwrap(),
            &run(&["rev-parse", "HEAD~1^{tree}"]),
        );
        let base = compare(Choice::MergeBase {
            left: &c,
            right: &b,
        })
        .unwrap();
        assert_eq!(base.base(), a);
        let patch = base.patch(&checkout, &cancel).unwrap();
        assert!(patch.contains(&0xff));
        apply(dst.path(), &patch, &run(&["rev-parse", "HEAD^{tree}"]));
        let direct = compare(Choice::Direct {
            left: &b,
            right: &c,
        })
        .unwrap();
        assert_ne!(direct.entries(), base.entries());
        apply(
            dst.path(),
            &direct.patch(&checkout, &cancel).unwrap(),
            &other,
        );
        assert!(compare(Choice::Parent {
            commit: &b,
            parent: Some(&c)
        })
        .is_err());
        let merge = compare(Choice::Parent {
            commit: &second,
            parent: Some(&b),
        })
        .unwrap();
        assert_eq!(merge.entries(), direct.entries());
        assert_eq!(
            compare(Choice::MergeBase {
                left: &first,
                right: &second
            })
            .unwrap_err(),
            Error::MultipleBases
        );
        assert_eq!(
            compare(Choice::MergeBase {
                left: &b,
                right: &orphan
            })
            .unwrap_err(),
            Error::NoBase
        );
        assert!(compare(Choice::Direct {
            left: "HEAD",
            right: &a
        })
        .is_err());
        run(&["branch", "moved", &a]);
        assert_eq!(direct.patch(&checkout, &cancel), Err(Error::Stale));
    }
}

#[test]
fn working_export_is_private_and_requires_the_previewed_state() {
    let src = tempfile::tempdir().unwrap();
    let root = src.path();
    let run = |args: &[&str]| git(root, args, b"");
    run(&["init", "-q", "-b", "main"]);
    fs::write(root.join(".gitignore"), "ignored\n").unwrap();
    for path in ["both", "revived", "gone"] {
        fs::write(root.join(path), "old").unwrap();
    }
    run(&["add", "."]);
    run(&["commit", "-qm", "root"]);
    let head = run(&["rev-parse", "HEAD"]);
    fs::write(root.join("both"), "staged").unwrap();
    run(&["add", "both"]);
    run(&["rm", "-q", "revived"]);
    fs::write(root.join("both"), "working").unwrap();
    fs::write(root.join("revived"), "new").unwrap();
    fs::remove_file(root.join("gone")).unwrap();
    fs::write(root.join("new\nfile"), b"\0fresh").unwrap();
    fs::write(root.join("ignored"), "excluded").unwrap();
    let checkout = Checkout::open(root).unwrap();
    let snap = snapshot::read_for_index(&checkout).unwrap();
    let cancel = AtomicBool::new(false);
    let compare = |choice| {
        prepare(
            &checkout,
            snap.graph_version.as_ref().unwrap(),
            choice,
            &cancel,
        )
        .unwrap()
    };
    let before = || {
        (
            fs::read(root.join(".git/index")).unwrap(),
            run(&["count-objects", "-v"]),
        )
    };
    let state = before();
    let start = compare(Choice::Parent {
        commit: &head,
        parent: None,
    })
    .patch(&checkout, &cancel)
    .unwrap();
    for untracked in [false, true] {
        let range = compare(Choice::Working {
            left: &head,
            version: &snap.version,
            untracked,
        });
        let side = range
            .entries()
            .iter()
            .filter_map(|e| e.after.as_ref())
            .find(|s| s.path == b"both")
            .unwrap();
        assert_eq!(
            range.after(&checkout, side, &cancel).unwrap(),
            Body::Bytes(b"working".to_vec())
        );
        let patch = range.patch(&checkout, &cancel).unwrap();
        let dst = tempfile::tempdir().unwrap();
        let dir = dst.path();
        git(dir, &["init", "-q"], b"");
        git(dir, &["apply", "--index", "-"], &start);
        apply(dir, &patch, range.target());
        assert_eq!(fs::read(dir.join("both")).unwrap(), b"working");
        assert!(!dir.join("ignored").exists() && !dir.join("gone").exists());
        for path in ["revived", "new\nfile"] {
            assert_eq!(dir.join(path).exists(), untracked);
        }
        assert_eq!(before(), state);
        if untracked {
            fs::write(root.join("both"), "changed").unwrap();
            assert_eq!(range.patch(&checkout, &cancel), Err(Error::Stale));
        }
    }
}

#[test]
fn working_rename_with_intent_to_add_moves_both_paths_in_the_private_index() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let run = |args: &[&str]| git(root, args, b"");
    run(&["init", "-qb", "main"]);
    fs::create_dir(root.join("dir")).unwrap();
    fs::write(root.join("dir/file"), "moved\n").unwrap();
    run(&["add", "dir/file"]);
    run(&["commit", "-qm", "root"]);
    let head = run(&["rev-parse", "HEAD"]);
    fs::rename(root.join("dir/file"), root.join("next")).unwrap();
    run(&["add", "-N", "next"]);
    let index = fs::read(root.join(".git/index")).unwrap();
    let checkout = Checkout::open(root).unwrap();
    let snap = snapshot::read_for_index(&checkout).unwrap();
    assert!(snap.status.entries.iter().any(|entry| entry.unstaged == 'R'));
    let stop = AtomicBool::new(false);
    let range = prepare(
        &checkout,
        snap.graph_version.as_deref().unwrap(),
        Choice::Working {
            left: &head,
            version: &snap.version,
            untracked: false,
        },
        &stop,
    )
    .unwrap();
    let [change] = range.entries() else {
        panic!("expected a single rename");
    };
    assert_eq!(change.kind, keepdeck_git::compare::Kind::Renamed);
    assert_eq!(change.before.as_ref().unwrap().path, b"dir/file");
    assert_eq!(change.after.as_ref().unwrap().path, b"next");
    let patch = range.patch(&checkout, &stop).unwrap();
    assert!(String::from_utf8(patch).unwrap().contains("rename to next"));
    assert_eq!(fs::read(root.join(".git/index")).unwrap(), index);
}

#[test]
fn committed_ranges_distinguish_oversized_patches_and_file_lists() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    git(root, &["init", "-qb", "main"], b"");
    let blob = git(
        root,
        &["hash-object", "-w", "--stdin"],
        &vec![b'x'; 8 * 1024 * 1024],
    );
    let one = tree(root, &[("100644 blob", &blob, b"file")]);
    let large = git(root, &["commit-tree", &one], b"large");
    git(root, &["update-ref", "HEAD", &large], b"");
    let checkout = Checkout::open(root).unwrap();
    let snapshot = snapshot::read_for_index(&checkout).unwrap();
    let graph = snapshot.graph_version.as_deref().unwrap();
    let cancel = AtomicBool::new(false);
    let parent = |commit: &str| {
        prepare(
            &checkout,
            graph,
            Choice::Parent {
                commit,
                parent: None,
            },
            &cancel,
        )
    };
    let range = parent(&large).unwrap();
    assert_eq!(range.patch(&checkout, &cancel), Err(Error::TooLarge));

    let empty = git(root, &["hash-object", "-w", "--stdin"], b"");
    let names: Vec<_> = (0..8193).map(|i| format!("p{i}")).collect();
    let files: Vec<_> = names
        .iter()
        .map(|name| ("100644 blob", empty.as_str(), name.as_bytes()))
        .collect();
    let many = tree(root, &files);
    let commit = git(root, &["commit-tree", &many], b"many");
    assert!(matches!(parent(&commit), Err(Error::TooLarge)));
}

#[test]
fn patch_export_creates_only_a_complete_new_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("changes.patch");
    keepdeck_git::compare::range::save_patch(&path, b"\xff\0").unwrap();
    assert!(keepdeck_git::compare::range::save_patch(&path, b"other").is_err());
    assert_eq!(std::fs::read(path).unwrap(), b"\xff\0");
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
}
