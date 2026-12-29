use super::*;
use keepdeck_git::blob::BLOB_MAX_BYTES;
use keepdeck_git::snapshot;
use std::fs;
use std::os::unix::fs::symlink;
use std::path::Path;
use std::process::Command;

fn git(repo: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .current_dir(repo)
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap())
        .env("HOME", repo)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_TEMPLATE_DIR", "")
        .args(args)
        .output()
        .unwrap();
    assert!(output.status.success(), "{args:?}: {output:?}");
    String::from_utf8(output.stdout)
        .unwrap()
        .trim_end()
        .to_owned()
}

#[test]
fn reads_only_the_named_blob_and_checks_the_size_before_requesting_bytes() {
    let temp = tempfile::tempdir().unwrap();
    let repo = temp.path();
    git(repo, &["init", "-q", "--object-format=sha256"]);
    let checkout = Checkout::open(repo).unwrap();
    let stopped = AtomicBool::new(false);
    let load = |oid: &str| blob(&checkout, oid, 0o100644, &stopped);
    let store = |bytes: &[u8]| {
        fs::write(repo.join("data"), bytes).unwrap();
        git(repo, &["hash-object", "-w", "data"])
    };
    let original = store(b"one");
    let other = store(b"two");
    git(repo, &["replace", &original, &other]);
    assert_eq!(load(&original), Ok(GitContent::Text { text: "one".into() }));
    assert_eq!(
        load(&store(&[])),
        Ok(GitContent::Text {
            text: String::new()
        })
    );
    assert_eq!(load(&store(&[0xff])), Ok(GitContent::Binary { size: 1 }));
    let tree = git(repo, &["write-tree"]);
    assert_eq!(load(&tree), Err(GitFailure::Unavailable));

    let size = BLOB_MAX_BYTES as u64;
    let full = store(&vec![0; BLOB_MAX_BYTES]);
    assert_eq!(load(&full), Ok(GitContent::Binary { size }));
    let large = store(&vec![0; BLOB_MAX_BYTES + 1]);
    let before = keepdeck_git::spawns();
    assert_eq!(load(&large), Ok(GitContent::TooLarge { size: size + 1 }));
    assert_eq!(keepdeck_git::spawns() - before, 2);

    stopped.store(true, Ordering::Release);
    let before = keepdeck_git::spawns();
    assert_eq!(load(&original), Err(GitFailure::Stale));
    assert_eq!(keepdeck_git::spawns(), before);
}

#[test]
fn binds_the_worktree_side_to_its_status_row_and_file_identity() {
    let temp = tempfile::tempdir().unwrap();
    let repo = temp.path();
    git(repo, &["init", "-q"]);
    let selected = repo.join("app");
    fs::create_dir(&selected).unwrap();
    fs::write(selected.join("a"), "staged").unwrap();
    git(repo, &["add", "app/a"]);
    let name = "b*\t\n ";
    let file = selected.join(name);
    fs::write(&file, "first").unwrap();
    let checkout = Checkout::open(&selected).unwrap();
    let snapshot = snapshot::read(&checkout, false).unwrap();
    let [entry] = snapshot.worktree.as_slice() else {
        panic!("only the untracked row has a worktree change");
    };
    assert_eq!(
        snapshot.status.entries[entry.index].path.as_ref(),
        name.as_bytes()
    );
    let read = |stop| worktree(&checkout, entry, &AtomicBool::new(stop));
    assert_eq!(
        read(false),
        Ok(GitContent::Text {
            text: "first".into()
        })
    );
    assert_eq!(read(true), Err(GitFailure::Stale));

    let replacement = repo.join("new");
    fs::write(&replacement, "other").unwrap();
    fs::rename(replacement, &file).unwrap();
    assert_eq!(read(false), Err(GitFailure::Stale));
    fs::write(&file, vec![0; BLOB_MAX_BYTES + 1]).unwrap();
    let next = snapshot::read(&checkout, false).unwrap();
    assert_eq!(
        worktree(&checkout, &next.worktree[0], &AtomicBool::new(false)),
        Ok(GitContent::TooLarge {
            size: BLOB_MAX_BYTES as u64 + 1
        })
    );
}

#[test]
fn distinguishes_an_emulated_symlink_from_a_regular_file_replacing_it() {
    let temp = tempfile::tempdir().unwrap();
    let repo = temp.path();
    git(repo, &["init", "-q"]);
    let link = repo.join("link");
    symlink("target", &link).unwrap();
    git(repo, &["add", "link"]);
    git(
        repo,
        &[
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.invalid",
            "commit",
            "-qm",
            "link",
        ],
    );
    git(repo, &["config", "core.symlinks", "false"]);
    fs::remove_file(&link).unwrap();
    git(repo, &["restore", "link"]);
    assert!(link.is_file());
    fs::write(&link, "other target").unwrap();

    let checkout = Checkout::open(repo).unwrap();
    let read = |expected| {
        let snapshot = snapshot::read(&checkout, false).unwrap();
        assert_eq!(snapshot.status.entries[0].unstaged, expected);
        worktree(&checkout, &snapshot.worktree[0], &AtomicBool::new(false))
    };
    assert_eq!(read('M'), Ok(GitContent::Symlink));
    git(repo, &["config", "core.symlinks", "true"]);
    assert_eq!(
        read('T'),
        Ok(GitContent::Text {
            text: "other target".into()
        })
    );
}

#[test]
fn never_follows_a_link_or_reads_a_submodule_as_a_blob() {
    let temp = tempfile::tempdir().unwrap();
    let repo = temp.path();
    git(repo, &["init", "-q"]);
    let outside = tempfile::tempdir().unwrap();
    fs::write(outside.path().join("file"), "private").unwrap();
    let dir = repo.join("inside");
    fs::create_dir(&dir).unwrap();
    fs::write(dir.join("file"), "visible").unwrap();
    symlink(outside.path().join("file"), repo.join("link")).unwrap();
    let checkout = Checkout::open(repo).unwrap();
    let snapshot = snapshot::read(&checkout, false).unwrap();
    let stop = AtomicBool::new(false);
    let [file, link] = snapshot.worktree.as_slice() else {
        panic!("expected both the file and link");
    };
    assert_eq!(worktree(&checkout, link, &stop), Ok(GitContent::Symlink));
    // The target still has the expected inode, so only refusing the
    // intermediate link can prevent an out-of-scope read.
    let moved = outside.path().join("moved");
    fs::rename(&dir, &moved).unwrap();
    symlink(moved, &dir).unwrap();
    assert!(worktree(&checkout, file, &stop).is_err());

    let oid = git(repo, &["hash-object", "-w", "--stdin"]);
    assert_eq!(
        blob(&checkout, &oid, 0o120000, &stop),
        Ok(GitContent::Symlink)
    );
    assert_eq!(
        blob(&checkout, &oid, 0o160000, &stop),
        Ok(GitContent::Gitlink)
    );
}
