use super::*;
use crate::{cmd, operation::control::Outcome};

const NEW: &str = "refs/remotes/origin/nested/new";

fn deadline() -> Instant {
    Instant::now() + cmd::GIT_TIMEOUT
}

#[test]
fn publish_the_reviewed_pack_offline_and_prune_only_the_selected_packed_ref() {
    for format in ["--object-format=sha1", "--object-format=sha256"] {
        let local = tempfile::tempdir().unwrap();
        let dir = local.path();
        let (main, old) = init(dir, format);
        git(dir, &["update-ref", OLD, &old], b"");
        git(dir, &["update-ref", "refs/remotes/other/old", &old], b"");
        git(dir, &["pack-refs", "--all"], b"");
        let checkout = if format.ends_with("256") {
            git(dir, &["worktree", "add", "-qb", "topic", "linked"], b"");
            Checkout::open(&dir.join("linked")).unwrap()
        } else {
            main
        };
        let tree = checkout.selected();
        fs::write(tree.join("file"), b"staged").unwrap();
        git(tree, &["add", "file"], b"");
        fs::write(tree.join("file"), b"working").unwrap();
        let snapshot = || {
            (
                git(tree, &["rev-parse", "HEAD"], b""),
                fs::read(checkout.layout().private.join("HEAD")).unwrap(),
                fs::read(checkout.layout().private.join("index")).unwrap(),
                fs::read(tree.join("file")).unwrap(),
            )
        };
        let before = snapshot();
        let remote = tempfile::tempdir().unwrap();
        let id = server(remote.path(), format);
        git(
            remote.path(),
            &["update-ref", "refs/heads/nested/new", &id],
            b"",
        );
        let plan = fetch(&checkout, remote.path(), true).unwrap();
        drop(remote);
        let receipt = plan.receipt();
        let state = || observe(&checkout, &receipt.remote, &receipt.destination).unwrap();
        assert_eq!(state(), receipt.before);
        assert_ne!(receipt.before, receipt.after);
        assert_eq!(
            plan.publish(&checkout, 10, |lost| {
                assert_eq!(state(), receipt.before);
                assert_eq!(lost, Some(vec![old.clone()]));
                Ok(())
            }),
            Ok(Outcome::Completed)
        );
        assert_eq!(state(), receipt.after);
        assert_eq!(snapshot(), before);
        assert_eq!(git(dir, &["symbolic-ref", HEAD], b""), MAIN);
        for name in [MAIN, NEW] {
            assert_eq!(git(dir, &["rev-parse", name], b""), id);
            assert_eq!(git(dir, &["cat-file", "-t", name], b""), "commit");
        }
        assert_eq!(git(dir, &["for-each-ref", OLD], b""), "");
        assert_eq!(git(dir, &["rev-parse", "refs/remotes/other/old"], b""), old);
        assert!(!checkout.layout().private.join("FETCH_HEAD").exists());
        assert!(fs::read_dir(checkout.layout().common.join("objects/pack"))
            .unwrap()
            .all(|e| !e.unwrap().file_name().to_string_lossy().ends_with(".keep")));
    }
}

#[test]
fn fetch_rejects_an_empty_tracking_directory_alias_after_preview() {
    let local = tempfile::tempdir().unwrap();
    let dir = local.path();
    let (checkout, old) = init(dir, "--object-format=sha1");
    let remote = tempfile::tempdir().unwrap();
    let tip = server(remote.path(), "--object-format=sha1");
    git(remote.path(), &["update-ref", "refs/heads/feature/api", &tip], b"");
    let plan = fetch(&checkout, remote.path(), false).unwrap();
    let alias = dir.join(".git/refs/remotes/origin/Feature");
    fs::create_dir(&alias).unwrap();
    assert_eq!(plan.publish(&checkout, 10, |_| Ok(())), Err(Unsupported));
    assert_eq!(fetch(&checkout, remote.path(), false).err(), Some(Unsupported));
    assert!(alias.read_dir().unwrap().next().is_none());
    assert_eq!(git(dir, &["rev-parse", MAIN], b""), old);
    assert_eq!(git(dir, &["for-each-ref", "refs/remotes/origin/feature/api"], b""), "");
}

