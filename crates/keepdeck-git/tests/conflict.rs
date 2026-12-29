#![cfg(unix)]
mod support;

use keepdeck_git::{
    checkout::Checkout,
    conflict::{read, save, Block, Error, MAX_BYTES},
    snapshot,
};
use std::fs;
use std::os::unix::fs::{symlink, PermissionsExt};
use std::path::Path;
use std::process::Command;
use std::sync::atomic::AtomicBool;
use support::git;

const FIRST: &str = "sub/first\nfile";
const SECOND: &str = "second";
const BETWEEN: &str = "=======\r\n<<<<<<< ours\r\n||||||| base\r\n>>>>>>> theirs\r\n";
static ACTIVE: AtomicBool = AtomicBool::new(false);

fn body(side: &str) -> String {
    format!("start\r\n{side}1\r\n{BETWEEN}{side}2\r\n{BETWEEN}{side}3")
}

fn conflicted() -> (tempfile::TempDir, Checkout) {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path();
    git(repo, &["init", "-q", "-b", "main"], b"");
    let blob = git(
        repo,
        &["hash-object", "-w", "--stdin"],
        body("base").as_bytes(),
    );
    let subtree = support::tree(repo, &[("100644 blob", &blob, b"first\nfile")]);
    git(repo, &["read-tree", "--prefix=sub/", "-u", &subtree], b"");
    git(repo, &["commit", "-qm", "base"], b"");
    for branch in ["theirs", "ours"] {
        if branch == "theirs" {
            git(repo, &["checkout", "-qb", "side"], b"");
        } else {
            git(repo, &["checkout", "-q", "main"], b"");
        }
        fs::write(repo.join(FIRST), body(branch)).unwrap();
        fs::write(repo.join(SECOND), branch).unwrap();
        git(repo, &["add", "."], b"");
        git(repo, &["commit", "-qm", branch], b"");
    }
    let merge = Command::new("git")
        .current_dir(repo)
        .env_clear()
        .env("HOME", repo)
        .env("PATH", keepdeck_env::augmented_path())
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .args([
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.invalid",
            "merge",
            "side",
        ])
        .output()
        .unwrap();
    assert_eq!(merge.status.code(), Some(1));
    let checkout = Checkout::open(repo).unwrap();
    (dir, checkout)
}

fn row(checkout: &Checkout, name: &str) -> (String, usize) {
    let snap = snapshot::read(checkout, true).unwrap();
    let row = snap
        .status
        .entries
        .iter()
        .position(|e| e.path.as_ref() == name.as_bytes())
        .unwrap();
    (snap.version, row)
}

fn file(repo: &Path) -> Vec<u8> {
    fs::read(repo.join(FIRST)).unwrap()
}

#[test]
fn three_blocks_keep_literal_markers_crlf_and_no_final_lf_after_a_manual_save() {
    let (dir, checkout) = conflicted();
    let repo = dir.path();
    let path = repo.join(FIRST);
    let hooks = repo.join(".git/hooks");
    fs::create_dir_all(&hooks).unwrap();
    for event in ["post-index-change", "reference-transaction"] {
        let hook = hooks.join(event);
        fs::write(&hook, "#!/bin/sh\necho ran > ran\n").unwrap();
        fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();
    }
    fs::set_permissions(&path, fs::Permissions::from_mode(0o751)).unwrap();
    fs::write(&path, "edited outside\r\n").unwrap();
    let index = fs::read(repo.join(".git/index")).unwrap();
    let second = fs::read(repo.join(SECOND)).unwrap();
    let (version, i) = row(&checkout, FIRST);
    let doc = read(&checkout, &version, i, &ACTIVE).unwrap();
    assert_eq!(doc.working, "edited outside\r\n");
    let mut expected = vec![Block::Common("start\r\n".into())];
    for n in 1..=3 {
        let suffix = if n == 3 { "" } else { "\r\n" };
        expected.push(Block::Conflict {
            ours: format!("ours{n}{suffix}"),
            base: format!("base{n}{suffix}"),
            theirs: format!("theirs{n}{suffix}"),
        });
        if n < 3 {
            expected.push(Block::Common(BETWEEN.into()));
        }
    }
    assert_eq!(doc.blocks, expected);
    let (_, j) = row(&checkout, SECOND);
    let other = read(&checkout, &version, j, &ACTIVE).unwrap();
    assert_eq!(
        other.blocks,
        [Block::Conflict {
            ours: "ours".into(),
            base: String::new(),
            theirs: "theirs".into()
        }]
    );
    assert_eq!(
        save(&checkout, &version, j, &doc.token, "bad"),
        Err(Error::Changed)
    );
    let result = format!("start\r\nours1\r\n{BETWEEN}manual\r\n{BETWEEN}theirs3");
    save(&checkout, &version, i, &doc.token, &result).unwrap();
    assert_eq!(file(repo), result.as_bytes());
    assert_eq!(
        fs::metadata(path).unwrap().permissions().mode() & 0o777,
        0o751
    );
    assert_eq!(fs::read(repo.join(SECOND)).unwrap(), second);
    assert_eq!(fs::read(repo.join(".git/index")).unwrap(), index);
    assert!(!repo.join(".git/index.lock").exists());
    assert_eq!(
        save(&checkout, &version, i, &doc.token, "retry"),
        Err(Error::Changed)
    );
    let reopened = Checkout::open(repo).unwrap();
    let (fresh, i) = row(&reopened, FIRST);
    let doc = read(&reopened, &fresh, i, &ACTIVE).unwrap();
    assert_eq!(doc.working, result);
    assert_eq!(doc.blocks, expected);
    assert!(!repo.join("ran").exists());
}

