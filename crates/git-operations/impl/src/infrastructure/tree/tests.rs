use super::*;
use crate::domain::wire::GitName;
use keepdeck_git::spawns;
use std::io::{Seek, Write};
use std::path::Path;
use std::process::Command;

fn git(dir: &Path, args: &[&str], input: &[u8]) -> String {
    let mut stdin = tempfile::tempfile().unwrap();
    stdin.write_all(input).unwrap();
    stdin.rewind().unwrap();
    let output = Command::new("git")
        .current_dir(dir)
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap())
        .env("HOME", dir)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_TEMPLATE_DIR", "")
        .args([
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.invalid",
        ])
        .args(args)
        .stdin(stdin)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().into()
}

// Build the tree directly. The filesystem need not support these names.
fn record(bytes: &mut Vec<u8>, mode: &str, oid: &str, name: &[u8]) {
    write!(bytes, "{mode} {oid}\t").unwrap();
    bytes.extend_from_slice(name);
    bytes.push(0);
}

fn open(checkout: &Checkout, commit: &str, path: &[u8]) -> Result<Page, GitFailure> {
    Walk::default().reader().read(checkout, commit, path)
}

#[test]
fn dropping_a_walk_interrupts_checkout_verification() {
    use std::os::unix::fs::PermissionsExt;
    use std::time::{Duration, Instant};
    use std::{env, fs, thread};

    const CHILD: &str = "KEEPDECK_TEST_VERIFY";
    if let Some(home) = env::var_os(CHILD) {
        let home = Path::new(&home);
        let ready = home.join("blocked");
        for (name, probe) in [("repo", "before"), ("new\nline", "after")] {
            let dir = home.join(name);
            fs::create_dir(&dir).unwrap();
            git(&dir, &["init", "-q"], b"");
            let tree = git(&dir, &["mktree"], b"");
            let commit = git(&dir, &["commit-tree", &tree], b"empty");
            let checkout = Checkout::open(&dir).unwrap();
            let arm = home.join("arm");
            fs::write(&arm, probe).unwrap();
            let walk = Walk::default();
            let reader = walk.reader();
            thread::scope(|scope| {
                let job = scope.spawn(|| reader.read(&checkout, &commit, b""));
                let limit = Duration::from_secs(5);
                let start = Instant::now();
                while !ready.exists() && !job.is_finished() && start.elapsed() < limit {
                    thread::yield_now();
                }
                assert!(ready.exists(), "rev-parse did not reach the blocking probe");
                let stopped = Instant::now();
                drop(walk);
                assert_eq!(job.join().unwrap().unwrap_err(), GitFailure::Stale);
                assert!(stopped.elapsed() < limit);
            });
            fs::remove_file(arm).unwrap();
            fs::remove_file(&ready).unwrap();
            checkout.verify().unwrap();
        }
        return;
    }

    // Keep the Git wrapper private to a child test process. Block the first
    // probe, then the last newline fallback after the listing has been read.
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path();
    let script = home.join("git");
    fs::write(
        &script,
        r#"#!/bin/sh
set -e
if [ -f "$HOME/arm" ]; then
    read_mode=$(cat "$HOME/arm")
    case "$read_mode $*" in
        "after "*' ls-tree '*) echo fallback > "$HOME/arm" ;;
        "before "*' rev-parse --path-format=absolute --is-inside-work-tree '*|\
        "fallback "*' rev-parse --path-format=absolute --git-common-dir')
            : > "$HOME/blocked"
            exec sleep 10 ;;
    esac
fi
PATH="${PATH#*:}" exec git "$@"
"#,
    )
    .unwrap();
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
    let path = env::var_os("PATH").unwrap();
    let status = Command::new(env::current_exe().unwrap())
        .args([
            "--exact",
            "infrastructure::tree::tests::dropping_a_walk_interrupts_checkout_verification",
        ])
        .env_clear()
        .env(CHILD, home)
        .env("HOME", home)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env(
            "PATH",
            env::join_paths(std::iter::once(home.to_owned()).chain(env::split_paths(&path)))
                .unwrap(),
        )
        .status()
        .unwrap();
    assert!(status.success());
    assert!(home.join("new\nline").is_dir());
}

