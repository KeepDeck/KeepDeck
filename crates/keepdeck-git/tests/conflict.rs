#![cfg(unix)]
mod support;

use keepdeck_git::{
    checkout::Checkout,
    conflict::{read, resolve, save, Block, Choice, Error, MAX_BYTES},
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
    merge(repo);
    let checkout = Checkout::open(repo).unwrap();
    (dir, checkout)
}

fn merge(repo: &Path) {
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
    assert_eq!(
        resolve(&reopened, &fresh, i, Choice::Working, Some("bad")),
        Err(Error::Changed)
    );
    // Saving preserves literal markers. Resolving working text is stricter.
    assert_eq!(
        resolve(&reopened, &fresh, i, Choice::Working, Some(&doc.token)),
        Err(Error::Unsupported)
    );
    let result = "manual\r\nfinal";
    save(&reopened, &fresh, i, &doc.token, result).unwrap();
    let (fresh, i) = row(&reopened, FIRST);
    let doc = read(&reopened, &fresh, i, &ACTIVE).unwrap();
    resolve(&reopened, &fresh, i, Choice::Working, Some(&doc.token)).unwrap();
    assert_eq!(git(repo, &["show", &format!(":{FIRST}")], b""), result);
    assert_eq!(file(repo), result.as_bytes());
    assert!(git(repo, &["ls-files", "-u"], b"").contains(SECOND));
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

fn choose(checkout: &Checkout, path: &str, choice: Choice) -> Result<(), Error> {
    let (version, i) = row(checkout, path);
    resolve(checkout, &version, i, choice, None)
}

#[test]
fn working_rejects_remaining_markers_even_after_edits() {
    let (dir, checkout) = conflicted();
    let repo = dir.path();
    let path = repo.join(SECOND);
    let index = repo.join(".git/index");
    let before = fs::read(&index).unwrap();
    let edited = fs::read_to_string(&path).unwrap().replace("ours", "manual");
    assert!(edited.contains("<<<<<<< HEAD\nmanual"));
    let reject = |contents: &str| {
        fs::write(&path, contents).unwrap();
        assert_eq!(
            choose(&checkout, SECOND, Choice::Working),
            Err(Error::Unsupported),
            "{contents:?}"
        );
        assert_eq!(fs::read(&path).unwrap(), contents.as_bytes());
        assert_eq!(fs::read(&index).unwrap(), before);
    };
    reject(&edited);
    reject("edited\n<<<<<<< HEAD\r\n");
    reject("edited\n||||||| base\n");
    reject("edited\n=======\r\n");
    reject("edited\n>>>>>>> side");
    fs::write(
        repo.join(".gitattributes"),
        "second conflict-marker-size=4\n",
    )
    .unwrap();
    reject("edited\n<<<< HEAD\n");
}

#[test]
fn binary_add_mode_and_delete_conflicts_publish_only_the_chosen_path() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path();
    git(repo, &["init", "-q", "-b", "main"], b"");
    for name in ["move", "modify", "gone"] {
        fs::write(repo.join(name), name).unwrap();
    }
    git(repo, &["add", "."], b"");
    git(repo, &["commit", "-qm", "root"], b"");
    git(repo, &["checkout", "-qb", "side"], b"");
    git(repo, &["rm", "-q", "move", "modify", "gone"], b"");
    let binary = repo.join("binary");
    fs::write(&binary, b"theirs\0\xff").unwrap();
    fs::set_permissions(&binary, fs::Permissions::from_mode(0o755)).unwrap();
    git(repo, &["add", "binary"], b"");
    git(repo, &["commit", "-qm", "delete"], b"");
    git(repo, &["checkout", "-q", "main"], b"");
    git(repo, &["mv", "move", "moved"], b"");
    fs::write(&binary, b"ours\0\xff").unwrap();
    fs::write(repo.join("modify"), b"modified").unwrap();
    fs::write(repo.join("gone"), b"absent").unwrap();
    git(repo, &["add", "."], b"");
    git(repo, &["commit", "-qm", "rename"], b"");
    merge(repo);
    let checkout = Checkout::open(repo).unwrap();
    let index = repo.join(".git/index");
    let before = fs::read(&index).unwrap();
    assert_eq!(
        choose(&checkout, "binary", Choice::Delete),
        Err(Error::Unsupported)
    );
    assert_eq!(fs::read(&index).unwrap(), before);
    let theirs = git(repo, &["rev-parse", ":3:binary"], b"");
    choose(&checkout, "binary", Choice::Theirs).unwrap();
    assert_eq!(fs::read(&binary).unwrap(), b"theirs\0\xff");
    assert_ne!(
        fs::metadata(binary).unwrap().permissions().mode() & 0o100,
        0
    );
    assert_eq!(git(repo, &["rev-parse", ":binary"], b""), theirs);
    assert!(git(repo, &["ls-files", "-s", "binary"], b"").starts_with("100755 "));
    assert_eq!(git(repo, &["show", ":2:moved"], b""), "move");
    let before = fs::read(&index).unwrap();
    assert_eq!(
        choose(&checkout, "moved", Choice::Theirs),
        Err(Error::Unsupported)
    );
    assert_eq!(fs::read(&index).unwrap(), before);
    assert_eq!(fs::read(repo.join("moved")).unwrap(), b"move");
    choose(&checkout, "moved", Choice::Delete).unwrap();
    assert!(!repo.join("moved").exists());
    assert!(git(repo, &["ls-files", "move", "moved"], b"").is_empty());
    choose(&checkout, "modify", Choice::Ours).unwrap();
    assert_eq!(git(repo, &["show", ":modify"], b""), "modified");
    fs::remove_file(repo.join("gone")).unwrap();
    assert_eq!(
        choose(&checkout, "gone", Choice::Working),
        Err(Error::Unsupported)
    );
    choose(&checkout, "gone", Choice::Delete).unwrap();
    assert!(git(repo, &["ls-files", "-u"], b"").is_empty());
    assert!(git(repo, &["diff", "--name-only"], b"").is_empty());
}

