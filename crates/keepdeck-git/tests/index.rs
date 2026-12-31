#![cfg(unix)]
mod support;

use keepdeck_git::checkout::Checkout;
use keepdeck_git::index::{
    evidence, prepare, prepare_partial, Action::*, Error, Partial, MAX_PATHS,
};
use keepdeck_git::status::Stage as Entry;
use sha2::{Digest, Sha256};
use std::fs;
use std::os::unix::fs::{symlink, PermissionsExt};
use std::path::Path;
use support::git;

fn committed() -> (tempfile::TempDir, Checkout) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    git(root, &["init", "-q", "-b", "main"], b"");
    fs::create_dir_all(root.join(".git/info")).unwrap();
    for name in ["file", "other"] {
        fs::write(root.join(name), name).unwrap();
    }
    git(root, &["add", "."], b"");
    git(root, &["commit", "-qm", "base"], b"");
    fs::write(root.join("file"), b"new\r\n").unwrap();
    let checkout = Checkout::open(root).unwrap();
    (dir, checkout)
}

fn index(root: &Path) -> Vec<u8> {
    fs::read(root.join(".git/index")).unwrap()
}

#[test]
fn preview_is_private_and_unborn_unstage_removes_exact_byte_paths() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    git(
        root,
        &["init", "-q", "-b", "main", "--object-format=sha256"],
        b"",
    );
    let checkout = Checkout::open(root).unwrap();
    let paths = [b":(glob)*".to_vec(), b"-new\nfile".to_vec()];
    for name in [":(glob)*", "-new\nfile", "leave"] {
        fs::write(root.join(name), name).unwrap();
    }
    let mut stage = prepare(&checkout, Stage, &paths).unwrap();
    let before = stage.evidence().unwrap();
    assert_eq!(before.index, None);
    assert_eq!(evidence(&checkout).unwrap(), before);
    let oid = stage.changes()[0].after.as_ref().unwrap().oid.clone();
    assert_eq!(oid.len(), 64);
    assert!(!root.join(".git/index").exists());
    assert!(!root
        .join(format!(".git/objects/{}/{}", &oid[..2], &oid[2..]))
        .exists());
    stage.apply(&checkout).unwrap();
    assert_eq!(git(root, &["show", "::(glob)*"], b""), ":(glob)*");
    let undo = prepare(&checkout, Unstage, &paths).unwrap();
    assert!(undo
        .changes()
        .iter()
        .all(|c| c.before.is_some() && c.after.is_none()));
    undo.apply(&checkout).unwrap();
    assert_eq!(git(root, &["ls-files"], b""), "");
    assert!(root.join("-new\nfile").exists());
}

#[test]
fn rename_in_a_linked_checkout_restores_both_names_without_touching_working_files() {
    let (main, _) = committed();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    git(
        main.path(),
        &["worktree", "add", "-q", "--detach", root.to_str().unwrap()],
        b"",
    );
    let checkout = Checkout::open(root).unwrap();
    let shared = index(main.path());
    git(root, &["mv", "file", "new"], b"");
    fs::write(root.join("new"), "keep").unwrap();
    let undo = prepare(&checkout, Unstage, &[b"new".to_vec(), b"file".to_vec()]).unwrap();
    let changes = undo.changes();
    assert_eq!(changes[0].before, changes[1].after);
    assert!(changes[0].after.is_none() && changes[1].before.is_none());
    undo.apply(&checkout).unwrap();
    assert_eq!(git(root, &["diff", "--cached", "--name-only"], b""), "");
    assert_eq!(fs::read(root.join("new")).unwrap(), b"keep");
    assert!(!root.join("file").exists());
    assert_eq!(index(main.path()), shared);
}

#[test]
fn restore_a_deleted_non_utf8_entry_without_opening_it() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    git(root, &["init", "-q"], b"");
    let blob = git(root, &["hash-object", "-w", "--stdin"], b"contents");
    let tree = support::tree(root, &[("100644 blob", &blob, b"\xff")]);
    let commit = git(root, &["commit-tree", &tree], b"root");
    git(root, &["update-ref", "HEAD", &commit], b"");
    let checkout = Checkout::open(root).unwrap();
    let restore = prepare(&checkout, Unstage, &[vec![0xff]]).unwrap();
    assert_eq!(
        restore.changes()[0].after.as_ref().unwrap().oid.as_ref(),
        blob
    );
    restore.apply(&checkout).unwrap();
    assert_eq!(git(root, &["write-tree"], b""), tree);
}

