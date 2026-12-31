#![cfg(unix)]

use keepdeck_git::checkout::Checkout;
use keepdeck_git::operation::Operation;
use keepdeck_git::snapshot::{read, read_with_history, SnapshotError};
use keepdeck_git::status::StatusKind;
use keepdeck_git::worktree_base::{BASE_AT_CREATION_REF, BASE_REF, MANAGED_BRANCH_REF};
use std::fs;
use std::os::unix::fs::symlink;
use std::path::Path;
use std::process::Command;
use std::time::{Duration, SystemTime};
use tempfile::{tempdir, TempDir};

fn run_git(dir: &Path, args: &[&str]) -> std::process::Output {
    Command::new("git")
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
        .unwrap()
}

fn git(dir: &Path, args: &[&str]) -> String {
    let output = run_git(dir, args);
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
    let before = keepdeck_git::spawns();
    assert!(read(&checkout, true).unwrap().status.entries.is_empty());
    let baseline = keepdeck_git::spawns() - before;
    fs::write(sub.join("new"), "new").unwrap();
    let before = keepdeck_git::spawns();
    let first = read(&checkout, true).unwrap();
    assert_eq!(keepdeck_git::spawns() - before, baseline);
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
fn creation_belongs_to_the_checked_out_branch_in_one_worktree() {
    let dir = committed();
    let repo = dir.path();
    let root = git(repo, &["rev-parse", "HEAD"]);
    git(repo, &["commit", "--allow-empty", "-qm", "tip"]);
    let dest = tempdir().unwrap();
    let path = dest.path().join("linked");
    let linked = path.as_path();
    git(
        repo,
        &[
            "worktree",
            "add",
            "-qb",
            "feature",
            linked.to_str().unwrap(),
        ],
    );
    let main = Checkout::open(repo).unwrap();
    let checkout = Checkout::open(linked).unwrap();
    let before = keepdeck_git::spawns();
    let initial = read(&checkout, true).unwrap();
    let cost = keepdeck_git::spawns() - before;
    git(linked, &["update-ref", BASE_AT_CREATION_REF, &root]);
    git(linked, &["symbolic-ref", BASE_REF, "refs/heads/main"]);
    // Older records may lack the managed branch. A matching tip isn't proof.
    assert_eq!(read(&checkout, true).unwrap(), initial);
    git(
        linked,
        &["symbolic-ref", MANAGED_BRANCH_REF, "refs/heads/feature"],
    );
    let before = keepdeck_git::spawns();
    let recorded = read(&checkout, true).unwrap();
    assert_eq!(keepdeck_git::spawns() - before, cost);
    assert_ne!(recorded.graph_version, initial.graph_version);
    assert_eq!(recorded.refs, initial.refs);
    assert_eq!(
        recorded.refs,
        Some(keepdeck_git::refs::read(linked).unwrap())
    );
    assert_eq!(
        recorded.creation,
        Some(keepdeck_git::refs::BranchCreation {
            oid: root.clone(),
            branch: Some(b"refs/heads/main".to_vec()),
        })
    );
    assert!(read(&checkout, false).unwrap().creation.is_none());
    git(linked, &["checkout", "-qb", "other"]);
    assert!(read(&checkout, true).unwrap().creation.is_none());
    git(linked, &["checkout", "-q", "--detach"]);
    assert!(read(&checkout, true).unwrap().creation.is_none());
    // Even the original branch has no creation record in another checkout.
    git(repo, &["checkout", "-q", "feature"]);
    assert!(read(&main, true).unwrap().creation.is_none());
    git(
        repo,
        &["symbolic-ref", MANAGED_BRANCH_REF, "refs/heads/feature"],
    );
    git(
        repo,
        &["symbolic-ref", BASE_AT_CREATION_REF, "refs/heads/main"],
    );
    assert!(read(&main, true).unwrap().creation.is_none());
    git(
        repo,
        &["update-ref", "--no-deref", BASE_AT_CREATION_REF, &root],
    );
    let point = read(&main, true).unwrap().creation.unwrap();
    assert_eq!(point.oid, root);
    assert_eq!(point.branch, None);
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
    let mut started = false;
    let changed = read_with_history(&checkout, true, |candidate| {
        started = true;
        assert_eq!(candidate.graph_version, first.graph_version);
        git(repo, &["fetch", "-q", "--deepen=1"]);
    });
    assert!(started);
    assert_eq!(changed, Err(SnapshotError::Changed));
    read_with_history(&checkout, false, |_| panic!("restricted observation")).unwrap();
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
    fs::create_dir(repo.join("app/lib")).unwrap();
    let tmp = tempdir().unwrap();
    let other = tmp.path().join("other");
    git(
        repo,
        &[
            "worktree",
            "add",
            "-q",
            "--detach",
            other.to_str().unwrap(),
            "HEAD^",
        ],
    );
    let alternate = Checkout::open(&other).unwrap();
    let count = keepdeck_git::spawns();
    let baseline = keepdeck_git::status::status(repo).unwrap();
    let cost = keepdeck_git::spawns() - count;
    assert!(baseline.entries.is_empty() && baseline.submodules_unchecked);

    // Keep PATH private to this process. Git itself reads both sides of
    // the race, with a deterministic replacement between commands.
    let script = tmp.path().join("git");
    fs::write(
        &script,
        r#"#!/bin/sh
set -e
"$REAL_GIT" "$@"
for arg do
    if [ "$arg" = status ]; then
        cd "$KEEPDECK_TEST_GITLINK_ROOT"
        case "$CHANGE" in
            index) "$REAL_GIT" update-index --force-remove lib ;;
            redirect) cp "$HOME/other/.git" ../.git ;;
            nested) cp "$HOME/other/.git" .git ;;
            replace) mv "$PRIVATE" "$HOME/old"; cp -R "$ALTERNATE" "$PRIVATE" ;;
        esac
    fi
