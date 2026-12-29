#![cfg(unix)]
mod support;

use keepdeck_git::{
    checkout::Checkout,
    index::{
        discard::{copies, inspect, prepare, restore, State},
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
fn export_is_private_and_never_uses_saved_names_or_the_checkout_as_destinations() {
    use std::os::unix::ffi::OsStrExt;
    let dir = private();
    let storage = private();
    let repo = dir.path();
    let c = setup(repo);
    let mut names = paths();
    let raw = b"manifest.tsv\t\n%\x7f";
    fs::write(repo.join(std::ffi::OsStr::from_bytes(raw)), b"raw").unwrap();
    names.push(raw.to_vec());
    let archive = storage.path().join("point");
    let digest = prepare(&c, &version(&c), &names).unwrap().backup(&c, &archive).unwrap();
    let lock = repo.join(".git/index.lock");
    fs::write(&lock, "another writer").unwrap();
    fs::write(repo.join("file"), b"later").unwrap();
    let export = |parent: &Path| copies(&c, &archive, digest).unwrap().save(parent);
    assert!(export(repo).is_err());
    let link = storage.path().join("link");
    symlink(repo, &link).unwrap();
    assert!(export(&link).is_err());
    let output = storage.path().join(export(storage.path()).unwrap());
    assert_eq!(fs::metadata(&output).unwrap().permissions().mode() & 0o777, 0o700);
    assert_eq!(fs::read(output.join("working-0.bin")).unwrap(), b"C\0\xff");
    assert_eq!(fs::read(output.join("staged-0.bin")).unwrap(), b"B");
    assert_eq!(fs::read(output.join("working-3.bin")).unwrap(), b"raw");
    let manifest = fs::read_to_string(output.join("manifest.tsv")).unwrap();
    assert!(manifest.contains("manifest.tsv%09%0A%25%7F\tworking-3.bin"));
    assert_eq!(fs::read(lock).unwrap(), b"another writer");
    assert_eq!(fs::read(repo.join("file")).unwrap(), b"later");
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
    let mut digest = [0; 32];
    plan.apply_recorded(&c, &file, |id| {
        digest = id;
        Ok(())
    })
    .unwrap();
    assert!(!repo.join("new").exists());
    restore(&c, &version(&c), &file, digest)
        .unwrap()
        .apply_recorded(&c, &file, |_| Ok(()))
        .unwrap();
    assert_eq!(fs::read(repo.join("new")).unwrap(), b"local");
    assert!(inspect(&c, &file, digest).unwrap().index_matches);
    assert!(!repo.join(".git/index").exists());
    let other = private();
    git(other.path(), &["init", "-qb", "main"], b"");
    let other = Checkout::open(other.path()).unwrap();
    assert!(inspect(&other, &file, digest).is_err());
}

#[test]
fn discard_then_restore_after_restart_preserves_the_partial_index_and_unselected_bytes() {
    let dir = private();
    let storage = private();
    let archive = storage.path().join("backup");
    let repo = dir.path();
    let c = setup(repo);
    let path = repo.join("file");
    fs::set_permissions(&path, fs::Permissions::from_mode(0o750)).unwrap();
    fs::write(repo.join("neighbour"), b"unsaved").unwrap();
    let index = fs::read(repo.join(".git/index")).unwrap();
    let mut digest = [0; 32];
    let plan = prepare(&c, &version(&c), &paths()).unwrap();
    plan.apply_recorded(&c, &archive, |hash| {
        digest = hash;
        assert!(repo.join(".git/index.lock").is_file());
        assert_eq!(fs::read(&path)?, b"C\0\xff");
        assert!(inspect(&c, &archive, hash)
            .unwrap()
            .files
            .iter()
            .all(|(_, s)| *s == State::Original));
        Ok(())
    })
    .unwrap();
    drop(c);
    assert_eq!(fs::read(&path).unwrap(), b"B");
    assert_eq!(fs::read(repo.join("missing")).unwrap(), b"A");
    assert!(!repo.join("new").exists());
    assert_eq!(fs::read(repo.join("neighbour")).unwrap(), b"unsaved");
    assert_eq!(fs::read(repo.join(".git/index")).unwrap(), index);
    assert!(!repo.join(".git/index.lock").exists());

    // A normal status refreshes the replaced file's cached stat information.
    fs::File::open(&path)
        .unwrap()
        .set_modified(std::time::UNIX_EPOCH)
        .unwrap();
    git(repo, &["status", "--porcelain"], b"");
    let refreshed = fs::read(repo.join(".git/index")).unwrap();
    assert_ne!(refreshed, index);
    let c = Checkout::open(repo).unwrap();
    let back = restore(&c, &version(&c), &archive, digest).unwrap();
    back.apply_recorded(&c, &archive, |hash| {
        assert_eq!(hash, digest);
        Ok(())
    })
    .unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"C\0\xff");
    assert_eq!(
        fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o750
    );
    assert!(!repo.join("missing").exists());
    assert_eq!(fs::read(repo.join("new")).unwrap(), b"untracked");
    assert_eq!(fs::read(repo.join("neighbour")).unwrap(), b"unsaved");
    assert_eq!(fs::read(repo.join(".git/index")).unwrap(), refreshed);
    assert_eq!(git(repo, &["show", ":file"], b""), "B");
    assert_eq!(git(repo, &["show", "HEAD:file"], b""), "A");
}

#[test]
fn refreshed_index_proof_preserves_flags_and_does_not_relax_a_pending_write() {
    let dir = private();
    let storage = private();
    let archive = storage.path().join("backup");
    let repo = dir.path();
    let c = setup(repo);
    let plan = prepare(&c, &version(&c), &paths()).unwrap();
    let digest = plan.backup(&c, &archive).unwrap();
    fs::write(repo.join("file"), b"B").unwrap();
    let back = restore(&c, &version(&c), &archive, digest).unwrap();

    // A v1 archive has only the original byte digest.
    let bytes = fs::read(&archive).unwrap();
    let body = bytes.strip_prefix(b"keepdeck-worktree\0\x02").unwrap();
    let legacy = [&b"keepdeck-worktree\0\x01"[..], &body[32..]].concat();
    let old = storage.path().join("old");
    fs::write(&old, &legacy).unwrap();
    fs::set_permissions(&old, fs::Permissions::from_mode(0o600)).unwrap();
    let prior = Sha256::digest(legacy).into();
    assert!(inspect(&c, &old, prior).unwrap().index_matches);

    git(repo, &["update-index", "--index-version=4"], b"");
    assert!(!inspect(&c, &old, prior).unwrap().index_matches);
    assert!(inspect(&c, &archive, digest).unwrap().index_matches);
    assert_eq!(
        back.apply_recorded(&c, &archive, |_| panic!("stale preview")),
        Err(Error::Changed)
    );
    git(repo, &["update-index", "--assume-unchanged", "neighbour"], b"");
    assert!(!inspect(&c, &archive, digest).unwrap().index_matches);
    assert_eq!(fs::read(repo.join("file")).unwrap(), b"B");
}

#[test]
fn failed_backup_recording_and_changes_at_the_write_boundary_veto_the_whole_selection() {
    let dir = private();
    let storage = private();
    let repo = dir.path();
    let c = setup(repo);
    let index = fs::read(repo.join(".git/index")).unwrap();
    let plan = || prepare(&c, &version(&c), &paths()).unwrap();
    let occupied = storage.path().join("occupied");
    fs::write(&occupied, b"prior").unwrap();
    assert_eq!(
        plan().apply_recorded(&c, &occupied, |_| panic!("no verified copy")),
        Err(Error::Recording)
    );
    assert_eq!(fs::read(&occupied).unwrap(), b"prior");
    let log = storage.path().join("log");
    assert_eq!(
        plan().apply_recorded(&c, &log, |_| Err(std::io::Error::other("journal"))),
        Err(Error::Recording)
    );
    let lost = storage.path().join("lost");
    assert!(plan()
        .apply_recorded(&c, &lost, |_| fs::remove_file(&lost))
        .is_err());

    let race = storage.path().join("race");
    assert!(plan()
        .apply_recorded(&c, &race, |_| fs::write(repo.join("new"), b"editor"))
        .is_err());
    assert_eq!(fs::read(repo.join("new")).unwrap(), b"editor");
    assert_eq!(fs::read(repo.join("file")).unwrap(), b"C\0\xff");
    assert!(!repo.join("missing").exists());
    assert_eq!(fs::read(repo.join(".git/index")).unwrap(), index);
    assert!(!repo.join(".git/index.lock").exists());
}
