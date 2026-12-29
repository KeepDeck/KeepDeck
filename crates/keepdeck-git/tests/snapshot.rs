#![cfg(unix)]

use keepdeck_git::checkout::Checkout;
use keepdeck_git::operation::Operation;
use keepdeck_git::snapshot::{read, SnapshotError};
use keepdeck_git::status::StatusKind;
use std::fs;
use std::os::unix::fs::symlink;
use std::path::Path;
use std::process::Command;
use std::time::{Duration, SystemTime};
use tempfile::{tempdir, TempDir};

fn git(dir: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .current_dir(dir)
        .env_clear()
        .env("PATH", keepdeck_env::augmented_path())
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
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout)
        .unwrap()
        .trim_end()
        .to_owned()
}

fn committed() -> TempDir {
    let dir = tempdir().unwrap();
    let repo = dir.path();
    git(repo, &["init", "-q", "-b", "main"]);
    fs::create_dir(repo.join("app")).unwrap();
    fs::write(repo.join("app/file"), "base\n").unwrap();
    git(repo, &["add", "app/file"]);
    git(repo, &["commit", "-qm", "root"]);
    dir
}

#[test]
fn updates_mm_on_another_edit_a_new_index_blob_and_replacement() {
    let dir = committed();
    let repo = dir.path();
    let checkout = Checkout::open(repo).unwrap();
    let file = repo.join("app/file");
    fs::write(&file, "stage\n").unwrap();
    git(repo, &["add", "app/file"]);
    fs::write(&file, "first\n").unwrap();
    let before = keepdeck_git::spawns();
    let first = read(&checkout, true).unwrap();
    // Two identity checks, two passes over filter keys, status, HEAD,
    // refs and marker format, and just one scan of modes for this index.
    assert_eq!(keepdeck_git::spawns() - before, 13);
    assert_eq!(read(&checkout, true).unwrap(), first);
    let entry = &first.status.entries[0];
    assert_eq!((entry.staged, entry.unstaged), ('M', 'M'));

    fs::write(&file, "other\n").unwrap();
    let time = SystemTime::now() - Duration::from_secs(60);
    fs::File::open(&file).unwrap().set_modified(time).unwrap();
    let edit = read(&checkout, true).unwrap();
    assert_eq!(edit.status, first.status);
    assert_ne!(edit.version, first.version);

    let replacement = repo.join("replacement");
    fs::write(&replacement, "third\n").unwrap();
    fs::File::open(&replacement)
        .unwrap()
        .set_modified(time)
        .unwrap();
    fs::rename(replacement, &file).unwrap();
    let replaced = read(&checkout, true).unwrap();
    assert_eq!(replaced.status, edit.status);
    assert_ne!(replaced.version, edit.version);

    // Replace only the staged blob with the empty blob, leaving mode and WIP alone.
    let id = git(repo, &["hash-object", "-w", "--stdin"]);
    git(
        repo,
        &["update-index", "--cacheinfo", "100644", &id, "app/file"],
    );
    let staged = read(&checkout, true).unwrap();
    assert_ne!(staged.version, replaced.version);
    assert!(first.graph_version.is_some());
    assert_eq!(staged.graph_version, first.graph_version);
    assert_eq!(staged.status.entries[0].staged, 'M');
    assert_eq!(staged.status.entries[0].unstaged, 'M');
}