#[test]
fn external_working_edits_require_a_refresh_and_preserve_unrelated_index_data() {
    let (dir, checkout) = conflicted();
    let repo = dir.path();
    let path = repo.join(SECOND);
    let (version, i) = row(&checkout, SECOND);
    fs::write(&path, "edited").unwrap();
    assert_eq!(
        resolve(&checkout, &version, i, Choice::Ours, None),
        Err(Error::Changed)
    );
    let (version, i) = row(&checkout, SECOND);
    let lock = repo.join(".git/index.lock");
    fs::write(&lock, "busy").unwrap();
    assert_eq!(
        resolve(&checkout, &version, i, Choice::Theirs, None),
        Err(Error::Busy)
    );
    assert_eq!(fs::read(&lock).unwrap(), b"busy");
    fs::remove_file(lock).unwrap();
    git(repo, &["add", FIRST], b"");
    let index = repo.join(".git/index");
    let before = fs::read(&index).unwrap();
    assert_eq!(
        resolve(&checkout, &version, i, Choice::Ours, None),
        Err(Error::Changed)
    );
    assert_eq!(fs::read(index).unwrap(), before);
    assert_eq!(fs::read(&path).unwrap(), b"edited");
    let foreign = git(repo, &["rev-parse", &format!(":{FIRST}")], b"");
    choose(&checkout, SECOND, Choice::Working).unwrap();
    assert_eq!(git(repo, &["show", ":second"], b""), "edited");
    assert_eq!(
        git(repo, &["rev-parse", &format!(":{FIRST}")], b""),
        foreign
    );
}

