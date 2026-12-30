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
            absorbed: false,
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
            index: Some(index),
            head: Some(base),
            state: State::Checkout {
                oid: second,
                staged: true,
                unstaged: true,
                untracked: true,
                conflicted: false,
                absorbed: false,
                nested_unchecked: false
            }
        }]
    );
}

#[test]
fn parent_gitlink_conflict_keeps_one_row_without_an_update_target() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    init(root);
    let lib = root.join("lib");
    let base = init(&lib);
    link(root, "lib", &base);
    git(root, &["commit", "-qm", "module"], b"");
    git(&lib, &["commit", "--allow-empty", "-qm", "ours"], b"");
    let ours = git(&lib, &["rev-parse", "HEAD"], b"");
    let theirs = git(&lib, &["rev-parse", "HEAD^{tree}"], b"");
    let theirs = git(&lib, &["commit-tree", &theirs, "-m", "theirs"], b"");
    let conflict = format!(
        "0 {}\tlib\n160000 {base} 1\tlib\n160000 {ours} 2\tlib\n160000 {theirs} 3\tlib\n",
        "0".repeat(base.len())
    );
    git(root, &["update-index", "--index-info"], conflict.as_bytes());
    let c = Checkout::open(root).unwrap();
    let modules = list(&c);
    assert_eq!(modules.len(), 1);
    assert_eq!(modules[0].path, b"lib");
    assert_eq!(modules[0].head.as_ref(), Some(&base));
    assert_eq!(modules[0].index, None);
    assert!(matches!(&modules[0].state, State::Checkout { oid, conflicted: false, .. } if oid == &ours));
}

fn stage_link(root: &Path, path: &[u8], oid: &str) {
    let mut row = format!("160000 {oid}\t").into_bytes();
    row.extend_from_slice(path);
    row.push(0);
    git(root, &["update-index", "-z", "--index-info"], &row);
}

#[test]
fn parent_status_and_catalog_ignore_external_gitfiles_but_keep_the_staged_gitlink() {
    use keepdeck_git::status::{status, StatusKind};
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    init(root);
    let other = tempfile::tempdir().unwrap();
    let before = init(other.path());
    git(other.path(), &["commit", "--allow-empty", "-qm", "next"], b"");
    let after = git(other.path(), &["rev-parse", "HEAD"], b"");
    let name = b"lib[*]\t\n";
    let folder = root.join("vendor");
    let lib = folder.join(OsStr::from_bytes(name));
    fs::create_dir_all(&lib).unwrap();
    fs::write(
        lib.join(".git"),
        format!("gitdir: {}/.git\n", other.path().display()),
    )
    .unwrap();
    let path = lib.strip_prefix(root).unwrap().as_os_str().as_bytes();
    stage_link(root, path, &before);
    git(root, &["commit", "-qm", "pin"], b"");
    assert!(status(root).unwrap().entries.is_empty());
    stage_link(root, path, &after);
    let checkout = Checkout::open(&folder).unwrap();
    let first = status(&folder).unwrap();
    assert_eq!(first.entries.len(), 1);
    let entry = &first.entries[0];
    assert_eq!(entry.path.as_ref(), name);
    assert_eq!((entry.staged, entry.unstaged), ('M', '.'));
    assert!(matches!(&entry.kind, StatusKind::Ordinary(pair)
        if pair.head.oid.as_ref() == before && pair.index.oid.as_ref() == after));
    let rows = list(&checkout);
    assert_eq!(rows[0].state, State::Unknown);
    assert_eq!(rows[0].index.as_ref(), Some(&after));
    git(other.path(), &["update-ref", "HEAD", &before], b"");
    assert_eq!(status(&folder).unwrap(), first);
    assert_eq!(list(&checkout), rows);
}

#[test]
fn replacing_a_gitlink_with_a_file_keeps_both_sides_of_parent_status() {
    use keepdeck_git::status::{status, StatusKind};
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let before = init(root);
    let folder = root.join("vendor");
    fs::create_dir(&folder).unwrap();
    let name = "vendor/lib";
    link(root, name, &before);
    git(root, &["commit", "-qm", "pin"], b"");
    let after = git(root, &["rev-parse", "HEAD"], b"");
    fs::write(root.join(name), "ordinary file").unwrap();
    for (staged, index) in [('.', &before), ('M', &after)] {
        if staged == 'M' {
            link(root, name, index);
        }
        let status = status(&folder).unwrap();
        assert_eq!(status.entries.len(), 1);
        let entry = &status.entries[0];
        assert_eq!(entry.path.as_ref(), b"lib");
        assert_eq!((entry.staged, entry.unstaged), (staged, 'T'));
        assert!(matches!(&entry.kind, StatusKind::Ordinary(pair)
            if pair.head.oid.as_ref() == before && pair.index.oid.as_ref() == index.as_str()
                && pair.worktree_mode == 0o100644));
    }
}