#[test]
fn stage_uses_git_conversion_and_mode_and_preserves_unselected_flags() {
    let (dir, checkout) = committed();
    let root = dir.path();
    git(root, &["update-index", "--skip-worktree", "other"], b"");
    fs::set_permissions(root.join("file"), fs::Permissions::from_mode(0o755)).unwrap();
    fs::write(root.join(".git/info/attributes"), "file text eol=lf\n").unwrap();
    symlink("missing", root.join("link")).unwrap();
    let old = index(root);
    let add = prepare(&checkout, Stage, &[b"file".to_vec(), b"link".to_vec()]).unwrap();
    assert_eq!(index(root), old);
    assert_eq!(add.changes()[0].after.as_ref().unwrap().mode, 0o100755);
    assert_eq!(add.changes()[1].after.as_ref().unwrap().mode, 0o120000);
    add.apply(&checkout).unwrap();
    assert_eq!(
        git(root, &["rev-parse", ":file"], b""),
        git(root, &["hash-object", "--stdin"], b"new\n")
    );
    assert_eq!(git(root, &["ls-files", "-v", "other"], b""), "S other");
}

#[test]
fn stale_input_or_a_foreign_lock_never_publishes_any_of_the_batch() {
    let (dir, checkout) = committed();
    let root = dir.path();
    fs::write(root.join("extra"), "new").unwrap();
    let prepare_both =
        || prepare(&checkout, Stage, &[b"file".to_vec(), b"extra".to_vec()]).unwrap();
    let stale = |plan: keepdeck_git::index::Candidate| {
        let current = index(root);
        assert_eq!(plan.apply(&checkout), Err(Error::Changed));
        assert_eq!(index(root), current);
        assert!(!root.join(".git/index.lock").exists());
        assert!(!root.join(".git/HEAD.lock").exists());
    };
    let plan = prepare_both();
    git(root, &["update-index", "--assume-unchanged", "other"], b"");
    stale(plan);
    let plan = prepare_both();
    git(root, &["branch", "same"], b"");
    git(root, &["symbolic-ref", "HEAD", "refs/heads/same"], b"");
    stale(plan);
    let plan = prepare_both();
    fs::write(root.join(".git/info/attributes"), "file text eol=lf\n").unwrap();
    stale(plan);
    let plan = prepare_both();
    fs::write(root.join("file"), "NEW\r\n").unwrap();
    stale(plan);
    let plan = prepare_both();
    fs::remove_file(root.join("extra")).unwrap();
    fs::create_dir(root.join("extra")).unwrap();
    fs::write(root.join("extra/child"), "secret").unwrap();
    stale(plan);
    let plan = prepare(&checkout, Stage, &[b"file".to_vec()]).unwrap();
    let head_lock = root.join(".git/HEAD.lock");
    fs::write(&head_lock, "held").unwrap();
    assert_eq!(plan.apply(&checkout), Err(Error::Busy));
    assert_eq!(fs::read(&head_lock).unwrap(), b"held");
    assert!(!root.join(".git/index.lock").exists());
    fs::remove_file(head_lock).unwrap();
    let plan = prepare(&checkout, Stage, &[b"file".to_vec()]).unwrap();
    fs::write(root.join(".git/index.lock"), "busy").unwrap();
    assert_eq!(plan.apply(&checkout), Err(Error::Busy));
    assert_eq!(fs::read(root.join(".git/index.lock")).unwrap(), b"busy");
}

#[test]
fn reject_paths_outside_the_selection_and_unsupported_or_excessive_batches() {
    let (dir, checkout) = committed();
    let root = dir.path();
    fs::create_dir(root.join("sub")).unwrap();
    symlink(root, root.join("escape")).unwrap();
    let folder = Checkout::open(&root.join("sub")).unwrap();
    let old = index(root);
    assert!(prepare(&folder, Stage, &[b"file".to_vec()]).is_err());
    for name in [
        ".",
        "/file",
        "sub/../file",
        "escape/file",
        "sub",
        ".git/config",
    ] {
        assert!(prepare(&checkout, Stage, &[name.as_bytes().to_vec()]).is_err());
    }
    assert_eq!(
        prepare(&checkout, Stage, &vec![vec![1]; MAX_PATHS + 1]).unwrap_err(),
        Error::TooLarge
    );
    fs::write(root.join(".git/info/attributes"), "file filter=external\n").unwrap();
    assert_eq!(
        prepare(&checkout, Stage, &[b"file".to_vec()]).unwrap_err(),
        Error::Unsupported
    );
    assert_eq!(index(root), old);
    git(root, &["update-index", "--split-index"], b"");
    let shared = root.join(git(root, &["rev-parse", "--shared-index-path"], b""));
    let file = fs::File::open(shared).unwrap();
    file.set_modified(std::time::SystemTime::UNIX_EPOCH)
        .unwrap();
    let before = file.metadata().unwrap().modified().unwrap();
    assert_eq!(
        prepare(&checkout, Unstage, &[b"file".to_vec()]).unwrap_err(),
        Error::Unsupported
    );
    assert_eq!(file.metadata().unwrap().modified().unwrap(), before);
}

