#![cfg(unix)]
#[path = "commit/signing.rs"]
mod signing;
mod support;

use keepdeck_git::checkout::Checkout;
use keepdeck_git::commit::{
    prepare, prepare_amend, requirements, Candidate, Error, Requirements, MAX_MESSAGE_BYTES,
};
use keepdeck_git::{index, spawns, GitError};
use std::fs;
use std::os::unix::fs::{symlink, PermissionsExt};
use std::path::Path;
use std::sync::atomic::AtomicBool;
use support::git;

fn init() -> (tempfile::TempDir, Checkout) {
    let dir = tempfile::tempdir().unwrap();
    git(dir.path(), &["init", "-q", "-b", "main"], b"");
    let checkout = Checkout::open(dir.path()).unwrap();
    (dir, checkout)
}

fn read(checkout: &Checkout) -> Requirements {
    requirements(checkout, &AtomicBool::new(false)).unwrap()
}

fn rejected(checkout: &Checkout) {
    let error = requirements(checkout, &AtomicBool::new(false)).unwrap_err();
    assert!(
        matches!(error, GitError::InvalidInput(ref reason) if reason == "commit requirements unavailable")
    );
}

fn executable(path: &Path) {
    fs::write(path, "#!/bin/sh\necho ran > ran\nexit 1\n").unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

#[test]
fn an_unborn_draft_reports_each_executable_commit_hook_without_running_any() {
    let (dir, checkout) = init();
    let root = dir.path();
    let hooks = root.join(".git/hooks");
    fs::create_dir_all(&hooks).unwrap();
    assert_eq!(
        read(&checkout),
        Requirements {
            hooks: false,
            signing: false
        }
    );
    for name in [
        "pre-commit",
        "prepare-commit-msg",
        "commit-msg",
        "post-commit",
        "post-index-change",
        "reference-transaction",
    ] {
        let hook = hooks.join(name);
        executable(&hook);
        assert!(read(&checkout).hooks, "{name}");
        fs::set_permissions(&hook, fs::Permissions::from_mode(0o644)).unwrap();
        assert!(!read(&checkout).hooks, "{name}");
    }
    assert!(!root.join("ran").exists());
    assert!(!root.join(".git/index").exists());
}

#[test]
fn linked_worktrees_share_default_hooks_but_resolve_relative_paths_from_their_own_root() {
    let (dir, main) = init();
    let root = dir.path();
    let tree = support::tree(root, &[]);
    let base = git(root, &["commit-tree", &tree, "-m", "base"], b"");
    git(root, &["update-ref", "HEAD", &base], b"");
    git(root, &["worktree", "add", "-q", "--detach", "linked"], b"");
    let linked = root.join("linked");
    let sub = linked.join("sub");
    fs::create_dir(&sub).unwrap();
    let other = Checkout::open(&sub).unwrap();
    fs::create_dir_all(root.join(".git/hooks")).unwrap();
    executable(&root.join(".git/hooks/pre-commit"));
    assert!(read(&other).hooks);
    git(root, &["config", "core.hooksPath", "custom hooks"], b"");
    fs::create_dir(linked.join("custom hooks")).unwrap();
    executable(&linked.join("custom hooks/post-commit"));
    assert!(read(&other).hooks);
    assert!(!read(&main).hooks);
    git(root, &["config", "extensions.worktreeConfig", "true"], b"");
    git(root, &["config", "commit.gpgSign", "yes"], b"");
    git(
        &linked,
        &["config", "--worktree", "commit.gpgSign", "off"],
        b"",
    );
    git(
        &linked,
        &["config", "--worktree", "core.hooksPath", "/dev/null"],
        b"",
    );
    assert_eq!(
        read(&other),
        Requirements {
            hooks: false,
            signing: false
        }
    );
    assert!(read(&main).signing);
    assert!(!linked.join("ran").exists());
}

#[test]
fn named_hooks_and_signing_survive_disabled_file_hooks_without_starting_programs() {
    let (dir, checkout) = init();
    let root = dir.path();
    executable(&root.join("probe"));
    for key in ["gpg.program", "credential.helper", "core.fsmonitor"] {
        git(root, &["config", key, "./probe"], b"");
    }
    git(root, &["config", "core.hooksPath", "/dev/null"], b"");
    git(root, &["config", "include.path", "included"], b"");
    let config = root.join(".git/included");
    fs::write(&config, "[commit]\n gpgSign = on\n").unwrap();
    assert_eq!(
        read(&checkout),
        Requirements {
            hooks: false,
            signing: true
        }
    );
    let hook = |event| {
        format!(
        "[commit]\n gpgSign = on\n[hook \"private.name\"]\n event = {event}\n command = ./probe\n"
    )
    };
    fs::write(&config, hook("reference-transaction")).unwrap();
    let supported = std::process::Command::new("git")
        .current_dir(root)
        .env_clear()
        .env("PATH", keepdeck_env::augmented_path())
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("HOME", root)
        .args(["hook", "-h"])
        .output()
        .unwrap();
    if String::from_utf8_lossy(&supported.stdout).contains("hook list")
        || String::from_utf8_lossy(&supported.stderr).contains("hook list")
    {
        assert_eq!(
            read(&checkout),
            Requirements {
                hooks: true,
                signing: true
            }
        );
        fs::write(&config, hook("pre-push")).unwrap();
        assert!(!read(&checkout).hooks);
    } else {
        rejected(&checkout);
    }
    fs::write(&config, "[hook \"private.name\"]\n event = pre-commit\n").unwrap();
    rejected(&checkout);
    assert!(!root.join("ran").exists());
}

#[test]
fn ambiguous_config_and_replaced_checkout_fail_without_diagnostics_or_writes() {
    let (dir, checkout) = init();
    let root = dir.path();
    let before = spawns();
    let result = requirements(&checkout, &AtomicBool::new(true));
    assert!(
        matches!(result, Err(GitError::Spawn(e)) if e.kind() == std::io::ErrorKind::Interrupted)
    );
    assert_eq!(spawns(), before);

    git(root, &["config", "include.path", "included"], b"");
    let config = root.join(".git/included");
    fs::write(&config, "[commit]\n gpgSign = private-value\n").unwrap();
    rejected(&checkout);
    fs::write(
        &config,
        format!(
            "[hook \"{}\"]\n event = pre-commit\n command = private\n",
            "x".repeat(20_000)
        ),
    )
    .unwrap();
    rejected(&checkout);
    fs::write(&config, "[core]\n hooksPath = private-loop\n").unwrap();
    symlink("private-loop", root.join("private-loop")).unwrap();
    rejected(&checkout);
    fs::write(&config, "").unwrap();
    fs::rename(root.join(".git"), root.join("private-old")).unwrap();
    git(root, &["init", "-q", "-b", "main"], b"");
    rejected(&checkout);
}

fn staged() -> (tempfile::TempDir, Checkout) {
    let (dir, checkout) = init();
    let root = dir.path();
    git(root, &["config", "user.name", "Test Author"], b"");
    git(root, &["config", "user.email", "test@example.invalid"], b"");
    fs::write(root.join("file"), b"staged").unwrap();
    git(root, &["add", "file"], b"");
    fs::write(root.join("file"), b"working").unwrap();
    (dir, checkout)
}

fn version(checkout: &Checkout) -> String {
    keepdeck_git::snapshot::read_for_index(checkout)
        .unwrap()
        .version
}

fn plan(checkout: &Checkout) -> Candidate {
    prepare(checkout, &version(checkout), "local message").unwrap()
}

#[test]
fn publication_creates_real_head_and_branch_logs_or_refuses_a_collision() {
    let (dir, main) = staged();
    let root = dir.path();
    let check_logs = |checkout: &Checkout, branch: &str, oid: &str| {
        let layout = checkout.layout();
        for path in [
            layout.private.join("logs/HEAD"),
            layout.common.join("logs/refs/heads").join(branch),
        ] {
            let log = fs::read_to_string(path).unwrap();
            assert!(log.contains(&format!(" {oid} Test Author <test@example.invalid> ")));
        }
    };
    assert!(!main.layout().common.join("logs").exists());
    let first = plan(&main).apply(&main, |_| Ok(())).unwrap();
    check_logs(&main, "main", &first);

    git(
        root,
        &["worktree", "add", "-q", "-b", "topic", "linked"],
        b"",
    );
    let linked = root.join("linked");
    let other = Checkout::open(&linked).unwrap();
    fs::write(linked.join("file"), "linked").unwrap();
    git(&linked, &["add", "file"], b"");
    let common = other.layout().common.join("logs");
    let private = other.layout().private.join("logs");
    fs::rename(&common, root.join("old-common")).unwrap();
    fs::rename(private, root.join("old-private")).unwrap();
    let pending = plan(&other);
    fs::write(&common, "occupied").unwrap();
    assert_eq!(
        pending.apply(&other, |_| panic!("unexpected recording")),
        Err(Error::Unavailable)
    );
    assert_eq!(fs::read(&common).unwrap(), b"occupied");
    assert_eq!(git(&linked, &["rev-parse", "HEAD"], b""), first);
    fs::remove_file(common).unwrap();
    let next = plan(&other).apply(&other, |_| Ok(())).unwrap();
    check_logs(&other, "topic", &next);
}

#[test]
fn amend_refuses_an_unavailable_parent_at_a_shallow_boundary_before_approval() {
    let (dir, checkout) = staged();
    let root = dir.path();
    let tree = git(root, &["write-tree"], b"");
    let parent = git(root, &["commit-tree", &tree, "-m", "parent"], b"");
    let tip = git(root, &["commit-tree", &tree, "-p", &parent, "-m", "tip"], b"");
    git(root, &["update-ref", "HEAD", &tip], b"");
    fs::write(root.join(".git/shallow"), format!("{tip}\n")).unwrap();
    // Being shallow is not itself a reason to reject a locally available parent.
    let plan = prepare_amend(&checkout, &version(&checkout), "new subject").unwrap();
    assert_eq!(plan.amend().unwrap().parents, std::slice::from_ref(&parent));
    drop(plan);
    let loose = root.join(".git/objects").join(&parent[..2]).join(&parent[2..]);
    fs::rename(loose, root.join(".git/hidden-parent")).unwrap();
    assert!(matches!(
        prepare_amend(&checkout, &version(&checkout), "new subject"),
        Err(Error::Unsupported)
    ));
    assert_eq!(git(root, &["rev-parse", "HEAD"], b""), tip);
    assert_eq!(fs::read(root.join("file")).unwrap(), b"working");
}

#[test]
fn amend_only_the_message_of_a_published_root_keeps_authorship_and_unstaged_bytes() {
    let (dir, checkout) = staged();
    let root = dir.path();
    assert!(matches!(
        prepare_amend(&checkout, &version(&checkout), "initial"),
        Err(Error::Unsupported)
    ));
    let tree = git(root, &["write-tree"], b"");
    let author = "Original Author <author@example.invalid> 953323200 -0345";
    let commit =
        format!("tree {tree}\nauthor {author}\ncommitter {author}\n\nsubject\n\nparent fake");
    let oid = git(
        root,
        &["hash-object", "-w", "-t", "commit", "--stdin"],
        commit.as_bytes(),
    );
    git(root, &["update-ref", "HEAD", &oid], b"");
    let remote = git(
        root,
        &["commit-tree", &tree, "-p", &oid, "-m", "remote"],
        b"",
    );
    git(
        root,
        &["update-ref", "refs/remotes/origin/shared", &remote],
        b"",
    );
    let before = fs::read(root.join(".git/index")).unwrap();
    let candidate = prepare_amend(&checkout, &version(&checkout), "new subject").unwrap();
    let amend = candidate.amend().unwrap();
    assert!(amend.parents.is_empty() && amend.published);
    assert_eq!(amend.replaced, oid);
    assert_eq!(candidate.tree(), tree);
    let approval = candidate.into_approval().unwrap();
    let candidate = approval.resume(&checkout).unwrap();
    let updated = candidate.apply(&checkout, |_| Ok(())).unwrap();
    assert_ne!(updated, oid);
    let raw = git(root, &["cat-file", "commit", "HEAD"], b"");
    assert!(raw.starts_with(&format!(
        "tree {tree}\nauthor {author}\ncommitter Test Author "
    )));
    assert!(raw.ends_with("\n\nnew subject"));
    assert_eq!(git(root, &["rev-parse", "origin/shared"], b""), remote);
    assert_eq!(fs::read(root.join(".git/index")).unwrap(), before);
    assert_eq!(fs::read(root.join("file")).unwrap(), b"working");
}

#[test]
fn amend_a_merge_reuses_both_parents_in_order_and_replaces_the_tree() {
    let (dir, checkout) = staged();
    let root = dir.path();
    let left = plan(&checkout).apply(&checkout, |_| Ok(())).unwrap();
    let tree = git(root, &["rev-parse", "HEAD^{tree}"], b"");
    let right = git(root, &["commit-tree", &tree, "-m", "second"], b"");
    let merge = git(
        root,
        &[
            "commit-tree",
            &tree,
            "-p",
            &right,
            "-p",
            &left,
            "-m",
            "merge",
        ],
        b"",
    );
    git(root, &["update-ref", "HEAD", &merge], b"");
    git(root, &["add", "file"], b"");
    let candidate = prepare_amend(&checkout, &version(&checkout), "amended merge").unwrap();
    let info = candidate.amend().unwrap();
    assert_eq!(info.replaced, merge);
    assert!(!info.published);
    assert_eq!(info.parents, [right.clone(), left.clone()]);
    assert_ne!(candidate.tree(), tree);
    candidate.apply(&checkout, |_| Ok(())).unwrap();
    assert_eq!(
        git(root, &["log", "-1", "--format=%P"], b""),
        format!("{right} {left}")
    );
    assert_eq!(git(root, &["show", "HEAD:file"], b""), "working");
}

#[test]
fn amend_rechecks_the_index_post_rewrite_hook_and_publication_before_cas() {
    let (dir, checkout) = staged();
    let root = dir.path();
    let old = plan(&checkout).apply(&checkout, |_| Ok(())).unwrap();
    let amend = || prepare_amend(&checkout, &version(&checkout), "new subject");
    let approval = amend().unwrap().into_approval().unwrap();
    git(root, &["add", "file"], b"");
    assert!(matches!(approval.resume(&checkout), Err(Error::Changed)));
    let candidate = amend().unwrap();
    fs::create_dir_all(root.join(".git/hooks")).unwrap();
    let hook = root.join(".git/hooks/post-rewrite");
    executable(&hook);
    assert!(matches!(amend(), Err(Error::Hooks)));
    assert_eq!(candidate.apply(&checkout, |_| panic!()), Err(Error::Hooks));
    assert!(!read(&checkout).hooks);
    assert!(!root.join("ran").exists());
    fs::remove_file(hook).unwrap();
    let before = index::evidence(&checkout).unwrap();
    let result = amend().unwrap().apply(&checkout, |_| {
        git(
            root,
            &["update-ref", "refs/remotes/origin/published", &old],
            b"",
        );
        Ok(())
    });
    assert_eq!(result, Err(Error::Changed));
    assert_eq!(git(root, &["rev-parse", "HEAD"], b""), old);
    assert_eq!(index::evidence(&checkout).unwrap(), before);
}

#[test]
fn first_and_following_commits_preserve_the_index_and_the_unstaged_side() {
    let (dir, checkout) = staged();
    let root = dir.path();
    let message = "-F private\n\nТело сообщения\n# literal line";
    let mut parent = String::new();
    for staged in ["staged", "second"] {
        if !parent.is_empty() {
            fs::write(root.join("file"), staged).unwrap();
            git(root, &["add", "file"], b"");
        }
        fs::write(root.join("file"), "before click").unwrap();
        let before = fs::read(root.join(".git/index")).unwrap();
        let pending = prepare(&checkout, &version(&checkout), message).unwrap();
        assert!(!root.join(".git/index.lock").exists());
        fs::write(root.join("file"), "after click").unwrap();
        let expected = index::evidence(&checkout).unwrap();
        let mut recorded = None;
        let published = pending
            .apply(&checkout, |facts| {
                assert!(root.join(".git/index.lock").exists());
                assert_eq!(facts.before, expected);
                assert_eq!(index::evidence(&checkout).unwrap(), facts.before);
                assert_eq!(facts.after.index, facts.before.index);
                recorded = Some(facts);
                Ok(())
            })
            .unwrap();
        let facts = recorded.unwrap();
        assert_eq!(facts.oid, published);
        assert_eq!(facts.tree, git(root, &["rev-parse", "HEAD^{tree}"], b""));
        assert_eq!(
            facts.after,
            index::evidence(&Checkout::open(root).unwrap()).unwrap()
        );
        assert_eq!(fs::read(root.join(".git/index")).unwrap(), before);
        assert_eq!(fs::read(root.join("file")).unwrap(), b"after click");
        assert_eq!(git(root, &["symbolic-ref", "HEAD"], b""), "refs/heads/main");
        assert_eq!(git(root, &["rev-parse", "HEAD"], b""), published);
        assert_eq!(git(root, &["show", "HEAD:file"], b""), staged);
        assert_eq!(git(root, &["log", "-1", "--format=%P"], b""), parent);
        assert_eq!(git(root, &["log", "-1", "--format=%B"], b""), message);
        assert_eq!(git(root, &["diff", "--cached", "--name-only"], b""), "");
        assert_eq!(git(root, &["diff", "--name-only"], b""), "file");
        assert!(matches!(
            prepare(&checkout, &version(&checkout), message),
            Err(Error::Unsupported)
        ));
        parent = published;
    }
}

#[test]
fn recording_can_stop_an_initial_commit_with_its_objects_ready_and_head_unborn() {
    let (dir, checkout) = staged();
    let root = dir.path();
    let before = index::evidence(&checkout).unwrap();
    let result = plan(&checkout).apply(&checkout, |facts| {
        assert_eq!(facts.before, before);
        assert_eq!(keepdeck_git::repo::head_commit(root).unwrap(), None);
        assert_eq!(
            git(
                root,
                &["rev-parse", &format!("{}^{{tree}}", facts.oid)],
                b""
            ),
            facts.tree
        );
        Err(std::io::Error::other("journal unavailable"))
    });
    assert_eq!(result, Err(Error::Recording));
    assert_eq!(index::evidence(&checkout).unwrap(), before);
    assert!(!root.join(".git/index.lock").exists());
    assert!(!root.join(".git/HEAD.lock").exists());
    assert!(!root.join(".git/refs/heads/main.lock").exists());
}

#[test]
fn recording_cannot_hide_a_changed_branch_or_index_from_publication() {
    let (dir, checkout) = staged();
    let root = dir.path();
    let first = plan(&checkout).apply(&checkout, |_| Ok(())).unwrap();
    git(root, &["branch", "side"], b"");
    let path = root.join(".git/index");
    let original = fs::read(&path).unwrap();
    git(root, &["add", "file"], b"");
    // Simulate another writer ignoring the locks. Both branches start at
    // the same tip, so comparing only the resolved OID would miss the switch.
    let switched = plan(&checkout).apply(&checkout, |_| {
        fs::write(root.join(".git/HEAD"), b"ref: refs/heads/side\n")
    });
    assert_eq!(switched, Err(Error::Changed));
    assert_eq!(git(root, &["symbolic-ref", "HEAD"], b""), "refs/heads/side");
    let changed = plan(&checkout).apply(&checkout, |_| fs::write(&path, &original));
    assert_eq!(changed, Err(Error::Changed));
    assert_eq!(fs::read(path).unwrap(), original);
    for branch in ["main", "side"] {
        assert_eq!(git(root, &["rev-parse", branch], b""), first);
    }
}

#[test]
fn recording_cannot_enable_hooks_or_take_over_a_foreign_index_lock() {
    let (dir, checkout) = staged();
    let root = dir.path();
    let before = index::evidence(&checkout).unwrap();
    let hooks = root.join("custom");
    fs::create_dir(&hooks).unwrap();
    executable(&hooks.join("reference-transaction"));
    let result = plan(&checkout).apply(&checkout, |_| {
        git(root, &["config", "core.hooksPath", "custom"], b"");
        Ok(())
    });
    assert_eq!(result, Err(Error::Hooks));
    assert!(!root.join("ran").exists());
    git(root, &["config", "--unset", "core.hooksPath"], b"");
    let lock = root.join(".git/index.lock");
    let result = plan(&checkout).apply(&checkout, |_| {
        fs::remove_file(&lock)?;
        fs::write(&lock, "another writer")
    });
    assert_eq!(result, Err(Error::Changed));
    assert_eq!(fs::read(lock).unwrap(), b"another writer");
    assert_eq!(index::evidence(&checkout).unwrap(), before);
}

#[test]
fn untracked_and_intent_alone_cannot_create_empty_initial_or_following_commit() {
    let (dir, checkout) = init();
    let root = dir.path();
    git(root, &["config", "user.name", "Test Author"], b"");
    git(root, &["config", "user.email", "test@example.invalid"], b"");
    for file in ["first", "other"] {
        fs::write(root.join(file), "loose").unwrap();
        let before = keepdeck_git::repo::head_commit(root).unwrap();
        for intent in [false, true] {
            if intent {
                git(root, &["add", "-N", file], b"");
            }
            assert!(matches!(
                prepare(&checkout, &version(&checkout), "empty"),
                Err(Error::Unsupported)
            ));
            assert_eq!(keepdeck_git::repo::head_commit(root).unwrap(), before);
        }
        if before.is_none() {
            git(root, &["add", file], b"");
            plan(&checkout).apply(&checkout, |_| Ok(())).unwrap();
        }
    }
}

#[test]
fn linked_checkout_rejects_moved_head_before_committing_to_its_own_branch() {
    let (dir, checkout) = staged();
    let root = dir.path();
    let first = plan(&checkout).apply(&checkout, |_| Ok(())).unwrap();
    git(
        root,
        &["worktree", "add", "-q", "-b", "topic", "linked"],
        b"",
    );
    let linked = root.join("linked");
    let other = Checkout::open(&linked).unwrap();
    fs::write(linked.join("file"), "linked").unwrap();
    git(&linked, &["add", "file"], b"");
    let pending = plan(&other);
    let tree = git(root, &["rev-parse", "HEAD^{tree}"], b"");
    let moved = git(
        root,
        &["commit-tree", &tree, "-p", &first, "-m", "external"],
        b"",
    );
    git(&linked, &["update-ref", "HEAD", &moved, &first], b"");
    assert_eq!(
        pending.apply(&other, |_| panic!("unexpected recording")),
        Err(Error::Changed)
    );
    let next = plan(&other).apply(&other, |_| Ok(())).unwrap();
    assert_eq!(git(&linked, &["rev-parse", "HEAD"], b""), next);
    assert_eq!(git(&linked, &["rev-parse", "HEAD^"], b""), moved);
    assert_eq!(git(&linked, &["show", "HEAD:file"], b""), "linked");
    assert_eq!(git(root, &["rev-parse", "HEAD"], b""), first);
}

#[test]
fn commit_requires_the_exact_branch_and_index_even_at_the_same_tip() {
    let (dir, checkout) = staged();
    let root = dir.path();
    let initial = plan(&checkout).apply(&checkout, |_| Ok(())).unwrap();
    git(root, &["branch", "side"], b"");
    git(root, &["add", "file"], b"");
    let pending = plan(&checkout);
    git(root, &["symbolic-ref", "HEAD", "refs/heads/side"], b"");
    assert_eq!(
        pending.apply(&checkout, |_| panic!("unexpected recording")),
        Err(Error::Changed)
    );
    let before = version(&checkout);
    let pending = plan(&checkout);
    fs::write(root.join("file"), "replacement").unwrap();
    git(root, &["add", "file"], b"");
    let replacement = fs::read(root.join(".git/index")).unwrap();
    assert!(matches!(
        prepare(&checkout, &before, "stale"),
        Err(Error::Changed)
    ));
    assert_eq!(
        pending.apply(&checkout, |_| panic!("unexpected recording")),
        Err(Error::Changed)
    );
    let pending = plan(&checkout);
    let lock = root.join(".git/index.lock");
    fs::write(&lock, "another writer").unwrap();
    assert_eq!(
        pending.apply(&checkout, |_| panic!("unexpected recording")),
        Err(Error::Busy)
    );
    assert_eq!(fs::read(lock).unwrap(), b"another writer");
    assert_eq!(fs::read(root.join(".git/index")).unwrap(), replacement);
    for branch in ["main", "side"] {
        assert_eq!(git(root, &["rev-parse", branch], b""), initial);
    }
}

#[test]
fn changes_in_execution_policy_stop_publication_without_running_programs() {
    let (dir, checkout) = staged();
    let root = dir.path();
    let before = fs::read(root.join(".git/index")).unwrap();
    executable(&root.join("probe"));
    git(root, &["config", "gpg.program", "./probe"], b"");
    let pending = plan(&checkout);
    git(root, &["config", "commit.gpgSign", "yes"], b"");
    assert_eq!(
        pending.apply(&checkout, |_| panic!("unexpected recording")),
        Err(Error::Signing)
    );
    git(root, &["config", "commit.gpgSign", "no"], b"");
    let pending = plan(&checkout);
    fs::create_dir_all(root.join(".git/hooks")).unwrap();
    executable(&root.join(".git/hooks/reference-transaction"));
    assert_eq!(
        pending.apply(&checkout, |_| panic!("unexpected recording")),
        Err(Error::Hooks)
    );
    fs::remove_file(root.join(".git/hooks/reference-transaction")).unwrap();
    let pending = plan(&checkout);
    git(
        root,
        &["config", "hook.example.event", "post-index-change"],
        b"",
    );
    git(root, &["config", "hook.example.command", "./probe"], b"");
    assert!(matches!(
        pending.apply(&checkout, |_| panic!("unexpected recording")),
        Err(Error::Hooks | Error::Unavailable)
    ));
    assert!(!root.join("ran").exists());
    assert_eq!(fs::read(root.join(".git/index")).unwrap(), before);
    assert_eq!(keepdeck_git::repo::head_commit(root).unwrap(), None);
}

#[test]
fn invalid_message_identity_or_checkout_never_publish() {
    let (dir, checkout) = staged();
    let root = dir.path();
    let current = version(&checkout);
    for message in [" \n\t", "test\0cut", &"x".repeat(MAX_MESSAGE_BYTES + 1)] {
        assert!(matches!(
            prepare(&checkout, &current, message),
            Err(Error::Invalid)
        ));
    }
    let pending = plan(&checkout);
    git(root, &["config", "user.email", ""], b"");
    assert_eq!(
        pending.apply(&checkout, |_| panic!("unexpected recording")),
        Err(Error::Identity)
    );
    git(root, &["config", "user.email", "test@example.invalid"], b"");
    let sub = root.join("sub");
    fs::create_dir(&sub).unwrap();
    assert!(matches!(
        prepare(&Checkout::open(&sub).unwrap(), &current, "msg"),
        Err(Error::Unsupported)
    ));
    let pending = plan(&checkout);
    fs::rename(root.join(".git"), root.join("old")).unwrap();
    git(root, &["init", "-q", "-b", "main"], b"");
    assert_eq!(
        pending.apply(&checkout, |_| panic!("unexpected recording")),
        Err(Error::Changed)
    );
    assert!(!root.join("old/index.lock").exists());
    assert_eq!(keepdeck_git::repo::head_commit(root).unwrap(), None);
}

#[test]
fn refuse_an_operation_or_unmerged_index_even_when_there_are_other_staged_files() {
    let (dir, checkout) = staged();
    let root = dir.path();
    let pending = plan(&checkout);
    let marker = root.join(".git/MERGE_HEAD");
    fs::write(&marker, "broken").unwrap();
    assert_eq!(
        pending.apply(&checkout, |_| panic!("unexpected recording")),
        Err(Error::Changed)
    );
    assert!(matches!(
        prepare(&checkout, &version(&checkout), "merge"),
        Err(Error::Unsupported)
    ));
    fs::remove_file(marker).unwrap();
    let oid = git(root, &["rev-parse", ":file"], b"");
    git(
        root,
        &["update-index", "--index-info"],
        format!("100644 {oid} 2\tconflict\n").as_bytes(),
    );
    assert!(matches!(
        prepare(&checkout, &version(&checkout), "conflict"),
        Err(Error::Unsupported)
    ));
    assert_eq!(keepdeck_git::repo::head_commit(root).unwrap(), None);
}