#[test]
fn literal_byte_names_and_modes_in_both_object_formats() {
    for format in ["sha1", "sha256"] {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        git(
            dir,
            &["init", "-q", &format!("--object-format={format}")],
            b"",
        );
        let blob = git(dir, &["hash-object", "-w", "--stdin"], b"file");
        let mut files = Vec::new();
        for name in [b"*\t\n\xfe", b"*\t\n\xff"] {
            record(&mut files, "100755 blob", &blob, name);
        }
        let nested = git(dir, &["mktree", "-z"], &files);
        let other = git(dir, &["commit-tree", &nested], b"other");
        let mut root = Vec::new();
        record(&mut root, "040000 tree", &nested, b"*");
        record(&mut root, "040000 tree", &nested, b"\xfe");
        record(&mut root, "120000 blob", &blob, b"link");
        record(&mut root, "160000 commit", &other, b"module");
        let tree = git(dir, &["mktree", "-z"], &root);
        let commit = git(dir, &["commit-tree", &tree], b"root");
        git(dir, &["replace", &commit, &other], b"");
        let checkout = Checkout::open(dir).unwrap();
        let page = open(&checkout, &commit, b"").unwrap();
        assert_eq!((&page.commit, &page.tree), (&commit, &tree));
        assert_eq!(page.entries.len(), 4);
        assert!(!page.has_more);
        for (index, name, mode, kind, oid, size) in [
            (0, "*", 0o040000, GitTreeKind::Tree, &nested, None),
            (1, "link", 0o120000, GitTreeKind::Blob, &blob, Some(4)),
            (2, "module", 0o160000, GitTreeKind::Commit, &other, None),
        ] {
            assert_eq!(
                page.entries[index],
                GitTreeEntry {
                    path: GitName::Text(name.into()),
                    mode,
                    kind,
                    oid: oid.clone(),
                    size
                }
            );
        }
        for path in [b"*", b"\xfe"] {
            let page = open(&checkout, &commit, path).unwrap();
            assert_eq!(page.tree, nested);
            assert_eq!(page.entries.len(), 2);
            for (entry, suffix) in page.entries.iter().zip([0xfe, 0xff]) {
                let bytes = vec![path[0], b'/', b'*', b'\t', b'\n', suffix];
                assert_eq!(entry.path, GitName::Raw { bytes });
                assert_eq!(
                    (entry.mode, entry.size, &entry.oid),
                    (0o100755, Some(4), &blob)
                );
            }
        }
        for path in [b"module".as_slice(), b"link", b"../*", b"*/", b"\0"] {
            assert_eq!(
                open(&checkout, &commit, path).unwrap_err(),
                GitFailure::Unavailable
            );
        }
        let short = &commit[..if format == "sha256" { 40 } else { 12 }];
        for oid in [short, "HEAD", &tree, &blob] {
            assert_eq!(
                open(&checkout, oid, b"").unwrap_err(),
                GitFailure::Unavailable
            );
        }
        for (name, oid) in [("t", &tree), ("b", &blob), ("c", &commit)] {
            git(dir, &["tag", "-am", name, name, oid], b"");
            let tag = git(dir, &["rev-parse", name], b"");
            let result = open(&checkout, &tag, b"");
            if oid == &commit {
                assert_eq!(result.unwrap().commit, commit);
            } else {
                assert_eq!(result.unwrap_err(), GitFailure::Unavailable);
            }
        }
    }
}

