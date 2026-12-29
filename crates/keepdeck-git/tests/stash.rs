#![cfg(unix)]
mod support;

use keepdeck_git::{
    checkout::Checkout,
    index::{stash, Error},
    snapshot,
};
use std::fs;
use std::path::Path;
use support::git;

fn version(c: &Checkout) -> String {
    snapshot::read_for_index(c).unwrap().version
}

fn setup(dir: &Path, format: &str) -> Checkout {
    git(dir, &["init", "-qb", "main", format], b"");
    let blob = git(dir, &["hash-object", "-w", "--stdin"], b"A");
    let tree = support::tree(
        dir,
        &[
            ("100644 blob", &blob, b"file"),
            ("100644 blob", &blob, b"other"),
        ],
    );
    let root = git(dir, &["commit-tree", &tree], b"root");
    git(dir, &["reset", "-q", "--hard", &root], b"");
    Checkout::open(dir).unwrap()
}

#[test]
fn git_stashes_expose_both_axes_and_untracked_paths_and_reject_a_shifted_position() {
    for format in ["--object-format=sha1", "--object-format=sha256"] {
        let home = tempfile::tempdir().unwrap();
        let dir = home.path();
        let c = setup(dir, format);
        assert!(stash::list(&c, &version(&c)).unwrap().is_empty());
        fs::write(dir.join("file"), b"B").unwrap();
        git(dir, &["add", "file"], b"");
        fs::write(dir.join("file"), b"A").unwrap();
        fs::write(dir.join("new"), b"untracked").unwrap();
        git(dir, &["stash", "push", "-u", "-qm", "selected"], b"");
        let v = version(&c);
        let entries = stash::list(&c, &v).unwrap();
        assert_eq!(entries.len(), 1);
        assert!(entries[0].message.ends_with("selected"));
        let key = &entries[0].key;
        let files = stash::read(&c, &v, key).unwrap();
        assert_eq!(files.len(), 2);
        assert_eq!(files[0].path, b"file");
        assert_eq!(files[0].base, files[0].working);
        assert_ne!(files[0].base, files[0].index);
        assert_eq!(files[1].path, b"new");
        assert!(files[1].untracked && files[1].index.is_none());
        fs::write(dir.join("other"), b"another").unwrap();
        git(dir, &["stash", "push", "-qm", "next"], b"");
        let v = version(&c);
        assert_eq!(stash::read(&c, &v, key), Err(Error::Changed));
        let entries = stash::list(&c, &v).unwrap();
        assert_eq!(entries[1].key.oid, key.oid);
        assert_eq!(stash::read(&c, &v, &entries[1].key).unwrap(), files);
    }
}