#[test]
fn two_previews_cannot_overwrite_each_other_even_for_disjoint_paths() {
    let (dir, checkout) = committed();
    let root = dir.path();
    fs::remove_file(root.join("other")).unwrap();
    let delete = prepare(&checkout, Stage, &[b"other".to_vec()]).unwrap();
    let edit = prepare(&checkout, Stage, &[b"file".to_vec()]).unwrap();
    assert!(delete.changes()[0].after.is_none());
    delete.apply(&checkout).unwrap();
    let current = index(root);
    assert_eq!(edit.apply(&checkout), Err(Error::Changed));
    assert_eq!(index(root), current);
    assert_eq!(
        git(root, &["diff", "--cached", "--name-status"], b""),
        "D\tother"
    );
}

#[test]
fn evidence_keeps_the_preview_and_distinguishes_head_and_operation_changes() {
    let (dir, checkout) = committed();
    let root = dir.path();
    let mut preview = prepare(&checkout, Stage, &[b"file".to_vec()]).unwrap();
    let before = evidence(&checkout).unwrap();
    assert_eq!(before.index, Some(Sha256::digest(index(root)).into()));
    git(root, &["add", "file"], b"");
    let staged = evidence(&checkout).unwrap();
    assert_ne!(before.index, staged.index);
    assert_eq!(before.context, staged.context);
    let oid = git(root, &["rev-parse", "HEAD"], b"");
    git(root, &["branch", "same"], b"");
    git(root, &["symbolic-ref", "HEAD", "refs/heads/same"], b"");
    let branch = evidence(&checkout).unwrap();
    assert_ne!(branch.context, before.context);
    assert_eq!(preview.evidence().unwrap(), before);
    git(root, &["update-ref", "--no-deref", "HEAD", &oid], b"");
    let detached = evidence(&checkout).unwrap();
    assert_ne!(detached.context, branch.context);
    let tree = git(root, &["rev-parse", "HEAD^{tree}"], b"");
    let next = git(root, &["commit-tree", &tree, "-p", &oid], b"next");
    git(root, &["update-ref", "HEAD", &next], b"");
    let moved = evidence(&checkout).unwrap();
    assert_ne!(moved.context, detached.context);
    let marker = root.join(".git/MERGE_HEAD");
    fs::write(&marker, &oid).unwrap();
    let merge = evidence(&checkout).unwrap();
    assert_ne!(merge.context, moved.context);
    fs::write(&marker, next).unwrap();
    assert_ne!(evidence(&checkout).unwrap().context, merge.context);
    fs::remove_file(marker).unwrap();
    assert_eq!(evidence(&Checkout::open(root).unwrap()).unwrap(), moved);
}

#[test]
fn recovery_never_follows_the_index_or_touches_a_foreign_lock() {
    let (dir, checkout) = committed();
    let private = dir.path().join(".git");
    let original = evidence(&checkout).unwrap();
    let lock = private.join("index.lock");
    fs::write(&lock, "another writer").unwrap();
    assert_eq!(evidence(&checkout).unwrap(), original);
    let path = private.join("index");
    fs::rename(&path, private.join("saved")).unwrap();
    symlink("saved", &path).unwrap();
    assert_eq!(evidence(&checkout), Err(Error::Unsupported));
    fs::remove_file(&path).unwrap();
    fs::File::create(&path)
        .unwrap()
        .set_len(64 * 1024 * 1024 + 1)
        .unwrap();
    assert_eq!(evidence(&checkout), Err(Error::TooLarge));
    assert_eq!(fs::read(lock).unwrap(), b"another writer");
    fs::rename(&private, dir.path().join("old")).unwrap();
    git(dir.path(), &["init", "-q"], b"");
    assert_eq!(evidence(&checkout), Err(Error::Changed));
}