#[test]
fn a_staged_rename_can_be_renamed_again_on_disk() {
    for format in ["--object-format=sha1", "--object-format=sha256"] {
        let dir = tempdir().unwrap();
        let repo = dir.path();
        git(repo, &["init", "-q", "-b", "main", format]);
        fs::write(repo.join("a"), "base\n").unwrap();
        git(repo, &["add", "a"]);
        git(repo, &["commit", "-qm", "root"]);
        git(repo, &["mv", "a", "b"]);
        fs::rename(repo.join("b"), repo.join("c")).unwrap();
        git(repo, &["add", "-N", "c"]);

        let checkout = Checkout::open(repo).unwrap();
        let snapshot = read(&checkout, false).unwrap();
        let [first, second] = snapshot.status.entries.as_slice() else {
            panic!("expected both renames");
        };
        assert_eq!((first.staged, first.unstaged), ('R', '.'));
        assert_eq!(second.unstaged, 'R');
        assert_eq!(second.orig_path.as_ref(), Some(&first.path));

        fs::write(repo.join("b"), "replacement\n").unwrap();
        let replaced = read(&checkout, false).unwrap();
        assert_ne!(snapshot.version, replaced.version);
        assert_eq!(replaced.status.entries[0].unstaged, 'M');
    }
}

#[test]
fn cached_removal_ignores_hidden_edits_but_tracks_the_visible_path_again() {
    let dir = committed();
    let repo = dir.path();
    let checkout = Checkout::open(repo).unwrap();
    let file = repo.join("app/file");
    let exclude = repo.join(".git/info/exclude");
    fs::create_dir_all(repo.join(".git/info")).unwrap();
    fs::write(&exclude, "/app/file\n").unwrap();
    git(repo, &["rm", "--cached", "--", "app/file"]);

    let removed = read(&checkout, true).unwrap();
    assert_eq!(removed.status.entries.len(), 1);
    let deletion = &removed.status.entries[0];
    assert_eq!((deletion.staged, deletion.unstaged), ('D', '.'));
    fs::write(&file, "ignored edit\n").unwrap();
    assert_eq!(read(&checkout, true).unwrap(), removed);
    fs::remove_file(&file).unwrap();
    assert_eq!(read(&checkout, true).unwrap(), removed);

    fs::write(&exclude, "").unwrap();
    fs::write(&file, "visible\n").unwrap();
    let visible = read(&checkout, true).unwrap();
    assert_ne!(visible.version, removed.version);
    assert_eq!(visible.status.entries.len(), 2);
    assert!(visible
        .status
        .entries
        .iter()
        .any(|e| { e.path == deletion.path && matches!(e.kind, StatusKind::Untracked) }));
    fs::write(&file, "visible again\n").unwrap();
    let edited = read(&checkout, true).unwrap();
    assert_eq!(edited.status, visible.status);
    assert_ne!(edited.version, visible.version);

    git(repo, &["restore", "--staged", "--", "app/file"]);
    let restored = read(&checkout, true).unwrap();
    assert_ne!(restored.version, edited.version);
    assert_eq!(restored.status.entries[0].unstaged, 'M');
}

#[test]
fn a_subdirectory_limits_even_requested_shared_data_and_tracks_untracked_files() {
    let dir = committed();
    let repo = dir.path();
    let sub = repo.join("app");
    let checkout = Checkout::open(&sub).unwrap();
    fs::write(sub.join("new"), "new").unwrap();
    let first = read(&checkout, true).unwrap();
    assert_eq!(first.refs, None);
    assert_eq!(first.graph_version, None);
    assert_eq!(first.operation, None);
    assert_eq!(first.status.entries.len(), 1);
    assert_eq!(first.status.entries[0].path.as_ref(), b"new");
    fs::write(repo.join("outside"), "untracked").unwrap();
    git(repo, &["tag", "elsewhere"]);
    fs::write(repo.join(".git/MERGE_HEAD"), "invalid").unwrap();
    assert_eq!(read(&checkout, true).unwrap(), first);
    fs::write(sub.join("new"), "longer").unwrap();
    let next = read(&checkout, false).unwrap();
    assert_eq!(first.status, next.status);
    assert_ne!(first.version, next.version);
}