#[test]
fn replacing_a_direct_ref_with_a_same_oid_alias_aborts_the_whole_prepared_batch() {
    let local = tempfile::tempdir().unwrap();
    let dir = local.path();
    let (checkout, old) = init(dir, "--object-format=sha1");
    git(dir, &["update-ref", OLD, &old], b"");
    let remote = tempfile::tempdir().unwrap();
    let id = server(remote.path(), "--object-format=sha1");
    git(
        remote.path(),
        &["update-ref", "refs/heads/nested/new", &id],
        b"",
    );
    let plan = fetch(&checkout, remote.path(), true).unwrap();
    let imported = plan.import(&checkout, deadline()).unwrap();
    assert_eq!(
        plan.write_refs(&checkout, imported.as_ref(), Instant::now()),
        Err(Timeout)
    );
    // Replace the source after the caller's last unlocked observation.
    git(dir, &["symbolic-ref", MAIN, "refs/heads/main"], b"");
    assert!(matches!(
        plan.write_refs(&checkout, imported.as_ref(), deadline()),
        Err(Unsupported | Changed)
    ));
    assert_eq!(git(dir, &["symbolic-ref", MAIN], b""), "refs/heads/main");
    assert_eq!(git(dir, &["rev-parse", "refs/heads/main"], b""), old);
    assert_eq!(git(dir, &["rev-parse", OLD], b""), old);
    assert_eq!(git(dir, &["for-each-ref", NEW], b""), "");
    assert!(!dir.join(".git/refs/remotes/origin/main.lock").exists());
}

fn pack_contents(dir: &Path) -> Vec<Vec<String>> {
    let mut packs = Vec::new();
    for entry in fs::read_dir(dir.join(".git/objects/pack")).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|ext| ext == "idx") {
            let rows = git(dir, &["show-index"], &fs::read(path).unwrap());
            let mut ids: Vec<_> = rows
                .lines()
                .map(|line| line.split_whitespace().nth(1).unwrap().to_owned())
                .collect();
            ids.sort();
            packs.push(ids);
        }
    }
    packs.sort();
    packs
}

#[test]
fn successive_publications_store_only_new_objects_including_the_second_parent() {
    let local = tempfile::tempdir().unwrap();
    let dir = &local.path().join("checkout: one");
    fs::create_dir(dir).unwrap();
    let format = "--object-format=sha1";
    let (checkout, _) = init(dir, format);
    let remote = tempfile::tempdir().unwrap();
    let repo = remote.path();
    let root = server(repo, format);
    let blob = git(repo, &["hash-object", "-w", "--stdin"], b"shared");
    let tree = support::tree(repo, &[("100644 blob", &blob, b"file[*]\t\n")]);
    let first = git(repo, &["commit-tree", &tree, "-p", &root, "-m", "one"], b"");
    git(repo, &["update-ref", "refs/heads/main", &first], b"");
    let initial = fetch(&checkout, repo, false).unwrap();
    assert_eq!(
        initial.publish(&checkout, 10, |_| Ok(())),
        Ok(Outcome::Completed)
    );
    // The local initial commit already owns the empty tree.
    let mut one = vec![root.clone(), blob, tree.clone(), first.clone()];
    one.sort();
    assert_eq!(pack_contents(dir), vec![one.clone()]);

    let other = git(repo, &["hash-object", "-w", "--stdin"], b"side only");
    let side_tree = support::tree(repo, &[("100644 blob", &other, b"side")]);
    let side = git(repo, &["commit-tree", &side_tree, "-p", &root, "-m", "side"], b"");
    git(repo, &["tag", "-a", "v1", "-m", "side", &side], b"");
    let merge = git(
        repo,
        &["commit-tree", &tree, "-p", &first, "-p", &side, "-m", "merge"],
        b"",
    );
    git(repo, &["update-ref", "refs/heads/main", &merge], b"");
    let next = fetch(&checkout, repo, false).unwrap();
    let scratch = next.scratch.root().to_path_buf();
    drop(remote);
    assert_eq!(
        next.publish(&checkout, 10, |_| Ok(())),
        Ok(Outcome::Completed)
    );
    assert!(!scratch.exists());
    assert_eq!(git(dir, &["rev-parse", MAIN], b""), merge);
    assert_eq!(git(dir, &["tag", "-l"], b""), "");
    let mut two = vec![other, side_tree, side, merge];
    two.sort();
    let mut expected = vec![one, two];
    expected.sort();
    assert_eq!(pack_contents(dir), expected);
    assert!(!dir.join(".git/objects/info/alternates").exists());
    git(dir, &["fsck", "--full", "--strict"], b"");
}