#[test]
fn external_edits_replacements_and_staging_make_the_old_save_stale() {
    let (dir, checkout) = conflicted();
    let repo = dir.path();
    let path = repo.join(FIRST);
    let (version, i) = row(&checkout, FIRST);
    let doc = read(&checkout, &version, i, &ACTIVE).unwrap();
    let lock = repo.join(".git/index.lock");
    fs::write(&lock, "another writer").unwrap();
    assert_eq!(
        save(&checkout, &version, i, &doc.token, "bad"),
        Err(Error::Busy)
    );
    assert_eq!(fs::read(&lock).unwrap(), b"another writer");
    fs::remove_file(lock).unwrap();
    fs::write(&path, "new contents").unwrap();
    assert_eq!(
        save(&checkout, &version, i, &doc.token, "bad"),
        Err(Error::Changed)
    );
    assert_eq!(file(repo), b"new contents");
    let (fresh, i) = row(&checkout, FIRST);
    let current = read(&checkout, &fresh, i, &ACTIVE).unwrap();
    assert_eq!(
        save(&checkout, &fresh, i, &doc.token, "bad"),
        Err(Error::Changed)
    );
    let replacement = repo.join("replacement");
    fs::write(&replacement, "new contents").unwrap();
    fs::rename(replacement, &path).unwrap();
    assert_eq!(
        save(&checkout, &fresh, i, &current.token, "bad"),
        Err(Error::Changed)
    );
    let (fresh, i) = row(&checkout, FIRST);
    let current = read(&checkout, &fresh, i, &ACTIVE).unwrap();
    git(repo, &["add", FIRST], b"");
    let staged = fs::read(repo.join(".git/index")).unwrap();
    assert_eq!(
        save(&checkout, &fresh, i, &current.token, "bad"),
        Err(Error::Changed)
    );
    assert_eq!(fs::read(repo.join(".git/index")).unwrap(), staged);
    assert_eq!(file(repo), b"new contents");
}

#[test]
fn neither_leaf_nor_ancestor_links_can_redirect_saves() {
    let (dir, checkout) = conflicted();
    let repo = dir.path();
    let outside = tempfile::tempdir().unwrap();
    let path = outside.path().join("first\nfile");
    fs::write(&path, "protected").unwrap();
    let (version, i) = row(&checkout, FIRST);
    let doc = read(&checkout, &version, i, &ACTIVE).unwrap();
    fs::remove_file(repo.join(FIRST)).unwrap();
    symlink(&path, repo.join(FIRST)).unwrap();
    assert!(save(&checkout, &version, i, &doc.token, "bad").is_err());
    assert!(repo.join(FIRST).is_symlink());
    fs::rename(repo.join("sub"), repo.join("old")).unwrap();
    symlink(outside.path(), repo.join("sub")).unwrap();
    assert!(save(&checkout, &version, i, &doc.token, "bad").is_err());
    assert_eq!(fs::read(path).unwrap(), b"protected");
}

#[test]
fn refuse_binary_oversized_and_cancelled_input_without_exposing_a_partial_document() {
    let (dir, checkout) = conflicted();
    let repo = dir.path();
    let (version, i) = row(&checkout, FIRST);
    assert!(read(&checkout, &version, i, &AtomicBool::new(true)).is_err());
    let doc = read(&checkout, &version, i, &ACTIVE).unwrap();
    assert_eq!(
        save(&checkout, &version, i, &doc.token, "a\0b"),
        Err(Error::Unsupported)
    );
    let large = "x".repeat(MAX_BYTES + 1);
    assert_eq!(
        save(&checkout, &version, i, &doc.token, &large),
        Err(Error::TooLarge)
    );
    assert_eq!(file(repo), doc.working.as_bytes());
    for (bytes, expected) in [
        (large.as_bytes(), Error::TooLarge),
        (b"a\0b", Error::Unsupported),
        (b"\xff", Error::Unsupported),
    ] {
        fs::write(repo.join(FIRST), bytes).unwrap();
        let (version, i) = row(&checkout, FIRST);
        assert!(matches!(read(&checkout, &version, i, &ACTIVE), Err(e) if e == expected));
    }
}