#[test]
fn recording_can_veto_publication_and_cannot_bypass_final_checks() {
    let (dir, checkout) = committed();
    let root = dir.path();
    let original = index(root);
    let lock = root.join(".git/index.lock");
    let plan = || prepare(&checkout, Stage, &[b"file".to_vec()]).unwrap();
    assert_eq!(
        plan().apply_recorded(&checkout, |_| Err(std::io::Error::other("journal"))),
        Err(Error::Recording)
    );
    assert_eq!(index(root), original);
    assert!(!lock.exists());
    assert!(!root.join(".git/HEAD.lock").exists());
    let marker = root.join(".git/MERGE_HEAD");
    let oid = git(root, &["rev-parse", "HEAD"], b"");
    let merging = plan().apply_recorded(&checkout, |_| {
        fs::write(&marker, oid)?;
        Ok(())
    });
    assert_eq!(merging, Err(Error::Changed));
    fs::remove_file(marker).unwrap();
    let edited = plan().apply_recorded(&checkout, |_| {
        fs::write(root.join("file"), b"changed during recording")?;
        Ok(())
    });
    assert_eq!(edited, Err(Error::Changed));
    let tampered = plan().apply_recorded(&checkout, |_| {
        let mut bytes = fs::read(&lock)?;
        bytes[0] ^= 1;
        fs::write(&lock, bytes)?;
        Ok(())
    });
    assert_eq!(tampered, Err(Error::Changed));
    let replaced = plan().apply_recorded(&checkout, |_| {
        fs::remove_file(&lock)?;
        fs::write(&lock, b"foreign")?;
        Ok(())
    });
    assert_eq!(replaced, Err(Error::Changed));
    assert_eq!(fs::read(lock).unwrap(), b"foreign");
    assert_eq!(index(root), original);
}

#[test]
fn configured_hooks_never_run_for_previews_or_verify_only_transactions() {
    let (dir, checkout) = committed();
    let root = dir.path();
    fs::write(
        root.join(".git/included"),
        r#"[hook "Case.trace=1"]
    event = post-index-change
    command = echo index >> .git/index-ran
    enabled = true
[hook "verify"]
    event = reference-transaction
    command = echo ref >> .git/ref-ran
    enabled = true
"#,
    )
    .unwrap();
    git(root, &["config", "include.path", "included"], b"");
    let mut ran = Vec::new();
    let mut check = |action, step| {
        for marker in ["index-ran", "ref-ran"] {
            let path = root.join(".git").join(marker);
            if path.exists() {
                ran.push((action, step, marker));
                fs::remove_file(path).unwrap();
            }
        }
    };
    for action in [Stage, Unstage] {
        let before = index(root);
        let pending = prepare(&checkout, action, &[b"file".to_vec()]).unwrap();
        check(action, "preview");
        assert_eq!(index(root), before);
        pending.apply(&checkout).unwrap();
        check(action, "apply");
        assert_ne!(index(root), before);
    }
    assert!(ran.is_empty(), "{ran:?}");
    assert_eq!(fs::read(root.join("file")).unwrap(), b"new\r\n");
}

#[test]
fn oversized_hook_configuration_fails_closed_without_revealing_keys_or_commands() {
    let (dir, checkout) = committed();
    let root = dir.path();
    let paths = [b"file".to_vec()];
    let before = index(root);
    let pending = prepare(&checkout, Stage, &paths).unwrap();
    let status_cost = || {
        let start = keepdeck_git::spawns();
        assert_eq!(keepdeck_git::status::status(root).unwrap().entries.len(), 1);
        keepdeck_git::spawns() - start
    };
    let baseline = status_cost();
    git(root, &["config", "include.path", "included"], b"");
    let included = root.join(".git/included");
    let hook = |name| {
        format!("[hook \"private.{name}\"]\nevent = reference-transaction\ncommand = echo secret >> .git/ran\n")
    };
    fs::write(
        &included,
        (0..129).map(|i| hook(i.to_string())).collect::<String>(),
    )
    .unwrap();
    assert_eq!(pending.apply(&checkout), Err(Error::Unavailable));
    assert!(!root.join(".git/ran").exists());
    assert!(!root.join(".git/index.lock").exists());
    assert_eq!(index(root), before);

    fs::write(included, hook("x".repeat(17 * 1024))).unwrap();
    // The status probe still covers only filters, regardless of hook count.
    assert_eq!(status_cost(), baseline);
    assert_eq!(
        prepare(&checkout, Stage, &paths).unwrap_err(),
        Error::Unavailable
    );
    assert_eq!(index(root), before);
}