done
"#,
    )
    .unwrap();
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
    let path = keepdeck_env::augmented_path();
    let mut child = Command::new(env::current_exe().unwrap());
    child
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
        .env("ALTERNATE", &alternate.layout().private);
    for change in ["index", "redirect", "nested", "replace"] {
        let copy = tmp.path().join(change);
        git(
            repo,
            &[
                "worktree",
                "add",
                "-q",
                "-b",
                change,
                copy.to_str().unwrap(),
            ],
        );
        let app = copy.join("app");
        let held = Checkout::open(&app).unwrap();
        let count = keepdeck_git::spawns();
        let initial = keepdeck_git::status::status(&app).unwrap();
        assert_eq!(keepdeck_git::spawns() - count, cost);
        assert!(initial.entries.is_empty() && initial.submodules_unchecked);
        let result = child
            .env(CHILD, &app)
            .env("CHANGE", change)
            .env("PRIVATE", &held.layout().private)
            .status()
            .unwrap();
        assert_eq!(git(&app, &["ls-files", "lib"]), "");
        assert_eq!(held.verify().is_ok(), change == "index", "{change}");
        assert!(result.success(), "{change}");
    }
}

#[test]
fn status_reads_both_checkouts_with_relative_worktree_links() {
    let dir = committed();
    let dest = tempdir().unwrap();
    let linked = dest.path().join("linked");
    let result = run_git(
        dir.path(),
        &["worktree", "add", "--relative-paths", "-qb", "linked", linked.to_str().unwrap()],
    );
    // Git before relative worktree links reports an unknown option.
    let diagnostic = String::from_utf8_lossy(&result.stderr);
    if result.status.code() == Some(129)
        && (diagnostic.contains("unknown option 'relative-paths'")
            || diagnostic.contains("unknown option `relative-paths'"))
    {
        return;
    }
    assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
    for root in [dir.path(), linked.as_path()] {
        assert_eq!(git(root, &["config", "--bool", "extensions.relativeWorktrees"]), "true");
        fs::write(root.join("app/file"), "edit\n").unwrap();
        let status = keepdeck_git::status::status(root).unwrap();
        assert_eq!(status.entries.len(), 1);
        assert_eq!(status.entries[0].path.as_ref(), b"app/file");
        assert_eq!(status.entries[0].unstaged, 'M');
    }
}