#[test]
fn continuation_keeps_one_listing_and_budgets_the_prefix_on_every_row() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    git(dir, &["init", "-q"], b"");
    let blob = git(dir, &["hash-object", "-w", "--stdin"], b"");
    let mut files = Vec::new();
    for i in 0..513 {
        record(
            &mut files,
            "100644 blob",
            &blob,
            format!("{i:04}").as_bytes(),
        );
    }
    let tree = git(dir, &["mktree", "-z"], &files);
    let prefix = "\x01".repeat(1024);
    let mut root = Vec::new();
    record(&mut root, "040000 tree", &tree, prefix.as_bytes());
    let root = git(dir, &["mktree", "-z"], &root);
    let commit = git(dir, &["commit-tree", &root], b"initial");
    let other = git(dir, &["commit-tree", &tree], b"other");
    git(dir, &["update-ref", "HEAD", &commit], b"");
    git(dir, &["tag", "-am", "initial", "start", &commit], b"");
    let tag = git(dir, &["rev-parse", "start"], b"");
    let checkout = Checkout::open(dir).unwrap();
    let walk = Walk::default();
    let read = || walk.reader().read(&checkout, &tag, prefix.as_bytes());
    let mut page = read().unwrap();
    assert!(page.has_more);
    git(dir, &["update-ref", "HEAD", &other], b"");
    assert_eq!(
        walk.reader()
            .read(&checkout, &commit, prefix.as_bytes())
            .unwrap_err(),
        GitFailure::Stale
    );
    assert_eq!(
        walk.reader().read(&checkout, &tag, b"").unwrap_err(),
        GitFailure::Stale
    );
    let mut count = 0;
    loop {
        assert_eq!((&page.commit, &page.tree), (&commit, &tree));
        assert!(!page.entries.is_empty());
        assert!(page.entries.len() * prefix.len() * 6 < PAGE_BYTES);
        for entry in page.entries {
            assert_eq!(entry.path, GitName::Text(format!("{prefix}/{count:04}")));
            count += 1;
        }
        if !page.has_more {
            break;
        }
        let before = spawns();
        page = read().unwrap();
        assert_eq!(
            spawns() - before,
            2,
            "only checkout verification on both sides"
        );
    }
    assert_eq!(count, 513);
    assert_eq!(read().unwrap_err(), GitFailure::Stale);
    let first = open(&checkout, &other, b"").unwrap();
    assert_eq!(first.entries.len(), PAGE_ROWS);
    assert!(first.has_more);
}

#[test]
fn partial_clone_lists_every_page_without_fetching_missing_blobs() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    git(dir, &["init", "-q"], b"");
    git(dir, &["config", "uploadpack.allowFilter", "true"], b"");
    git(
        dir,
        &["config", "uploadpack.allowAnySHA1InWant", "true"],
        b"",
    );
    let small = git(dir, &["hash-object", "-w", "--stdin"], b"x");
    let mut files = Vec::new();
    for i in 0..134 {
        let name = format!("{i:03}");
        let blob = if i < 128 {
            small.clone()
        } else {
            git(dir, &["hash-object", "-w", "--stdin"], name.as_bytes())
        };
        record(&mut files, "100644 blob", &blob, name.as_bytes());
    }
    let tree = git(dir, &["mktree", "-z"], &files);
    let commit = git(dir, &["commit-tree", &tree], b"initial");
    git(dir, &["update-ref", "HEAD", &commit], b"");
    git(
        dir,
        &[
            "clone",
            "-q",
            "--no-local",
            "--no-checkout",
            "--filter=blob:limit=2",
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
    assert_eq!(missing(), 6);
    let checkout = Checkout::open(&partial).unwrap();
    let walk = Walk::default();
    let page = walk.reader().read(&checkout, &commit, b"").unwrap();
    assert_eq!(page.entries.len(), 128);
    assert!(page.has_more);
    assert_eq!(missing(), 6);
    let page = walk.reader().read(&checkout, &commit, b"").unwrap();
    assert_eq!(page.entries.len(), 6);
    assert!(!page.has_more);
    assert!(page
        .entries
        .iter()
        .all(|e| e.kind == GitTreeKind::Blob && e.size.is_none()));
    assert_eq!(missing(), 6);
}

#[test]
fn only_a_live_checkout_root_can_answer() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    git(dir, &["init", "-q"], b"");
    let tree = git(dir, &["mktree"], b"");
    let commit = git(dir, &["commit-tree", &tree], b"empty");
    let sub = dir.join("sub");
    std::fs::create_dir(&sub).unwrap();
    let folder = Checkout::open(&sub).unwrap();
    assert_eq!(
        open(&folder, &commit, b"").unwrap_err(),
        GitFailure::NotCheckout
    );
    let checkout = Checkout::open(dir).unwrap();
    let walk = Walk::default();
    let reader = walk.reader();
    drop(walk);
    let before = spawns();
    assert_eq!(
        reader.read(&checkout, &commit, b"").unwrap_err(),
        GitFailure::Stale
    );
    assert_eq!(spawns(), before);
    std::fs::rename(dir.join(".git"), dir.join("old")).unwrap();
    git(dir, &["init", "-q"], b"");
    assert_eq!(
        open(&checkout, &commit, b"").unwrap_err(),
        GitFailure::Changed
    );
}
