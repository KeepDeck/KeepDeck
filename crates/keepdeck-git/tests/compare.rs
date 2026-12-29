use keepdeck_git::compare::{read, Kind, Side};
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::AtomicBool;

fn git(dir: &Path, args: &[&str], input: &[u8]) -> String {
    let mut child = Command::new("git")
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
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(input).unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success(), "{args:?}");
    String::from_utf8(output.stdout).unwrap().trim().into()
}

fn tree(dir: &Path, records: &[(&str, &str, &[u8])]) -> String {
    let mut bytes = Vec::new();
    for (mode, id, path) in records {
        write!(bytes, "{mode} {id}\t").unwrap();
        bytes.extend_from_slice(path);
        bytes.push(0);
    }
    git(dir, &["mktree", "-z"], &bytes)
}

#[test]
fn raw_changes_keep_both_sides_and_distinguish_empty_from_absent() {
    for format in ["sha1", "sha256"] {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        git(
            dir,
            &["init", "-q", &format!("--object-format={format}")],
            b"",
        );
        let empty = git(dir, &["hash-object", "-w", "--stdin"], b"");
        let copy = git(dir, &["hash-object", "-w", "--stdin"], b"copy");
        let moved = git(dir, &["hash-object", "-w", "--stdin"], b"moved");
        let regular = git(dir, &["hash-object", "-w", "--stdin"], b"regular");
        let original = tree(
            dir,
            &[
                ("100644 blob", &empty, b"empty"),
                ("100644 blob", &copy, "текст".as_bytes()),
                ("100755 blob", &moved, b"*\t\n\xfe"),
                ("100644 blob", &regular, b"mode"),
            ],
        );
        let root = git(dir, &["commit-tree", &original], b"root");
        let target = tree(
            dir,
            &[
                ("100644 blob", &regular, "текст".as_bytes()),
                ("100644 blob", &copy, b"new"),
                ("100755 blob", &moved, b"*\t\n\xff"),
                ("120000 blob", &copy, b"mode"),
                ("160000 commit", &root, b"module"),
            ],
        );
        let commit = git(dir, &["commit-tree", &target, "-p", &root], b"child");
        let active = AtomicBool::new(false);
        let added = read(dir, &root, None, &active).unwrap();
        assert_eq!(added.len(), 4);
        assert!(added
            .iter()
            .all(|c| c.kind == Kind::Added && c.before.is_none()));
        let changes = read(dir, &commit, Some(&root), &active).unwrap();
        let find = |kind| changes.iter().find(|c| c.kind == kind).unwrap();
        assert_eq!(changes.len(), 6);
        assert_eq!(find(Kind::Modified).after.as_ref().unwrap().oid, regular);
        let deleted = find(Kind::Deleted);
        assert_eq!(
            deleted.before,
            Some(Side {
                path: b"empty".to_vec(),
                mode: 0o100644,
                oid: empty
            })
        );
        assert_eq!(deleted.after, None);
        let link = find(Kind::Added).after.as_ref().unwrap();
        assert_eq!((link.mode, &link.oid), (0o160000, &root));
        assert_eq!(
            find(Kind::TypeChanged).after.as_ref().unwrap().mode,
            0o120000
        );
        for (kind, from, to, oid) in [
            (
                Kind::Renamed,
                b"*\t\n\xfe".as_slice(),
                b"*\t\n\xff".as_slice(),
                &moved,
            ),
            (Kind::Copied, "текст".as_bytes(), b"new", &copy),
        ] {
            let change = find(kind);
            assert_eq!(change.score, Some(100));
            let before = change.before.as_ref().unwrap();
            let after = change.after.as_ref().unwrap();
            assert_eq!((&before.oid, &after.oid), (oid, oid));
            assert_eq!((before.path.as_slice(), after.path.as_slice()), (from, to));
        }
        let short = &root[..if format == "sha256" { 40 } else { 12 }];
        assert!(read(dir, short, None, &active).is_err());
        assert!(read(dir, &root, Some(&root), &active).is_err());
        git(dir, &["tag", "-am", "initial", "start", &root], b"");
        let tag = git(dir, &["rev-parse", "start"], b"");
        assert!(read(dir, &tag, None, &active).is_err());
    }
}