#[test]
fn inactive_includes_do_not_require_paths_to_be_resolvable() {
    let dir = committed();
    let repo = dir.path();
    for condition in ["onbranch:other", "gitdir:./elsewhere/", "hasconfig:remote.*.url:other"] {
        git(repo, &[
            "config",
            &format!("includeIf.{condition}.path"),
            "%(prefix)/share/gitconfig",
        ]);
    }
    assert!(keepdeck_git::status::status(repo).unwrap().entries.is_empty());
    git(repo, &["switch", "-qc", "other"]);
    // The active unsupported expansion must still fail closed.
    assert!(keepdeck_git::status::status(repo).is_err());
}

#[test]
fn linked_status_freezes_nested_includes_without_losing_encoding_or_split_index() {
    use keepdeck_git::status::status;
    use std::{env, os::unix::fs::PermissionsExt};
    const CHILD: &str = "KEEPDECK_TEST_FROZEN_STATUS";
    if let Some(sub) = env::var_os(CHILD) {
        let err = status(Path::new(&sub)).unwrap_err();
        assert!(!format!("{err:?}").contains("private-driver"));
        return;
    }

    let dir = committed();
    let repo = dir.path();
    let tmp = tempdir().unwrap();
    let home = tmp.path().canonicalize().unwrap();
    let tree = home.join("linked");
    git(repo, &["config", "extensions.worktreeConfig", "true"]);
    git(
        repo,
        &["worktree", "add", "-qb", "linked", tree.to_str().unwrap()],
    );
    let sub = tree.join("app");
    let checkout = Checkout::open(&sub).unwrap();
    let private = &checkout.layout().private;
    let cfg = private.join("config.worktree");
    let included = home.join("included");
    let late = home.join("late");
    let attrs = home.join("attrs");
    let excludes = home.join("excludes");
    fs::write(
        &attrs,
        "file filter=private-driver\nencoded working-tree-encoding=UTF-16LE\n",
    )
    .unwrap();
    fs::write(&excludes, "ignored\n").unwrap();
    fs::write(
        &included,
        format!(
            "[includeIf \"onbranch:linked\"]\n path = late\n[core]\n attributesFile = {}\n",
            attrs.display()
        ),
    )
    .unwrap();
    fs::write(&late, "").unwrap();
    git(
        repo,
        &[
            "config",
            &format!("includeIf.gitdir:{}.path", private.display()),
            included.to_str().unwrap(),
        ],
    );
    git(
        &tree,
        &[
            "config",
            "--worktree",
            "core.excludesFile",
            excludes.to_str().unwrap(),
        ],
    );
    fs::write(sub.join("encoded"), b"A\0B\0").unwrap();
    git(&sub, &["add", "encoded"]);
    git(&tree, &["commit", "-qm", "encoded"]);
    git(&tree, &["update-index", "--split-index"]);
    git(repo, &["pack-refs", "--all"]);
    fs::write(sub.join("ignored"), "hidden").unwrap();
    fs::write(sub.join("encoded"), b"A\0B\0").unwrap();
    fs::write(sub.join("file"), b"base\n").unwrap();
    fs::File::open(sub.join("file"))
        .unwrap()
        .set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(60))
        .unwrap();
    fs::write(tree.join("outside"), "out of scope").unwrap();
    assert_eq!(git(&tree, &["show", "HEAD:app/encoded"]), "AB");
    let before = fs::read(private.join("index")).unwrap();
    let baseline = status(&sub).unwrap();
    assert!(baseline.entries.is_empty());
    assert_eq!(baseline.oid.unwrap(), git(&tree, &["rev-parse", "HEAD"]));
    let first = read(&checkout, false).unwrap();
    fs::write(&late, "[core]\n autocrlf = false\n").unwrap();
    let second = read(&checkout, false).unwrap();
    assert_eq!(first.status, second.status);
    assert_ne!(first.version, second.version);

    let script = home.join("git");
    fs::write(
        &script,
        r#"#!/bin/sh
set -e
for arg do
    if [ "$arg" = status ]; then
        cat "$HOME/change" >> "$SOURCE"
        touch "$HOME/swapped"
    fi
done
exec "$REAL_GIT" "$@"
"#,
    )
    .unwrap();
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
    let path = keepdeck_env::augmented_path();
    for (source, required) in [(&late, false), (&cfg, true)] {
        let original = fs::read(source).unwrap();
        if source == &late {
            // The active include has no origin in Git's listing until it
            // appears during status. Its creation must invalidate the read.
            fs::remove_file(source).unwrap();
        }
        fs::write(home.join("change"), format!("\n[filter \"private-driver\"]\n clean = echo ran > {}/ran && exit 1\n required = {required}\n", home.display())).unwrap();
        let child = Command::new(env::current_exe().unwrap())
            .args([
                "--exact",
                "linked_status_freezes_nested_includes_without_losing_encoding_or_split_index",
            ])
            .env_clear()
            .env("HOME", &home)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("REAL_GIT", keepdeck_env::find_program("git", path).unwrap())
            .env(
                "PATH",
                env::join_paths(std::iter::once(home.clone()).chain(env::split_paths(path)))
                    .unwrap(),
            )
            .env(CHILD, &sub)
            .env("SOURCE", source)
            .status()
            .unwrap();
        assert!(child.success());
        assert!(!home.join("ran").exists());
        fs::remove_file(home.join("swapped")).unwrap();
        assert_eq!(fs::read(private.join("index")).unwrap(), before);
        // Control: these same unchanged bytes really do invoke the newly
        // configured driver on a normal Git read. Optional failure can look clean.
        let control = Command::new(keepdeck_env::find_program("git", path).unwrap())
            .current_dir(&sub)
            .env_clear()
            .env("HOME", &home)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("PATH", path)
            .args(["--no-optional-locks", "status", "--porcelain=v2", "--", "."])
            .output()
            .unwrap();
        assert_eq!(control.status.success(), !required);
        assert!(control.stdout.is_empty());
        fs::remove_file(home.join("ran")).unwrap();
        fs::write(source, original).unwrap();
    }
}