#[test]
fn preview_never_runs_the_filter_of_an_unselected_racy_entry() {
    use keepdeck_git::snapshot;
    use std::time::{Duration, SystemTime};
    let (dir, checkout) = committed();
    let root = dir.path();
    git(root, &["add", "file"], b"");
    fs::write(root.join("file"), b"working").unwrap();
    let name = [b"file".to_vec()];
    let marker = root.join(".git/ran");
    fs::write(
        root.join(".git/info/attributes"),
        "other filter=Case.trace\n",
    )
    .unwrap();
    git(
        root,
        &[
            "config",
            "filter.Case.trace.clean",
            "echo ran > .git/ran; cat",
        ],
        b"",
    );

    // Same cached stat, but Git must compare the content when writing
    // the index because 'other' is newer than the index timestamp.
    let index_file = fs::File::open(root.join(".git/index")).unwrap();
    index_file
        .set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(60))
        .unwrap();
    let old = index(root);
    assert!(keepdeck_git::status::status(root).is_err());
    let refused = Err(snapshot::SnapshotError::ExternalFilter);
    assert_eq!(snapshot::read(&checkout, true), refused);
    assert!(!marker.exists());
    for action in [Stage, Unstage] {
        let result = prepare(&checkout, action, &name);
        assert!(!marker.exists(), "{action:?} ran the clean driver");
        assert!(result.is_err());
    }
    git(root, &["config", "--unset", "filter.Case.trace.clean"], b"");
    git(
        root,
        &[
            "config",
            "filter.Case.trace.process",
            "echo ran > .git/ran; exit 1",
        ],
        b"",
    );
    git(root, &["config", "filter.Case.trace.required", "true"], b"");
    assert_eq!(snapshot::read_for_index(&checkout), refused);
    assert_eq!(snapshot::read(&checkout, false), refused);
    assert!(keepdeck_git::status::status(root).is_err());
    assert!(!marker.exists());
    assert_eq!(index(root), old);

    // An installed driver that Git need not call must not block a write.
    index_file
        .set_modified(SystemTime::now() + Duration::from_secs(60))
        .unwrap();
    assert_eq!(
        snapshot::read_for_index(&checkout).unwrap(),
        snapshot::read(&checkout, true).unwrap()
    );
    prepare(&checkout, Stage, &name)
        .unwrap()
        .apply(&checkout)
        .unwrap();
    assert!(!marker.exists());
}

#[test]
fn index_refuses_a_late_include_at_preview_replay_and_ref_preparation() {
    use std::{
        env,
        process::Command,
        time::{Duration, SystemTime},
    };
    const CHILD: &str = "KEEPDECK_TEST_INDEX_CONTEXT";
    if let Some(repo) = env::var_os(CHILD) {
        let checkout = Checkout::open(Path::new(&repo)).unwrap();
        let candidate = prepare(&checkout, Stage, &[b"file".to_vec()]);
        let result = if env::var("POINT").unwrap() == "preview" {
            candidate.map(|_| ())
        } else {
            candidate.unwrap().apply(&checkout)
        };
        assert_eq!(result, Err(Error::Changed));
        return;
    }

    let (dir, _) = committed();
    let root = dir.path();
    let included = root.join(".git/late");
    git(root, &["config", "include.path", "late"], b"");
    fs::write(root.join(".git/info/attributes"), "other filter=late\n").unwrap();
    // A scratch write can rehash this unselected entry.
    fs::File::open(root.join(".git/index"))
        .unwrap()
        .set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(60))
        .unwrap();
    let before = index(root);
    let tmp = tempfile::tempdir().unwrap();
    let script = tmp.path().join("git");
    fs::write(
        &script,
        r#"#!/bin/sh
set -e
for arg do
    case "$POINT/$arg" in
        preview/update-index) [ -n "$GIT_ALTERNATE_OBJECT_DIRECTORIES" ] || continue ;;
        replay/update-index) [ -z "$GIT_ALTERNATE_OBJECT_DIRECTORIES" ] || continue ;;
        ref/update-ref) ;;
        *) continue ;;
    esac
    cat "$HOME/change" > "$SOURCE"
    touch "$HOME/swapped"