#[test]
fn changes_in_refs_and_operation_are_visible_only_when_included() {
    let dir = committed();
    let repo = dir.path();
    git(repo, &["commit", "--allow-empty", "-qm", "tip"]);
    let checkout = Checkout::open(repo).unwrap();
    let first = read(&checkout, true).unwrap();
    let restricted = read(&checkout, false).unwrap();
    assert_eq!(restricted.refs, None);
    assert_eq!(restricted.operation, None);
    git(repo, &["tag", "main", "HEAD~1"]);
    let tagged = read(&checkout, true).unwrap();
    assert_eq!(tagged.status.branch.as_deref(), Some(b"main".as_slice()));
    assert_eq!(
        tagged.status.oid,
        Some(git(repo, &["rev-parse", "refs/heads/main"]))
    );
    assert_eq!(tagged.status, first.status);
    assert_ne!(tagged.version, first.version);
    assert_ne!(tagged.graph_version, first.graph_version);
    assert!(tagged
        .refs
        .unwrap()
        .iter()
        .any(|r| r.name == b"refs/tags/main" && Some(&r.oid) != first.status.oid.as_ref()));
    let oid = git(repo, &["rev-parse", "HEAD"]);
    fs::write(repo.join(".git/MERGE_HEAD"), format!("{oid}\n")).unwrap();
    let merging = read(&checkout, true).unwrap();
    assert_eq!(merging.status, first.status);
    assert_ne!(merging.version, tagged.version);
    assert_eq!(merging.graph_version, tagged.graph_version);
    assert_eq!(
        merging.operation,
        Some(Operation::Merge { heads: vec![oid] })
    );
    assert_eq!(read(&checkout, false).unwrap(), restricted);
}

#[test]
fn deepening_a_shallow_clone_changes_the_graph_without_moving_a_ref() {
    let source = committed();
    for subject in ["second", "third"] {
        git(source.path(), &["commit", "--allow-empty", "-qm", subject]);
    }
    let clone = tempdir().unwrap();
    let repo = clone.path();
    git(
        repo,
        &[
            "clone",
            "-q",
            "--no-local",
            "--depth=1",
            source.path().to_str().unwrap(),
            ".",
        ],
    );
    let checkout = Checkout::open(repo).unwrap();
    let first = read(&checkout, true).unwrap();
    git(repo, &["fetch", "-q", "--deepen=1"]);
    let next = read(&checkout, true).unwrap();
    assert_eq!(git(repo, &["rev-list", "--count", "HEAD"]), "2");
    assert_eq!(first.status, next.status);
    assert_eq!(first.refs, next.refs);
    assert_ne!(first.graph_version, next.graph_version);
}

#[test]
fn handles_deletions_and_renames_and_never_follows_a_symlink_target() {
    let dir = committed();
    let repo = dir.path();
    let checkout = Checkout::open(repo).unwrap();
    fs::remove_file(repo.join("app/file")).unwrap();
    assert_eq!(
        read(&checkout, true).unwrap().status.entries[0].unstaged,
        'D'
    );
    git(repo, &["restore", "app/file"]);
    git(repo, &["mv", "app/file", "renamed"]);
    let outside = tempdir().unwrap();
    let target = outside.path().join("elsewhere");
    symlink(&target, repo.join("link")).unwrap();
    let first = read(&checkout, true).unwrap();
    assert!(matches!(
        first.status.entries[0].kind,
        StatusKind::RenameOrCopy { .. }
    ));
    fs::write(target, "was absent").unwrap();
    assert_eq!(read(&checkout, true).unwrap(), first);
}

#[test]
fn distinguishes_unborn_detached_and_missing_commits_and_detects_a_replaced_selection() {
    let dir = tempdir().unwrap();
    let repo = dir.path();
    git(
        repo,
        &["init", "-q", "-b", "main", "--object-format=sha256"],
    );
    let checkout = Checkout::open(repo).unwrap();
    assert_eq!(read(&checkout, true).unwrap().status.oid, None);
    git(repo, &["commit", "--allow-empty", "-qm", "first"]);
    let attached = read(&checkout, true).unwrap();
    git(repo, &["checkout", "-q", "--detach"]);
    let detached = read(&checkout, true).unwrap();
    assert_eq!(attached.refs, detached.refs);
    assert_eq!(attached.status.oid, detached.status.oid);
    assert_ne!(attached.graph_version, detached.graph_version);
    assert!(detached.status.detached);
    assert_eq!(detached.status.oid.unwrap().len(), 64);
    fs::write(repo.join(".git/HEAD"), format!("{}\n", "a".repeat(64))).unwrap();
    assert_eq!(read(&checkout, true), Err(SnapshotError::Unavailable));
    fs::rename(repo.join(".git"), repo.join("old.git")).unwrap();
    git(repo, &["init", "-q", "-b", "other"]);
    assert_eq!(read(&checkout, true), Err(SnapshotError::Changed));
}

