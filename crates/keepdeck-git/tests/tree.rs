mod support;

use keepdeck_git::tree::{file, Kind};
use std::sync::atomic::AtomicBool;
use support::{git, tree};

#[test]
fn exact_lookup_reads_only_the_requested_commit_entry_in_a_partial_clone() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    git(dir, &["init", "-q", "--object-format=sha256"], b"");
    git(dir, &["config", "uploadpack.allowFilter", "true"], b"");
    let blob = git(dir, &["hash-object", "-w", "--stdin"], b"content");
    let target = git(dir, &["hash-object", "-w", "--stdin"], b"folder");
    let folder = tree(
        dir,
        &[
            ("100755 blob", &blob, b"*\t\n\xff"),
            ("100644 blob", &target, b"*\t\n\xfe"),
        ],
    );
    let parent = git(dir, &["commit-tree", &folder], b"parent");
    let root = tree(
        dir,
        &[
            ("040000 tree", &folder, b"folder"),
            ("120000 blob", &target, b"link"),
            ("160000 commit", &parent, b"module"),
        ],
    );
    let commit = git(dir, &["commit-tree", &root, "-p", &parent], b"child");
    git(dir, &["update-ref", "HEAD", &commit], b"");
    git(
        dir,
        &[
            "clone",
            "-q",
            "--no-local",
            "--no-checkout",
            "--filter=blob:none",
            ".",
            "partial",
        ],
        b"",
    );
    let partial = dir.join("partial");
    let missing = || {
        git(
            &partial,
            &["rev-list", "--objects", "--missing=print", "HEAD"],
            b"",
        )
        .lines()
        .filter(|line| line.starts_with('?'))
        .count()
    };
    assert_eq!(missing(), 2);

    let cancelled = AtomicBool::new(false);
    let lookup = |path: &[u8]| file(&partial, &commit, path, &cancelled);
    for (name, kind, mode, id) in [
        (b"folder/*\t\n\xff".as_slice(), Kind::Blob, 0o100755, &blob),
        (b"link", Kind::Blob, 0o120000, &target),
        (b"module", Kind::Commit, 0o160000, &parent),
    ] {
        let entry = lookup(name).unwrap();
        assert_eq!(entry.name, name);
        assert_eq!((entry.kind, entry.mode, &entry.oid), (kind, mode, id));
        assert_eq!(entry.size, None);
    }
    for path in [
        b"".as_slice(),
        b"folder",
        b"folder/*",
        b"link/*\t\n\xff",
        b"module/*\t\n\xff",
        b"folder/../link",
        b"./link",
        b"/link",
        b"link\0",
        b"folder//*\t\n\xff",
    ] {
        assert!(lookup(path).is_err(), "{path:?}");
    }
    for id in ["HEAD", &commit[..40], &root, &target] {
        assert!(file(&partial, id, b"link", &cancelled).is_err());
    }
    assert!(file(&partial, &commit, b"link", &AtomicBool::new(true)).is_err());
    assert_eq!(missing(), 2);
}