#[test]
fn a_merge_uses_the_named_real_parent_even_at_a_shallow_boundary() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    git(dir, &["init", "-q"], b"");
    let blob = git(dir, &["hash-object", "-w", "--stdin"], b"data");
    let other = git(dir, &["hash-object", "-w", "--stdin"], b"other");
    let one = tree(dir, &[("100644 blob", &blob, b"file")]);
    let two = tree(dir, &[("100644 blob", &other, b"file")]);
    let left = git(dir, &["commit-tree", &one], b"left");
    let right = git(dir, &["commit-tree", &two], b"right");
    let unrelated = git(dir, &["commit-tree", &two], b"unrelated");
    let merge = git(
        dir,
        &["commit-tree", &one, "-p", &left, "-p", &right],
        format!("parent {unrelated}\n").as_bytes(),
    );
    git(dir, &["update-ref", "HEAD", &merge], b"");
    let active = AtomicBool::new(false);
    let partial = dir.join("shallow");
    git(
        dir,
        &[
            "clone",
            "-q",
            "--no-local",
            "--depth=1",
            "--no-checkout",
            ".",
            "shallow",
        ],
        b"",
    );
    assert!(read(&partial, &merge, None, &active).is_err());
    assert!(read(&partial, &merge, Some(&left), &active).is_err());
    git(dir, &["replace", &merge, &unrelated], b"");
    assert!(read(dir, &merge, Some(&unrelated), &active).is_err());
    assert!(read(dir, &merge, Some(&left), &active).unwrap().is_empty());
    let changes = read(dir, &merge, Some(&right), &active).unwrap();
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].kind, Kind::Modified);
    assert_eq!(changes[0].before.as_ref().unwrap().oid, other);
    assert_eq!(changes[0].after.as_ref().unwrap().oid, blob);
}

#[test]
fn partial_clone_skips_unchanged_sources_and_keeps_changes_without_blob_data() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    git(dir, &["init", "-q"], b"");
    git(dir, &["config", "uploadpack.allowFilter", "true"], b"");
    let first = git(dir, &["hash-object", "-w", "--stdin"], b"one");
    let second = git(dir, &["hash-object", "-w", "--stdin"], b"two");
    let stable = ("100644 blob", first.as_str(), b"stable".as_slice());
    let one = tree(dir, &[stable]);
    let two = tree(dir, &[stable, ("100644 blob", &first, b"old")]);
    let three = tree(dir, &[stable, ("100644 blob", &second, b"new")]);
    let base = git(dir, &["commit-tree", &one], b"base");
    let add = git(dir, &["commit-tree", &two, "-p", &base], b"add");
    let change = git(dir, &["commit-tree", &three, "-p", &add], b"change");
    git(dir, &["update-ref", "HEAD", &change], b"");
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
    let added = read(&partial, &add, Some(&base), &cancelled).unwrap();
    assert_eq!(added.len(), 1);
    assert_eq!(added[0].kind, Kind::Added);
    let changes = read(&partial, &change, Some(&add), &cancelled).unwrap();
    assert_eq!(changes.len(), 2);
    let new = changes.iter().find(|c| c.kind == Kind::Added).unwrap();
    let old = changes.iter().find(|c| c.kind == Kind::Deleted).unwrap();
    assert_eq!(new.after.as_ref().unwrap().oid, second);
    assert_eq!(old.before.as_ref().unwrap().oid, first);
    assert_eq!(missing(), 2);
}

#[test]
fn a_limit_or_cancellation_never_returns_a_partial_list() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    git(dir, &["init", "-q"], b"");
    let blob = git(dir, &["hash-object", "-w", "--stdin"], b"x");
    let mut bytes = Vec::new();
    for i in 0..8193 {
        write!(&mut bytes, "100644 blob {blob}\t{i:05}\0").unwrap();
    }
    let tree = git(dir, &["mktree", "-z"], &bytes);
    let root = git(dir, &["commit-tree", &tree], b"root");
    let before = keepdeck_git::spawns();
    assert!(read(dir, &root, None, &AtomicBool::new(true)).is_err());
    assert_eq!(keepdeck_git::spawns(), before);
    assert!(read(dir, &root, None, &AtomicBool::new(false)).is_err());
}