#[test]
fn absent_non_utf8_index_paths_stay_distinct_under_the_selected_folder() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;

    let dir = committed();
    let repo = dir.path();
    let id = git(repo, &["rev-parse", "HEAD:app/file"]);
    for name in [b"app/ \t\n\xfe ", b"app/ \t\n\xff "] {
        let status = Command::new("git")
            .current_dir(repo)
            .env_clear()
            .env("PATH", keepdeck_env::augmented_path())
            .env("HOME", repo)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .args(["update-index", "--add", "--cacheinfo", "100644", &id])
            .arg(OsStr::from_bytes(name))
            .status()
            .unwrap();
        assert!(status.success());
    }
    let checkout = Checkout::open(&repo.join("app")).unwrap();
    let result = read(&checkout, true).unwrap();
    let entries = &result.status.entries;
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0].path.as_ref(), b" \t\n\xfe ");
    assert_eq!(entries[1].path.as_ref(), b" \t\n\xff ");
    assert!(entries
        .iter()
        .all(|e| matches!(&e.kind, StatusKind::Ordinary(pair) if pair.worktree_mode == 0)));
    assert_eq!(read(&checkout, true).unwrap(), result);
}

#[test]
fn status_rejects_removing_the_last_gitlink_between_porcelain_and_modes() {
    use std::{env, os::unix::fs::PermissionsExt};

    const CHILD: &str = "KEEPDECK_TEST_GITLINK_ROOT";
    if let Some(root) = env::var_os(CHILD) {
        let result = keepdeck_git::status::status(Path::new(&root));
        assert!(
            matches!(result, Err(keepdeck_git::GitError::InvalidInput(_))),
            "{result:?}"
        );
        return;
    }

    let dir = committed();
    let repo = dir.path();
    let id = git(repo, &["rev-parse", "HEAD"]);
    git(
        repo,
        &[
            "update-index",
            "--add",
            "--cacheinfo",
            &format!("160000,{id},app/lib"),
        ],
    );
    git(repo, &["commit", "-qm", "link"]);
    let tmp = tempdir().unwrap();
    let copy = tmp.path().join("copy");
    git(
        repo,
        &["worktree", "add", "-q", "--detach", copy.to_str().unwrap()],
    );
    let app = copy.join("app");
    let initial = keepdeck_git::status::status(&app).unwrap();
    assert!(initial.entries.is_empty() && initial.submodules_unchecked);

    // Keep PATH private to this process. Git itself reads both sides of
    // the race, with a deterministic index replacement between commands.
    let script = tmp.path().join("git");
    fs::write(
        &script,
        r#"#!/bin/sh
set -e
"$REAL_GIT" "$@"
for arg do
    if [ "$arg" = status ]; then
        "$REAL_GIT" -C "$KEEPDECK_TEST_GITLINK_ROOT" update-index --force-remove lib
    fi
done
"#,
    )
    .unwrap();
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
    let path = keepdeck_env::augmented_path();
    let child = Command::new(env::current_exe().unwrap())
        .args([
            "--exact",
            "status_rejects_removing_the_last_gitlink_between_porcelain_and_modes",
        ])
        .env_clear()
        .env("HOME", tmp.path())
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("REAL_GIT", keepdeck_env::find_program("git", path).unwrap())
        .env(
            "PATH",
            env::join_paths(std::iter::once(tmp.path().to_owned()).chain(env::split_paths(path)))
                .unwrap(),
        )
        .env(CHILD, &app)
        .status()
        .unwrap();
    assert_eq!(git(&app, &["ls-files", "lib"]), "");
    assert!(child.success());
}

