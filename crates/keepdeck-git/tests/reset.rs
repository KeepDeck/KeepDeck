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
fn reset_and_restore_refuse_split_index_without_freshening_its_shared_file() {
    let home = tempfile::tempdir().unwrap();
    let dir = home.path();
    let storage = private();
    let path = storage.path().join("point");
    let (c, target) = setup(dir, "--object-format=sha1");
    run(&c, &target, Mode::Soft, &path);
    git(dir, &["update-index", "--split-index"], b"");
    let shared = dir.join(git(dir, &["rev-parse", "--shared-index-path"], b""));
    let v = version(&c);
    // Ordinary status used to obtain the version may itself freshen this file.
    let file = fs::File::open(shared).unwrap();
    file.set_modified(std::time::SystemTime::UNIX_EPOCH).unwrap();
    let before = file.metadata().unwrap().modified().unwrap();
    assert!(matches!(
        reset::preview(&c, &v, &target, Mode::Mixed),
        Err(Error::Unsupported)
    ));
    assert!(matches!(
        reset::preview_restore(&c, &v, &path),
        Err(Error::Unsupported)
    ));
    assert_eq!(file.metadata().unwrap().modified().unwrap(), before);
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

#[test]
fn recover_between_file_publications_and_before_index_publication_without_stealing_a_lock() {
    let home = tempfile::tempdir().unwrap();
    let storage = private();
    let path = storage.path().join("point");
    let dir = home.path();
    let (c, target) = setup(dir, "--object-format=sha1");
    let head = git(dir, &["rev-parse", "HEAD"], b"");
    fs::write(dir.join("added"), b"new").unwrap();
    git(dir, &["add", "added"], b"");
    let raw = fs::read(dir.join(".git/index")).unwrap();
    run(&c, &target, Mode::Hard, &path);
    git(dir, &["update-ref", "HEAD", &head], b"");
    fs::write(dir.join(".git/index"), raw).unwrap();
    for partial in [true, false] {
        // "added" was removed first. "file" might still have its initial bytes.
        if partial {
            fs::write(dir.join("file"), b"C\0").unwrap();
        } else {
            fs::remove_file(dir.join("added")).unwrap();
            fs::write(dir.join("file"), b"T").unwrap();
        }
        let c = Checkout::open(dir).unwrap();
        let v = version(&c);
        let plan = reset::preview_restore(&c, &v, &path).unwrap();
        if partial {
            let lock = dir.join(".git/index.lock");
            fs::write(&lock, b"other").unwrap();
            let packs = dir.join(".git/objects/pack");
            assert!(fs::read_dir(&packs).unwrap().next().is_none());
            assert_eq!(
                reset::restore(&c, &v, &path, &plan.evidence),
                Err(Error::Busy)
            );
            assert_eq!(fs::read(&lock).unwrap(), b"other");
            assert!(fs::read_dir(&packs).unwrap().next().is_none());
            assert!(!dir.join("added").exists());
            fs::remove_file(lock).unwrap();
        }
        let v = version(&c);
        let plan = reset::preview_restore(&c, &v, &path).unwrap();
        reset::restore(&c, &v, &path, &plan.evidence).unwrap();
        assert_eq!(fs::read(dir.join("added")).unwrap(), b"new");
        assert_eq!(fs::read(dir.join("file")).unwrap(), b"C\0");
        assert_eq!(git(dir, &["rev-parse", "HEAD"], b""), head);
        assert_eq!(git(dir, &["show", ":file"], b""), "B");
    }
}

#[test]
fn replacing_a_point_with_another_valid_archive_for_the_same_tips_is_detected_before_import() {
    let home = tempfile::tempdir().unwrap();
    let storage = private();
    let dir = home.path();
    let first = storage.path().join("first");
    let second = storage.path().join("second");
    let (c, target) = setup(dir, "--object-format=sha1");
    let head = git(dir, &["rev-parse", "HEAD"], b"");
    run(&c, &target, Mode::Hard, &first);
    git(dir, &["update-ref", "HEAD", &head], b"");
    fs::write(dir.join("file"), b"second stage").unwrap();
    git(dir, &["add", "file"], b"");
    fs::write(dir.join("file"), b"second work").unwrap();
    run(&c, &target, Mode::Hard, &second);
    drop(c);
    let c = Checkout::open(dir).unwrap();
    let v = version(&c);
    let approved = reset::preview_restore(&c, &v, &first).unwrap();
    fs::copy(&second, &first).unwrap();
    assert!(matches!(reset::point(&c, &first), Err(Error::Changed)));
    assert!(matches!(
        reset::preview_restore(&c, &v, &first),
        Err(Error::Changed)
    ));
    assert_eq!(
        reset::restore(&c, &v, &first, &approved.evidence),
        Err(Error::Changed)
    );
    assert_eq!(
        fs::read_dir(dir.join(".git/objects/pack")).unwrap().count(),
        0
    );
    assert_eq!(git(dir, &["rev-parse", "HEAD"], b""), target);
    assert_eq!(git(dir, &["show", ":file"], b""), "T");
    assert_eq!(fs::read(dir.join("file")).unwrap(), b"T");
}

fn private() -> tempfile::TempDir {
    use std::os::unix::fs::PermissionsExt;
    tempfile::Builder::new()
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir()
        .unwrap()
}

fn run(c: &Checkout, target: &str, mode: Mode, path: &Path) {
    let v = version(c);
    let plan = reset::preview(c, &v, target, mode).unwrap();
    reset::run(c, &v, target, mode, &plan.evidence, path, u64::MAX).unwrap();
}

#[test]
fn reset_and_restore_without_creating_a_missing_parent() {
    for mode in [Mode::Soft, Mode::Mixed] {
        let home = tempfile::tempdir().unwrap();
        let storage = private();
        let path = storage.path().join("point");
        let dir = home.path();
        git(dir, &["init", "-qb", "main"], b"");
        let old = dir.join("old");
        fs::create_dir(&old).unwrap();
        fs::write(old.join("only"), b"T").unwrap();
        git(dir, &["add", "old/only"], b"");
        git(dir, &["commit", "-qm", "target"], b"");
        let target = git(dir, &["rev-parse", "HEAD"], b"");
        git(dir, &["rm", "-q", "old/only"], b"");
        git(dir, &["commit", "-qm", "remove"], b"");
        let head = git(dir, &["rev-parse", "HEAD"], b"");
        let c = Checkout::open(dir).unwrap();
        assert!(matches!(
            reset::preview(&c, &version(&c), &target, Mode::Hard),
            Err(Error::Unsupported)
        ));
        run(&c, &target, mode, &path);
        assert!(!old.exists());
        assert_eq!(git(dir, &["rev-parse", "HEAD"], b""), target);
        assert_eq!(git(dir, &["ls-files"], b"").is_empty(), mode == Mode::Soft);

        let c = Checkout::open(dir).unwrap();
        fs::create_dir(&old).unwrap();
        assert!(matches!(
            reset::preview_restore(&c, &version(&c), &path),
            Err(Error::Changed)
        ));
        fs::remove_dir(&old).unwrap();
        let v = version(&c);
        let plan = reset::preview_restore(&c, &v, &path).unwrap();
        reset::restore(&c, &v, &path, &plan.evidence).unwrap();
        assert_eq!(git(dir, &["rev-parse", "HEAD"], b""), head);
        assert!(git(dir, &["ls-files"], b"").is_empty());
        assert!(!old.exists());
    }
}

#[test]
fn recover_history_and_the_only_staged_copy_after_restart_refresh_and_pruning() {
    for mode in [Mode::Mixed, Mode::Hard, Mode::Soft] {
        let home = tempfile::tempdir().unwrap();
        let storage = private();
        let path = storage.path().join("point");
        let dir = home.path();
        let format = if mode == Mode::Mixed {
            "--object-format=sha256"
        } else {
            "--object-format=sha1"
        };
        let (c, target) = setup(dir, format);
        let head = git(dir, &["rev-parse", "HEAD"], b"");
        let original = if mode == Mode::Mixed {
            &b"A"[..]
        } else {
            b"C\0"
        };
        fs::write(dir.join("file"), original).unwrap();
        fs::write(dir.join("untouched"), b"private").unwrap();
        run(&c, &target, mode, &path);
        drop(c);
        git(dir, &["status", "--short"], b"");
        assert_eq!(git(dir, &["rev-parse", "HEAD"], b""), target);
        assert_eq!(
            git(dir, &["show", ":file"], b""),
            if mode == Mode::Soft { "B" } else { "T" }
        );
        assert_eq!(
            fs::read(dir.join("file")).unwrap(),
            if mode == Mode::Hard { b"T" } else { original }
        );
        git(dir, &["reflog", "expire", "--expire=now", "--all"], b"");
        git(dir, &["prune", "--expire=now"], b"");
        let c = Checkout::open(dir).unwrap();
        let point = reset::point(&c, &path).unwrap();
        assert_eq!(point.before, head);
        if mode == Mode::Hard {
            let lock = dir.join(".git/index.lock");
            fs::write(&lock, "another writer").unwrap();
            let copies = reset::copies(&c, &path).unwrap();
            let output = storage.path().join(copies.save(storage.path()).unwrap());
            let oid = git(dir, &["hash-object", "--stdin"], b"B");
            assert_eq!(fs::read(output.join(format!("staged-{oid}.bin"))).unwrap(), b"B");
            assert_eq!(fs::read(output.join("working-0.bin")).unwrap(), original);
            assert_eq!(fs::read(&lock).unwrap(), b"another writer");
            fs::remove_file(lock).unwrap();
        }
        let v = version(&c);
        let back = reset::preview_restore(&c, &v, &path).unwrap();
        assert_eq!(back.after, head);
        assert_eq!(
            back.files[0].next_index.as_ref().unwrap().oid.as_ref(),
            git(dir, &["hash-object", "--stdin"], b"B")
        );
        reset::restore(&c, &v, &path, &back.evidence).unwrap();
        assert_eq!(git(dir, &["rev-parse", "HEAD"], b""), head);
        assert_eq!(git(dir, &["show", ":file"], b""), "B");
        assert_eq!(fs::read(dir.join("file")).unwrap(), original);
        assert_eq!(fs::read(dir.join("untouched")).unwrap(), b"private");
    }
}

#[test]
fn a_pack_rejected_by_strict_verification_never_becomes_a_point() {
    let home = tempfile::tempdir().unwrap();
    let dir = home.path();
    let (_, target) = setup(dir, "--object-format=sha1");
    let storage = private();
    let path = storage.path().join("point");
    let head = git(dir, &["rev-parse", "HEAD"], b"");
    let blob = git(dir, &["rev-parse", "HEAD:file"], b"");
    let tree = support::tree(dir, &[("100644 blob", &blob, b"file")]);
    // A readable commit without an author is rejected by index-pack --strict.
    let bytes = format!("tree {tree}\nparent {head}\ncommitter A <a@b> 1234567890 +0000\n\nx\n");
    let bad = git(
        dir,
        &["hash-object", "--literally", "-w", "-t", "commit", "--stdin"],
        bytes.as_bytes(),
    );
    git(dir, &["update-ref", "HEAD", &bad], b"");
    let c = Checkout::open(dir).unwrap();
    let v = version(&c);
    let p = reset::preview(&c, &v, &target, Mode::Soft).unwrap();
    assert_eq!(
        reset::run(&c, &v, &target, Mode::Soft, &p.evidence, &path, u64::MAX),
        Err(Error::Recording)
    );
    assert!(!path.exists());
    assert_eq!(git(dir, &["rev-parse", "HEAD"], b""), bad);
    git(dir, &["update-ref", "HEAD", &head], b"");
    run(&Checkout::open(dir).unwrap(), &target, Mode::Soft, &path);
    assert_eq!(reset::point(&c, &path).unwrap().before, head);
}

#[test]
fn no_publication_without_a_new_private_archive_or_with_a_stale_approval() {
    let home = tempfile::tempdir().unwrap();
    let dir = home.path();
    let (c, target) = setup(dir, "--object-format=sha1");
    let storage = private();
    let path = storage.path().join("point");
    let v = version(&c);
    let p = reset::preview(&c, &v, &target, Mode::Hard).unwrap();
    let apply = || reset::run(&c, &v, &target, Mode::Hard, &p.evidence, &path, u64::MAX);
    assert_eq!(
        reset::run(&c, &v, &target, Mode::Hard, &p.evidence, &path, 1),
        Err(Error::TooLarge)
    );
    assert!(!path.exists());
    fs::write(&path, b"existing").unwrap();
    assert_eq!(apply(), Err(Error::Recording));
    assert_eq!(fs::read(&path).unwrap(), b"existing");
    fs::remove_file(&path).unwrap();
    assert_eq!(git(dir, &["show", ":file"], b""), "B");
    assert_eq!(git(dir, &["rev-parse", "HEAD"], b""), p.before);
    assert_eq!(fs::read(dir.join("file")).unwrap(), b"C\0");
    fs::write(dir.join("file"), b"Z\0").unwrap();
    assert_eq!(apply(), Err(Error::Changed));
    fs::write(dir.join("file"), b"C\0").unwrap();
    let check = || {
        let v = version(&c);
        let plan = reset::preview(&c, &v, &target, Mode::Mixed).unwrap();
        (v, plan.evidence)
    };
    git(dir, &["branch", "alias"], b"");
    let (v, expected) = check();
    git(dir, &["symbolic-ref", "HEAD", "refs/heads/alias"], b"");
    assert_eq!(
        reset::run(&c, &v, &target, Mode::Mixed, &expected, &path, u64::MAX),
        Err(Error::Changed)
    );
    assert_eq!(git(dir, &["rev-parse", "alias"], b""), p.before);
    let (v, expected) = check();
    git(dir, &["add", "file"], b"");
    assert_eq!(
        reset::run(&c, &v, &target, Mode::Mixed, &expected, &path, u64::MAX),
        Err(Error::Changed)
    );
    let (v, expected) = check();
    git(dir, &["update-ref", "HEAD", &target], b"");
    assert_eq!(
        reset::run(&c, &v, &target, Mode::Mixed, &expected, &path, u64::MAX),
        Err(Error::Changed)
    );
    assert!(!path.exists());
}

#[test]
fn partial_hard_reset_can_be_reversed_but_later_edits_and_broken_archives_are_refused() {
    let home = tempfile::tempdir().unwrap();
    let storage = private();
    let path = storage.path().join("point");
    let dir = home.path();
    let (c, target) = setup(dir, "--object-format=sha1");
    let head = git(dir, &["rev-parse", "HEAD"], b"");
    fs::write(dir.join("added"), b"new").unwrap();
    git(dir, &["add", "added"], b"");
    run(&c, &target, Mode::Hard, &path);
    assert!(!dir.join("added").exists());
    // Simulate interruption after installing the index, before updating HEAD.
    git(dir, &["update-ref", "HEAD", &head], b"");
    let c = Checkout::open(dir).unwrap();
    let v = version(&c);
    let p = reset::preview_restore(&c, &v, &path).unwrap();
    fs::write(dir.join("added"), b"later").unwrap();
    assert!(reset::restore(&c, &v, &path, &p.evidence).is_err());
    assert_eq!(fs::read(dir.join("added")).unwrap(), b"later");
    fs::remove_file(dir.join("added")).unwrap();
    let bytes = fs::read(&path).unwrap();
    fs::write(&path, &bytes[..bytes.len() - 1]).unwrap();
    assert!(reset::preview_restore(&c, &version(&c), &path).is_err());
    fs::write(&path, bytes).unwrap();
    let v = version(&c);
    let p = reset::preview_restore(&c, &v, &path).unwrap();
    reset::restore(&c, &v, &path, &p.evidence).unwrap();
    assert_eq!(fs::read(dir.join("added")).unwrap(), b"new");
    assert_eq!(git(dir, &["show", ":file"], b""), "B");
    assert_eq!(fs::read(dir.join("file")).unwrap(), b"C\0");
}
