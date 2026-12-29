#![cfg(unix)]
mod support;

use keepdeck_git::{
    checkout::Checkout,
    index::{
        reset::{self, Mode},
        Error,
    },
    snapshot,
};
use std::fs;
use std::path::Path;
use support::git;

fn version(c: &Checkout) -> String {
    snapshot::read_for_index(c).unwrap().version
}

fn setup(dir: &Path, format: &str) -> (Checkout, String) {
    git(dir, &["init", "-qb", "main", format], b"");
    for value in [b"T", b"A"] {
        fs::write(dir.join("file"), value).unwrap();
        git(dir, &["add", "file"], b"");
        git(dir, &["commit", "-qm", "base"], b"");
    }
    fs::write(dir.join("file"), b"B").unwrap();
    git(dir, &["add", "file"], b"");
    fs::write(dir.join("file"), b"C\0").unwrap();
    (
        Checkout::open(dir).unwrap(),
        git(dir, &["rev-parse", "HEAD^"], b""),
    )
}

#[test]
fn preview_keeps_three_distinct_images_and_never_touches_the_checkout() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let (c, target) = setup(dir, "--object-format=sha256");
    let v = version(&c);
    let index = fs::read(dir.join(".git/index")).unwrap();
    let oid = |bytes: &[u8]| git(dir, &["hash-object", "--stdin"], bytes);
    for mode in [Mode::Soft, Mode::Mixed, Mode::Hard] {
        let plan = reset::preview(&c, &v, &target, mode).unwrap();
        assert_eq!(plan.files.len(), 1);
        let f = &plan.files[0];
        assert_eq!(f.head.as_ref().unwrap().oid.as_ref(), oid(b"A"));
        assert_eq!(f.index.as_ref().unwrap().oid.as_ref(), oid(b"B"));
        assert_eq!(f.working.as_ref().unwrap().oid.as_ref(), oid(b"C\0"));
        assert_eq!(f.next_head.as_ref().unwrap().oid.as_ref(), oid(b"T"));
        assert_eq!(
            f.next_index,
            if mode == Mode::Soft {
                f.index.clone()
            } else {
                f.next_head.clone()
            }
        );
        assert_eq!(
            f.next_working,
            if mode == Mode::Hard {
                f.next_head.clone()
            } else {
                f.working.clone()
            }
        );
        assert_eq!(fs::read(dir.join(".git/index")).unwrap(), index);
        assert_eq!(fs::read(dir.join("file")).unwrap(), b"C\0");
        assert_eq!(git(dir, &["rev-parse", "HEAD"], b""), plan.before);
    }
}

#[test]
fn refuse_hidden_index_state_and_untracked_replacements_before_confirmation() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let (c, target) = setup(dir, "--object-format=sha1");
    let preview = || reset::preview(&c, &version(&c), &target, Mode::Hard);
    git(dir, &["update-index", "--assume-unchanged", "file"], b"");
    assert!(matches!(preview(), Err(Error::Unsupported)));
    git(dir, &["rm", "--cached", "-f", "file"], b"");
    assert!(matches!(preview(), Err(Error::Unsupported)));
    git(dir, &["add", "-N", "file"], b"");
    assert!(matches!(preview(), Err(Error::Unsupported)));
    assert_eq!(fs::read(dir.join("file")).unwrap(), b"C\0");
}