#[test]
fn missing_index_is_valid_but_a_symlink_is_not_a_stable_index() {
    use keepdeck_git::status::status;
    let dir = tempdir().unwrap();
    let repo = dir.path();
    git(repo, &["init", "-q", "-b", "main"]);
    let checkout = Checkout::open(repo).unwrap();
    assert!(!status(repo).unwrap().submodules_unchecked);
    assert!(!read(&checkout, false).unwrap().status.submodules_unchecked);

    git(repo, &["read-tree", "--empty"]);
    fs::rename(repo.join(".git/index"), repo.join(".git/target")).unwrap();
    symlink("target", repo.join(".git/index")).unwrap();
    assert!(status(repo).is_err());
    assert_eq!(read(&checkout, false), Err(SnapshotError::Unavailable));
}

#[test]
fn report_unchecked_submodules_in_scope_without_running_their_filters() {
    use keepdeck_git::index::{prepare, Action};
    use keepdeck_git::snapshot::read_for_index;
    use keepdeck_git::status::status;

    let dir = committed();
    let root = dir.path();
    let lib = root.join("lib");
    fs::create_dir(&lib).unwrap();
    git(&lib, &["init", "-q", "-b", "main"]);
    fs::write(lib.join("nested"), "original").unwrap();
    git(&lib, &["add", "nested"]);
    git(&lib, &["commit", "-qm", "base"]);
    let oid = git(&lib, &["rev-parse", "HEAD"]);
    // No .gitmodules. The gitlink in the index is authoritative.
    git(
        root,
        &[
            "update-index",
            "--add",
            "--cacheinfo",
            &format!("160000,{oid},lib"),
        ],
    );
    git(root, &["commit", "-qm", "link"]);
    git(&lib, &["commit", "--allow-empty", "-qm", "advance"]);
    let next = git(&lib, &["rev-parse", "HEAD"]);
    git(&lib, &["update-ref", "HEAD", &oid]);
    fs::write(lib.join(".gitattributes"), "nested filter=inner\n").unwrap();
    git(
        &lib,
        &["config", "filter.inner.clean", "echo ran > .git/ran; cat"],
    );
    fs::write(lib.join("nested"), "changed").unwrap();
    fs::write(lib.join("untracked"), "new").unwrap();

    let checkout = Checkout::open(root).unwrap();
    let app = Checkout::open(&root.join("app")).unwrap();
    let initial = read(&checkout, true).unwrap();
    assert!(initial.status.entries.is_empty() && initial.status.submodules_unchecked);
    assert_eq!(initial.status, status(root).unwrap());
    assert!(!read(&app, false).unwrap().status.submodules_unchecked);
    assert!(!status(app.selected()).unwrap().submodules_unchecked);
    assert!(read_for_index(&app).is_err());

    fs::write(root.join("app/file"), "edited").unwrap();
    for action in [Action::Stage, Action::Unstage] {
        let displayed = read(&checkout, true).unwrap();
        let plan = prepare(&checkout, action, &[b"app/file".to_vec()]).unwrap();
        assert_eq!(read_for_index(&checkout).unwrap(), displayed);
        plan.apply(&checkout).unwrap();
    }
    git(&lib, &["update-ref", "HEAD", &next]);
    git(root, &["config", "diff.ignoreSubmodules", "all"]);
    let moved = read(&checkout, true).unwrap();
    assert!(moved.status.submodules_unchecked);
    assert!(
        matches!(&moved.status.entries[1].kind, StatusKind::Ordinary(pair)
        if pair.sub == *b"SC.." && pair.index.mode == 0o160000)
    );
    assert!(!lib.join(".git/ran").exists());
}
