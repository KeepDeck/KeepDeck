#![cfg(unix)]
mod support;

use keepdeck_git::{
    checkout::Checkout,
    snapshot,
    submodule::{self, Module, State},
};
use std::{fs, path::Path, sync::atomic::AtomicBool};
use support::git;

fn init(path: &Path) -> String {
    fs::create_dir_all(path).unwrap();
    git(path, &["init", "-qb", "main"], b"");
    let blob = git(path, &["hash-object", "-w", "--stdin"], b"base");
    let tree = support::tree(path, &[("100644 blob", &blob, b"tracked")]);
    let root = git(path, &["commit-tree", &tree], b"root");
    git(path, &["reset", "-q", "--hard", &root], b"");
    root
}

fn link(parent: &Path, path: &str, oid: &str) {
    git(
        parent,
        &[
            "update-index",
            "--add",
            "--cacheinfo",
            &format!("160000,{oid},{path}"),
        ],
        b"",
    );
}

fn version(c: &Checkout) -> String {
    snapshot::read(c, c.layout().root == c.selected())
        .unwrap()
        .version
}

fn list(c: &Checkout) -> Vec<Module> {
    submodule::list(c, &version(c), &AtomicBool::new(false)).unwrap()
}

#[test]
fn scoped_gitlinks_track_three_commits_and_edits_even_when_parent_status_is_unchanged() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    init(root);
    let lib = root.join("vendor/lib");
    let base = init(&lib);
    link(root, "vendor/lib", &base);
    link(root, "absent", &base);
    git(root, &["commit", "-qm", "gitlinks"], b"");
    let parent = Checkout::open(root).unwrap();
    let folder = Checkout::open(&root.join("vendor")).unwrap();
    let entries = list(&parent);
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0].state, State::Uninitialized);
    assert_eq!(entries[1].path, b"vendor/lib");
    assert_eq!(
        entries[1].state,
        State::Checkout {
            oid: base.clone(),
            staged: false,
            unstaged: false,
            untracked: false,
            conflicted: false,
            nested_unchecked: false
        }
    );
    let advance = || {
        git(&lib, &["commit", "--allow-empty", "-qm", "advance"], b"");
        git(&lib, &["rev-parse", "HEAD"], b"")
    };
    let index = advance();
    link(root, "vendor/lib", &index);
    let first = advance();
    let before = version(&folder);
    assert!(
        matches!(list(&folder).as_slice(), [Module { state: State::Checkout { oid, .. }, .. }] if oid == &first)
    );
    let second = advance();
    assert_eq!(version(&folder), before);
    fs::write(lib.join("tracked"), "staged").unwrap();
    git(&lib, &["add", "tracked"], b"");
    fs::write(lib.join("tracked"), "different").unwrap();
    fs::write(lib.join("untracked"), "local").unwrap();
    assert_eq!(
        list(&folder),
        [Module {
            path: b"lib".to_vec(),
            index,
            head: Some(base),
            state: State::Checkout {
                oid: second,
                staged: true,
                unstaged: true,
                untracked: true,
                conflicted: false,
                nested_unchecked: false
            }
        }]
    );
}

#[test]
fn an_absorbed_checkout_must_belong_to_this_parent() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    init(root);
    let lib = root.join("lib");
    let oid = init(&lib);
    link(root, "lib", &oid);
    fs::write(
        root.join(".gitmodules"),
        "[submodule \"lib\"]\n path = lib\n url = https://example.invalid/lib.git\n",
    )
    .unwrap();
    git(root, &["add", ".gitmodules"], b"");
    git(root, &["commit", "-qm", "gitlink"], b"");
    git(root, &["submodule", "absorbgitdirs", "--", "lib"], b"");
    let parent = Checkout::open(root).unwrap();
    assert!(matches!(&list(&parent)[0].state, State::Checkout { oid: seen, .. } if seen == &oid));
    let other = tempfile::tempdir().unwrap();
    init(other.path());
    fs::write(
        lib.join(".git"),
        format!("gitdir: {}/.git\n", other.path().display()),
    )
    .unwrap();
    assert_eq!(list(&parent)[0].state, State::Unknown);
    fs::rename(&lib, root.join("old")).unwrap();
    std::os::unix::fs::symlink(other.path(), &lib).unwrap();
    assert_eq!(list(&parent)[0].state, State::Unknown);
}
