#![cfg(unix)]
mod support;

use keepdeck_git::{
    checkout::Checkout,
    index::{
        discard::{inspect, prepare, restore, State},
        Error,
    },
    snapshot,
};
use sha2::{Digest, Sha256};
use std::fs;
use std::os::unix::fs::{symlink, PermissionsExt};
use std::path::Path;
use support::git;

fn version(c: &Checkout) -> String {
    snapshot::read_for_index(c).unwrap().version
}

fn setup(dir: &Path) -> Checkout {
    git(dir, &["init", "-qb", "main"], b"");
    for name in ["file", "missing", "neighbour"] {
        fs::write(dir.join(name), b"A").unwrap();
    }
    git(dir, &["add", "."], b"");
    git(dir, &["commit", "-qm", "root"], b"");
    fs::write(dir.join("file"), b"B").unwrap();
    git(dir, &["add", "file"], b"");
    fs::write(dir.join("file"), b"C\0\xff").unwrap();
    fs::write(dir.join("new"), b"untracked").unwrap();
    fs::remove_file(dir.join("missing")).unwrap();
    Checkout::open(dir).unwrap()
}

fn private() -> tempfile::TempDir {
    tempfile::Builder::new()
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir()
        .unwrap()
}

fn paths() -> Vec<Vec<u8>> {
    ["file", "missing", "new"]
        .map(|p| p.as_bytes().to_vec())
        .into()
}

#[test]
fn the_reopened_archive_distinguishes_partial_effects_and_foreign_edits() {
    let dir = private();
    let storage = private();
    let file = storage.path().join("backup");
    let repo = dir.path();
    let c = setup(repo);
    let index = fs::read(repo.join(".git/index")).unwrap();
    let candidate = prepare(&c, &version(&c), &paths()).unwrap();
    let changes = candidate.changes();
    assert_eq!(
        changes[0].before.as_ref().unwrap().digest,
        <[u8; 32]>::from(Sha256::digest(b"C\0\xff"))
    );
    assert_eq!(
        changes[0].after.as_ref().unwrap().digest,
        <[u8; 32]>::from(Sha256::digest(b"B"))
    );
    assert!(changes[1].before.is_none());
    assert!(changes[2].after.is_none());
    assert!(candidate.backup(&c, &repo.join("unsafe")).is_err());
    let digest = candidate.backup(&c, &file).unwrap();
    assert!(candidate.backup(&c, &file).is_err());
    assert_eq!(
        fs::metadata(&file).unwrap().permissions().mode() & 0o777,
        0o600
    );
    drop(candidate);
    drop(c);

    fs::write(repo.join("file"), b"B").unwrap();
    let c = Checkout::open(repo).unwrap();
    let observed = inspect(&c, &file, digest).unwrap();
    assert!(observed.head_matches && observed.index_matches);
    assert_eq!(
        observed.files,
        [
            (b"file".to_vec(), State::Discarded),
            (b"missing".to_vec(), State::Original),
            (b"new".to_vec(), State::Original),
        ]
    );
    let back = restore(&c, &version(&c), &file, digest).unwrap();
    assert_eq!(back.changes().len(), 1);
    assert_eq!(back.changes()[0].path, b"file");
    fs::write(repo.join("file"), b"editor").unwrap();
    assert_eq!(inspect(&c, &file, digest).unwrap().files[0].1, State::Other);
    assert_eq!(
        restore(&c, &version(&c), &file, digest).err(),
        Some(Error::Changed)
    );
    assert_eq!(fs::read(repo.join(".git/index")).unwrap(), index);
    let tree = support::tree(repo, &[]);
    let moved = git(repo, &["commit-tree", &tree, "-p", "HEAD"], b"moved");
    git(repo, &["update-ref", "HEAD", &moved], b"");
    let moved = inspect(&c, &file, digest).unwrap();
    assert!(!moved.head_matches && moved.index_matches);
    git(repo, &["add", "file"], b"");
    assert!(!inspect(&c, &file, digest).unwrap().index_matches);
    fs::write(&file, b"incomplete").unwrap();
    assert!(inspect(&c, &file, digest).is_err());
}

#[test]
fn only_visible_working_changes_with_safe_file_semantics_are_eligible() {
    let dir = private();
    let repo = dir.path();
    let c = setup(repo);
    let reject = |path: &[u8]| assert!(prepare(&c, &version(&c), &[path.to_vec()]).is_err());
    reject(b"neighbour");
    fs::write(repo.join(".gitignore"), "new\n").unwrap();
    reject(b"new");
    fs::write(repo.join(".gitattributes"), "file text eol=crlf\n").unwrap();
    reject(b"file");
    fs::remove_file(repo.join(".gitattributes")).unwrap();
    git(repo, &["update-index", "--skip-worktree", "file"], b"");
    reject(b"file");
    symlink("neighbour", repo.join("link")).unwrap();
    reject(b"link");
    reject(b"../other");
}

#[test]
fn an_unborn_checkout_has_no_index_to_replace_or_invent() {
    let dir = private();
    let storage = private();
    let file = storage.path().join("backup");
    let repo = dir.path();
    git(repo, &["init", "-qb", "main"], b"");
    fs::write(repo.join("new"), b"local").unwrap();
    let c = Checkout::open(repo).unwrap();
    let plan = prepare(&c, &version(&c), &[b"new".to_vec()]).unwrap();
    let digest = plan.backup(&c, &file).unwrap();
    assert!(inspect(&c, &file, digest).unwrap().index_matches);
    assert!(!repo.join(".git/index").exists());
    let other = private();
    git(other.path(), &["init", "-qb", "main"], b"");
    let other = Checkout::open(other.path()).unwrap();
    assert!(inspect(&other, &file, digest).is_err());
}