done
exec "$REAL_GIT" "$@"
"#,
    )
    .unwrap();
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
    let path = keepdeck_env::augmented_path();
    for (point, required) in [("preview", false), ("replay", true), ("ref", false)] {
        fs::write(&included, "").unwrap();
        fs::write(
            tmp.path().join("change"),
            format!(
                r#"[filter "late"]
clean = echo ran >> $HOME/ran && exit 1
required = {required}
[hook "index-late"]
command = echo ran >> $HOME/ran
event = post-index-change
[hook "transaction-late"]
command = echo ran >> $HOME/ran
event = reference-transaction
"#
            ),
        )
        .unwrap();
        let result = Command::new(env::current_exe().unwrap())
            .args([
                "--exact",
                "index_refuses_a_late_include_at_preview_replay_and_ref_preparation",
            ])
            .env_clear()
            .env("HOME", tmp.path())
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("REAL_GIT", keepdeck_env::find_program("git", path).unwrap())
            .env(
                "PATH",
                env::join_paths(
                    std::iter::once(tmp.path().to_owned()).chain(env::split_paths(path)),
                )
                .unwrap(),
            )
            .env(CHILD, root)
            .env("SOURCE", &included)
            .env("POINT", point)
            .status()
            .unwrap();
        assert!(result.success(), "{point}");
        assert!(!tmp.path().join("ran").exists(), "{point}");
        fs::remove_file(tmp.path().join("swapped")).unwrap();
        assert_eq!(index(root), before);
        assert!(!root.join(".git/index.lock").exists());
        assert!(!root.join(".git/HEAD.lock").exists());
    }
}

#[test]
fn index_publication_holds_real_packed_branch_and_head_until_its_last_policy_check() {
    let (dir, _) = committed();
    let root = dir.path();
    let linked = root.join("linked");
    git(root, &["worktree", "add", "-qb", "topic", "linked"], b"");
    git(root, &["pack-refs", "--all"], b"");
    fs::write(linked.join("file"), b"new").unwrap();
    for (tree, branch) in [(root, "main"), (linked.as_path(), "topic")] {
        let checkout = Checkout::open(tree).unwrap();
        let layout = checkout.layout();
        let reference = format!("refs/heads/{branch}");
        let head_lock = layout.private.join("HEAD.lock");
        let branch_lock = layout.common.join(format!("{reference}.lock"));
        let old = fs::read(layout.private.join("index")).unwrap();
        let oid = git(tree, &["rev-parse", "HEAD"], b"");
        let pending = prepare(&checkout, Stage, &[b"file".to_vec()]).unwrap();
        let result = pending.apply_recorded(&checkout, |_| {
            assert!(head_lock.is_file() && branch_lock.is_file());
            let attempt = std::process::Command::new("git")
                .current_dir(root)
                .env_clear()
                .env("PATH", keepdeck_env::augmented_path())
                .env("HOME", root)
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .env("GIT_CONFIG_GLOBAL", "/dev/null")
                .args([
                    "-c",
                    "core.filesRefLockTimeout=0",
                    "update-ref",
                    &reference,
                    &oid,
                ])
                .output()?;
            assert_eq!(attempt.status.code(), Some(128));
            let value = if branch == "main" { "true" } else { "false" };
            git(tree, &["config", "core.autocrlf", value], b"");
            Ok(())
        });
        assert_eq!(result, Err(Error::Changed));
        assert_eq!(fs::read(layout.private.join("index")).unwrap(), old);
        assert!(!head_lock.exists() && !branch_lock.exists());
        assert_eq!(git(tree, &["rev-parse", "HEAD"], b""), oid);
    }
}