#[test]
fn repack_can_move_the_base_but_pruning_a_reused_blob_aborts_all_ref_edits() {
    let local = tempfile::tempdir().unwrap();
    let dir = local.path();
    let format = "--object-format=sha1";
    let (checkout, old) = init(dir, format);
    git(dir, &["update-ref", OLD, &old], b"");
    let remote = tempfile::tempdir().unwrap();
    let repo = remote.path();
    let root = server(repo, format);
    let blob = git(repo, &["hash-object", "-w", "--stdin"], b"reuse me");
    assert_eq!(git(dir, &["hash-object", "-w", "--stdin"], b"reuse me"), blob);
    let tree = support::tree(repo, &[("100644 blob", &blob, b"file")]);
    let tip = git(repo, &["commit-tree", &tree, "-p", &root, "-m", "reuse"], b"");
    git(repo, &["update-ref", "refs/heads/main", &tip], b"");
    let plan = fetch(&checkout, repo, true).unwrap();
    let alternates = dir.join(".git/objects/info/alternates");
    fs::write(&alternates, b"").unwrap();
    assert!(matches!(plan.import(&checkout, deadline()), Err(Unsupported)));
    fs::remove_file(alternates).unwrap();
    let imported = plan.import(&checkout, deadline()).unwrap();
    git(dir, &["prune", "--expire=now"], b"");
    let loose = dir.join(".git/objects").join(&blob[..2]).join(&blob[2..]);
    assert!(!loose.exists());
    assert_eq!(git(dir, &["cat-file", "-t", &tip], b""), "commit");
    assert_eq!(
        plan.write_refs(&checkout, imported.as_ref(), deadline()),
        Err(Changed)
    );
    assert_eq!(git(dir, &["rev-parse", MAIN], b""), old);
    assert_eq!(git(dir, &["rev-parse", OLD], b""), old);

    // Reuse the installed tip, fill the hole below it, and tolerate a
    // concurrent repack of the existing reachable base before publication.
    let repaired = plan.import(&checkout, deadline()).unwrap();
    git(dir, &["repack", "-ad"], b"");
    assert_eq!(
        plan.write_refs(&checkout, repaired.as_ref(), deadline()),
        Ok(true)
    );
    drop(imported);
    drop(repaired);
    drop(plan);
    assert_eq!(git(dir, &["rev-parse", MAIN], b""), tip);
    assert_eq!(git(dir, &["for-each-ref", OLD], b""), "");
    git(dir, &["fsck", "--full", "--strict"], b"");
}