#[test]
fn status_preserves_relative_gitdir_and_newlines_in_paths() {
    let dir = tempdir().unwrap();
    let root = dir.path().join("repo\nname");
    fs::create_dir(&root).unwrap();
    git(&root, &["init", "-q", "-b", "main"]);
    fs::rename(root.join(".git"), dir.path().join("data\nbase")).unwrap();
    fs::write(root.join(".git"), b"gitdir: ../data\nbase\n").unwrap();
    let sub = root.join("sub\n");
    fs::create_dir(&sub).unwrap();
    fs::write(sub.join("changed"), b"a").unwrap();
    let held = Checkout::open(&sub).unwrap();
    let status = keepdeck_git::status::status(&sub).unwrap();
    assert_eq!(status, read(&held, false).unwrap().status);
    assert_eq!(status.entries[0].path.as_ref(), b"changed");
}

#[test]
fn subdirectory_status_respects_gits_unicode_prefix() {
    let dir = committed();
    let repo = dir.path();
    let sub = repo.join("cafe\u{301}");
    fs::create_dir(&sub).unwrap();
    fs::write(sub.join("changed"), b"a").unwrap();
    for precompose in ["true", "false"] {
        git(repo, &["config", "core.precomposeUnicode", precompose]);
        let status = keepdeck_git::status::status(&sub).unwrap();
        assert_eq!(status.entries.len(), 1);
        assert_eq!(status.entries[0].path.as_ref(), b"changed");
        assert_eq!(
            read(&Checkout::open(&sub).unwrap(), false).unwrap().status,
            status
        );
    }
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