#[test]
fn stage_empty_intent_only_when_it_becomes_a_real_entry() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    git(root, &["init", "-q", "--object-format=sha256"], b"");
    for name in ["empty", "-next\n", "keep"] {
        fs::write(root.join(name), b"").unwrap();
    }
    git(root, &["add", "-N", "--", "empty", "-next\n", "keep"], b"");
    let checkout = Checkout::open(root).unwrap();
    let initial = index(root);
    let empty = [b"empty".to_vec()];
    let first = prepare(&checkout, Stage, &empty).unwrap();
    assert_eq!(index(root), initial);
    let change = &first.changes()[0];
    assert!(change.before.is_none());
    assert_eq!(
        change.after.as_ref().unwrap().oid.as_ref(),
        git(root, &["hash-object", "--stdin"], b"")
    );
    first.apply(&checkout).unwrap();
    assert_eq!(
        git(root, &["diff", "--cached", "--name-only"], b""),
        "empty"
    );
    assert_eq!(
        prepare(&checkout, Stage, &empty).unwrap_err(),
        Error::Invalid
    );
    fs::write(root.join("new"), b"new").unwrap();
    let batch = [b"-next\n".to_vec(), b"new".to_vec()];
    let plan = prepare(&checkout, Stage, &batch).unwrap();
    assert!(plan
        .changes()
        .iter()
        .all(|change| change.before.is_none() && change.after.is_some()));
    plan.apply(&checkout).unwrap();
    assert_eq!(
        git(root, &["diff", "--cached", "--name-only", "-z"], b""),
        "-next\n\0empty\0new\0"
    );
    assert_eq!(git(root, &["diff", "--name-only"], b""), "keep");

    // A concurrent add clears intent without changing ls-files --stage.
    let keep = [b"keep".to_vec()];
    let pending = prepare(&checkout, Stage, &keep).unwrap();
    let entries = git(root, &["ls-files", "-v", "--stage"], b"");
    git(root, &["add", "keep"], b"");
    assert_eq!(git(root, &["ls-files", "-v", "--stage"], b""), entries);
    let current = index(root);
    assert_eq!(pending.apply(&checkout), Err(Error::Changed));
    assert_eq!(index(root), current);
}

fn partial(root: &Path, working: Option<&[u8]>, result: &[u8]) -> Partial {
    let entry = |rev| Entry {
        mode: 0o100644,
        oid: git(root, &["rev-parse", rev], b"").into(),
    };
    Partial {
        head: entry("HEAD:file"),
        index: entry(":file"),
        working: working.map(<[u8]>::to_vec),
        result: result.to_vec(),
    }
}

fn assert_not_stored(root: &Path, bytes: &[u8]) {
    let oid = git(root, &["hash-object", "--no-filters", "--stdin"], bytes);
    assert_eq!(
        git(
            root,
            &["cat-file", "--batch-check"],
            format!("{oid}\n").as_bytes()
        ),
        format!("{oid} missing")
    );
}

#[test]
fn partial_stage_and_unstage_keep_exact_crlf_eof_and_unselected_edits() {
    let (dir, checkout) = committed();
    let root = dir.path();
    let file = root.join("file");
    fs::write(&file, b"a\r\nb\r\nc").unwrap();
    git(root, &["commit", "-qam", "text"], b"");
    fs::write(&file, b"A\r\nB\r\nc").unwrap();
    git(root, &["add", "file"], b"");
    git(root, &["update-index", "--skip-worktree", "other"], b"");
    let working = b"AA\r\nB\r\nCC";
    fs::write(&file, working).unwrap();
    let original = index(root);
    let selected = b"A\r\nB\r\nCC";
    let oid = git(root, &["hash-object", "--no-filters", "--stdin"], selected);
    let mut stage = prepare_partial(
        &checkout,
        Stage,
        b"file",
        partial(root, Some(working), selected),
    )
    .unwrap();
    assert_eq!(stage.changes()[0].after.as_ref().unwrap().oid.as_ref(), oid);
    assert_eq!(index(root), original);
    assert_not_stored(root, selected);
    assert_not_stored(root, working);
    let before = stage.evidence().unwrap();
    assert_eq!(before.index, Some(Sha256::digest(&original).into()));
    let mut recorded = None;
    stage
        .apply_recorded(&checkout, |digest| {
            assert_eq!(index(root), original);
            let lock = fs::read(root.join(".git/index.lock"))?;
            assert_eq!(digest, <[u8; 32]>::from(Sha256::digest(lock)));
            recorded = Some(digest);
            Ok(())
        })
        .unwrap();
    let after = evidence(&checkout).unwrap();
    assert_ne!(after.index, before.index);
    assert_eq!(after.index, recorded);
    assert_eq!(after.context, before.context);
    assert_not_stored(root, working);
    assert_eq!(git(root, &["rev-parse", ":file"], b""), oid);
    assert_eq!(fs::read(&file).unwrap(), working);

    // Unstage works entirely between the stored sides, even if a clean
    // conversion would be required for the working file.
    fs::write(root.join(".git/info/attributes"), "file text eol=lf\n").unwrap();
    let restored = b"A\r\nb\r\nCC";
    let unstage =
        prepare_partial(&checkout, Unstage, b"file", partial(root, None, restored)).unwrap();
    unstage.apply(&checkout).unwrap();
    assert_eq!(
        git(root, &["rev-parse", ":file"], b""),
        git(root, &["hash-object", "--no-filters", "--stdin"], restored)
    );
    assert_eq!(fs::read(&file).unwrap(), working);
    assert_eq!(git(root, &["ls-files", "-v", "other"], b""), "S other");
}