#[test]
fn protected_metadata_and_symlinks_refuse_replacement_but_working_keeps_attributes() {
    use rustix::fs::{fgetxattr, fsetxattr, XattrFlags};
    let (dir, checkout) = conflicted();
    let repo = dir.path();
    let index = repo.join(".git/index");
    let before = fs::read(&index).unwrap();
    let path = repo.join(SECOND);
    let original = fs::read(&path).unwrap();
    let handle = fs::File::open(&path).unwrap();
    fsetxattr(&handle, "user.keepdeck", b"custom", XattrFlags::empty()).unwrap();
    let (version, i) = row(&checkout, SECOND);
    let doc = read(&checkout, &version, i, &ACTIVE).unwrap();
    assert_eq!(
        save(&checkout, &version, i, &doc.token, "bad"),
        Err(Error::Unsupported)
    );
    assert_eq!(
        choose(&checkout, SECOND, Choice::Theirs),
        Err(Error::Unsupported)
    );
    assert_eq!(fs::read(&path).unwrap(), original);
    assert_eq!(fs::read(&index).unwrap(), before);
    fs::write(&path, "edited outside").unwrap();
    choose(&checkout, SECOND, Choice::Working).unwrap();
    let mut attr = [0; 6];
    fgetxattr(
        fs::File::open(&path).unwrap(),
        "user.keepdeck",
        &mut attr[..],
    )
    .unwrap();
    assert_eq!(&attr, b"custom");
    let before = fs::read(&index).unwrap();
    fs::remove_file(repo.join(FIRST)).unwrap();
    symlink(&path, repo.join(FIRST)).unwrap();
    assert_eq!(
        choose(&checkout, FIRST, Choice::Ours),
        Err(Error::Unsupported)
    );
    assert!(repo.join(FIRST).is_symlink());
    assert_eq!(fs::read(path).unwrap(), b"edited outside");
    assert_eq!(fs::read(index).unwrap(), before);
}

#[test]
fn gitlink_choice_updates_only_the_index_and_leaves_the_directory_alone() {
    let (dir, checkout) = conflicted();
    let repo = dir.path();
    let ours = git(repo, &["rev-parse", "HEAD"], b"");
    let theirs = git(repo, &["rev-parse", "side"], b"");
    let records = format!("160000 {ours} 2\tmodule\n160000 {theirs} 3\tmodule\n");
    git(repo, &["update-index", "--index-info"], records.as_bytes());
    fs::create_dir(repo.join("module")).unwrap();
    let local = repo.join("module/untracked");
    fs::write(&local, "local").unwrap();
    assert_eq!(
        choose(&checkout, "module", Choice::Working),
        Err(Error::Unsupported)
    );
    choose(&checkout, "module", Choice::Theirs).unwrap();
    assert_eq!(git(repo, &["rev-parse", ":module"], b""), theirs);
    assert_eq!(fs::read(local).unwrap(), b"local");
}

#[test]
fn configured_clean_filters_cannot_run_or_resolve_the_path() {
    let (dir, checkout) = conflicted();
    let repo = dir.path();
    fs::write(repo.join(".gitattributes"), "second filter=unsafe\n").unwrap();
    git(
        repo,
        &["config", "filter.unsafe.clean", "touch ran; cat"],
        b"",
    );
    let index = repo.join(".git/index");
    let before = fs::read(&index).unwrap();
    let file = fs::read(repo.join(SECOND)).unwrap();
    for choice in [Choice::Working, Choice::Ours] {
        assert_eq!(choose(&checkout, SECOND, choice), Err(Error::Unsupported));
    }
    assert!(!repo.join("ran").exists());
    assert_eq!(fs::read(repo.join(SECOND)).unwrap(), file);
    assert_eq!(fs::read(index).unwrap(), before);
}

#[cfg(target_os = "macos")]
#[test]
fn custom_acl_is_not_removed_by_either_save_or_resolution() {
    let (dir, checkout) = conflicted();
    let repo = dir.path();
    let path = repo.join(SECOND);
    assert!(Command::new("/bin/chmod")
        .args(["+a", "everyone allow read"])
        .arg(&path)
        .status()
        .unwrap()
        .success());
    let before = fs::read(&path).unwrap();
    let (version, i) = row(&checkout, SECOND);
    let doc = read(&checkout, &version, i, &ACTIVE).unwrap();
    assert_eq!(
        save(&checkout, &version, i, &doc.token, "bad"),
        Err(Error::Unsupported)
    );
    assert_eq!(
        choose(&checkout, SECOND, Choice::Theirs),
        Err(Error::Unsupported)
    );
    assert_eq!(fs::read(&path).unwrap(), before);
}