#[test]
fn repeated_import_never_removes_or_overwrites_another_pack_keep() {
    let local = tempfile::tempdir().unwrap();
    let (checkout, _) = init(local.path(), "--object-format=sha1");
    let remote = tempfile::tempdir().unwrap();
    server(remote.path(), "--object-format=sha1");
    let plan = fetch(&checkout, remote.path(), false).unwrap();
    let guard = plan.import(&checkout, deadline()).unwrap();
    let path = checkout.layout().common.join("objects/pack");
    let keep = fs::read_dir(path)
        .unwrap()
        .map(|e| e.unwrap().path())
        .find(|path| path.extension().unwrap() == "keep")
        .unwrap();
    fs::remove_file(&keep).unwrap();
    fs::write(&keep, b"other receipt").unwrap();
    drop(guard);
    assert_eq!(fs::read(&keep).unwrap(), b"other receipt");
    assert_eq!(
        plan.publish(&checkout, 10, |_| Ok(())),
        Ok(Outcome::Completed)
    );
    assert_eq!(fs::read(keep).unwrap(), b"other receipt");
}

#[test]
fn unchanged_incoming_heads_are_distinct_from_stale_tracking_and_receipts_bind_the_destination() {
    let local = tempfile::tempdir().unwrap();
    let dir = local.path();
    let (checkout, old) = init(dir, "--object-format=sha1");
    let remote = tempfile::tempdir().unwrap();
    server(remote.path(), "--object-format=sha1");
    git(
        remote.path(),
        &[
            "fetch",
            dir.to_str().unwrap(),
            "+refs/heads/main:refs/heads/main",
        ],
        b"",
    );
    git(dir, &["update-ref", OLD, &old], b"");
    let plan = fetch(&checkout, remote.path(), false).unwrap();
    assert!(plan.changes().is_empty());
    assert_eq!(plan.incoming()["refs/heads/main"], old);
    assert!(!plan.incoming().contains_key("refs/heads/old"));
    let receipt = plan.receipt();
    assert_eq!(receipt.before, receipt.after);
    assert_eq!(
        plan.publish(&checkout, 10, |_| Ok(())),
        Ok(Outcome::Completed)
    );
    let stale = fetch(&checkout, remote.path(), true).unwrap();
    git(
        dir,
        &[
            "remote",
            "set-url",
            "origin",
            "git@example.invalid:other/project",
        ],
        b"",
    );
    assert_eq!(
        observe(&checkout, &receipt.remote, &receipt.destination),
        Err(Changed)
    );
    assert_eq!(stale.publish(&checkout, 10, |_| Ok(())), Err(Changed));
    let ssh = Contact::destination(Direction::Fetch, "git@example.invalid:other/project");
    assert_eq!(
        observe(&checkout, &receipt.remote, &ssh),
        Ok(receipt.before)
    );
    assert_eq!(git(dir, &["rev-parse", OLD], b""), old);
}

#[test]
fn loss_of_the_approved_pack_and_redirected_storage_both_fail_before_prune() {
    use std::os::unix::fs::symlink;

    let local = tempfile::tempdir().unwrap();
    let dir = local.path();
    let (checkout, old) = init(dir, "--object-format=sha1");
    git(dir, &["update-ref", OLD, &old], b"");
    git(dir, &["pack-refs", "--all"], b"");
    let remote = tempfile::tempdir().unwrap();
    server(remote.path(), "--object-format=sha1");
    let plan = fetch(&checkout, remote.path(), true).unwrap();
    let receipt = plan.receipt();
    for entry in fs::read_dir(plan.scratch.root().join("objects/pack")).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|ext| ext == "pack") {
            fs::remove_file(path).unwrap();
        }
    }
    assert_eq!(plan.publish(&checkout, 10, |_| Ok(())), Err(Failed));
    assert_eq!(
        observe(&checkout, &receipt.remote, &receipt.destination),
        Ok(receipt.before)
    );
    let plan = fetch(&checkout, remote.path(), true).unwrap();
    let path = checkout.layout().common.join("packed-refs");
    let other = dir.join("other-refs");
    fs::rename(&path, &other).unwrap();
    let bytes = fs::read(&other).unwrap();
    symlink(&other, path).unwrap();
    assert_eq!(plan.publish(&checkout, 10, |_| Ok(())), Err(Unsupported));
    assert_eq!(fs::read(other).unwrap(), bytes);
    assert_eq!(git(dir, &["rev-parse", OLD], b""), old);
}