#[test]
fn partial_stage_obeys_encoding_and_safecrlf_write_errors_even_when_hashes_match() {
    let (dir, checkout) = committed();
    let root = dir.path();
    let file = root.join("file");
    let attrs = root.join(".git/info/attributes");
    fs::write(&file, b"before\nfinish").unwrap();
    git(root, &["commit", "-qam", "text"], b"");
    let original = index(root);
    // Non-writing hash-object reports the raw OID despite the encoding error.
    let working = "é\nafter".as_bytes();
    fs::write(&file, working).unwrap();
    fs::write(&attrs, "file working-tree-encoding=US-ASCII\n").unwrap();
    let edit = partial(root, Some(working), b"before\nafter");
    assert_eq!(
        prepare_partial(&checkout, Stage, b"file", edit).unwrap_err(),
        Error::Unsupported
    );
    assert_eq!(fs::read(&file).unwrap(), working);
    assert_eq!(index(root), original);
    assert_not_stored(root, working);

    // Only the result has an LF. Changing safecrlf after preview must
    // stop publication even though the attributes and both OIDs match.
    let working = b"after";
    let result = b"before\nafter";
    fs::write(&file, working).unwrap();
    fs::write(&attrs, "file text eol=crlf\n").unwrap();
    git(root, &["config", "core.safecrlf", "false"], b"");
    let edit = partial(root, Some(working), result);
    let pending = prepare_partial(&checkout, Stage, b"file", edit).unwrap();
    git(root, &["config", "core.safecrlf", "true"], b"");
    assert_eq!(pending.apply(&checkout), Err(Error::Changed));
    let edit = partial(root, Some(working), result);
    assert_eq!(
        prepare_partial(&checkout, Stage, b"file", edit).unwrap_err(),
        Error::Unsupported
    );
    assert_eq!(fs::read(file).unwrap(), working);
    assert_eq!(index(root), original);
    assert_not_stored(root, working);
    assert_not_stored(root, result);
}

#[test]
fn partial_stage_refuses_stale_sides_and_conversion_of_either_byte_stream() {
    let (dir, checkout) = committed();
    let root = dir.path();
    let file = root.join("file");
    let old = index(root);
    let stage = |edit| prepare_partial(&checkout, Stage, b"file", edit);
    let edit = || partial(root, Some(b"new\r\n"), b"chosen");
    let mut stale = edit();
    stale.head.oid = "a".repeat(40).into();
    assert_eq!(stage(stale).unwrap_err(), Error::Changed);
    let mut stale = edit();
    stale.index.oid = "b".repeat(40).into();
    assert_eq!(stage(stale).unwrap_err(), Error::Changed);
    assert_eq!(
        stage(partial(root, Some(b"old\r\n"), b"chosen")).unwrap_err(),
        Error::Changed
    );
    // This changes conversion without changing check-attr's output.
    let pending = stage(edit()).unwrap();
    git(root, &["config", "core.autocrlf", "true"], b"");
    assert_eq!(pending.apply(&checkout), Err(Error::Changed));
    assert_eq!(stage(edit()).unwrap_err(), Error::Unsupported);
    git(root, &["config", "--unset", "core.autocrlf"], b"");
    let pending = stage(edit()).unwrap();
    fs::write(root.join(".git/info/attributes"), "file text eol=lf\n").unwrap();
    assert_eq!(pending.apply(&checkout), Err(Error::Changed));
    assert_eq!(stage(edit()).unwrap_err(), Error::Unsupported);
    fs::write(&file, b"new\n").unwrap();
    assert_eq!(
        stage(partial(root, Some(b"new\n"), b"chosen\r\n")).unwrap_err(),
        Error::Unsupported
    );
    let pending = stage(partial(root, Some(b"new\n"), b"chosen\n")).unwrap();
    fs::write(&file, b"now\n").unwrap();
    assert_eq!(pending.apply(&checkout), Err(Error::Changed));
    assert_eq!(index(root), old);
    assert_eq!(fs::read(file).unwrap(), b"now\n");
}
