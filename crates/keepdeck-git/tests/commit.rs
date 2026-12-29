#![cfg(unix)]
mod support;

use keepdeck_git::checkout::Checkout;
use keepdeck_git::commit::{requirements, Requirements};
use keepdeck_git::{spawns, GitError};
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