#[test]
fn staged_gitlink_names_keep_non_utf8_bytes_without_creating_them_on_disk() {
    // APFS rejects these names, but Git can receive them in a tree or index.
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let before = init(root);
    let name = b"lib[*]\xff";
    stage_link(root, name, &before);
    let tree = git(root, &["write-tree"], b"");
    let after = git(root, &["commit-tree", &tree, "-p", &before], b"pin");
    git(root, &["update-ref", "HEAD", &after], b"");
    stage_link(root, name, &after);
    let status = keepdeck_git::status::status(root).unwrap();
    assert_eq!(status.entries.len(), 1);
    assert_eq!(status.entries[0].path.as_ref(), name);
    assert_eq!(status.entries[0].staged, 'M');
    let rows = list(&Checkout::open(root).unwrap());
    assert_eq!(rows[0].path, name);
    assert_eq!(rows[0].head.as_ref(), Some(&before));
    assert_eq!(rows[0].index.as_ref(), Some(&after));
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
    assert!(
        matches!(&list(&parent)[0].state, State::Checkout { oid: seen, absorbed: true, .. } if seen == &oid)
    );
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

#[test]
fn absorbed_update_pins_attached_and_detached_heads_and_keeps_matching_branches() {
    use keepdeck_git::operation::{
        control::Outcome,
        remote::submodule::{preview, Error, Selection},
    };
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    init(root);
    let lib = root.join("lib");
    let original = init(&lib);
    git(&lib, &["branch", "base"], b"");
    fs::write(lib.join("tracked"), "new content").unwrap();
    git(&lib, &["commit", "-qam", "next"], b"");
    let tip = git(&lib, &["rev-parse", "HEAD"], b"");
    link(root, "lib", &tip);
    fs::write(
        root.join(".gitmodules"),
        "[submodule \"lib\"]\n path = lib\n url = https://example.invalid/lib.git\n",
    )
    .unwrap();
    git(root, &["add", ".gitmodules"], b"");
    git(root, &["commit", "-qm", "module"], b"");
    git(root, &["submodule", "absorbgitdirs", "--", "lib"], b"");
    assert!(lib.join(".git").is_file());
    let c = Checkout::open(root).unwrap();
    let plan = |current: &str, target: &str| {
        preview(
            &c,
            &version(&c),
            Selection {
                path: b"lib".to_vec(),
                index: target.to_owned(),
                current: Some(current.to_owned()),
            },
        )
    };
    assert!(matches!(plan(&tip, &tip), Err(Error::Unsupported)));
    assert_eq!(git(&lib, &["symbolic-ref", "HEAD"], b""), "refs/heads/main");
    for (from, to, before, after) in [
        (&tip, &original, "new content", "base"),
        (&original, &tip, "base", "new content"),
    ] {
        link(root, "lib", to);
        let index = fs::read(root.join(".git/index")).unwrap();
        let approved = plan(from, to).unwrap();
        assert_eq!(fs::read_to_string(lib.join("tracked")).unwrap(), before);
        assert_eq!(approved.publish(&c), Ok(Outcome::Completed));
        assert_eq!(fs::read_to_string(lib.join("tracked")).unwrap(), after);
        assert_eq!(git(&lib, &["rev-parse", "base"], b""), original);
        assert_eq!(git(&lib, &["rev-parse", "HEAD"], b""), *to);
        assert_eq!(git(&lib, &["branch", "--show-current"], b""), "");
        assert_eq!(git(&lib, &["rev-parse", "main"], b""), tip);
        assert_eq!(fs::read(root.join(".git/index")).unwrap(), index);
    }
}

#[test]
fn local_update_pins_the_nested_head_and_never_switches_a_dirty_module() {
    use keepdeck_git::operation::{
        control::Outcome,
        remote::submodule::{preview, Error, Selection},
    };
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    init(root);
    let lib = root.join("lib");
    let original = init(&lib);
    let target = git(
        &lib,
        &[
            "commit-tree",
            &support::tree(&lib, &[]),
            "-m",
            "unreferenced",
        ],
        b"",
    );
    link(root, "lib", &target);
    fs::write(
        root.join(".gitmodules"),
        "[submodule \"lib\"]\n path = lib\n url = https://example.invalid/lib.git\n",
    )
    .unwrap();
    git(root, &["add", ".gitmodules"], b"");
    git(root, &["commit", "-qm", "module"], b"");
    let c = Checkout::open(root).unwrap();
    let plan = |current: &str| {
        preview(
            &c,
            &version(&c),
            Selection {
                path: b"lib".to_vec(),
                index: target.clone(),
                current: Some(current.to_owned()),
            },
        )
    };
    let old = plan(&original).unwrap();
    git(&lib, &["commit", "--allow-empty", "-qm", "advance"], b"");
    let second = git(&lib, &["rev-parse", "HEAD"], b"");
    assert_eq!(old.publish(&c), Err(Error::Changed));
    let before = plan(&second).unwrap();
    fs::write(lib.join("tracked"), "new").unwrap();
    assert_eq!(before.publish(&c), Err(Error::Dirty));
    assert!(matches!(plan(&second), Err(Error::Dirty)));
    assert_eq!(fs::read(lib.join("tracked")).unwrap(), b"new");
    fs::write(lib.join("tracked"), "base").unwrap();
    let old = plan(&second).unwrap();
    git(root, &["config", "submodule.lib.update", "!false"], b"");
    assert!(old.publish(&c).is_err());
    git(root, &["config", "--unset", "submodule.lib.update"], b"");
    let index = fs::read(root.join(".git/index")).unwrap();
    assert_eq!(plan(&second).unwrap().publish(&c), Ok(Outcome::Completed));
    assert_eq!(git(&lib, &["rev-parse", "HEAD"], b""), target);
    assert_eq!(git(&lib, &["rev-parse", "main"], b""), second);
    assert_eq!(fs::read(root.join(".git/index")).unwrap(), index);
    assert!(!lib.join("tracked").exists());
}
