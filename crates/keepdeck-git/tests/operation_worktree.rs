#![cfg(unix)]
mod support;
use keepdeck_git::checkout::Checkout;
use keepdeck_git::operation::worktree::{
    list, preview, reconcile, run, Action, Error, Plan, ResultState,
};
use std::fs;
use std::path::Path;
use support::git;

fn init(root: &Path) -> (Checkout, String) {
    git(root, &["init", "-qb", "main"], b"");
    fs::write(root.join(".gitignore"), "out/\n").unwrap();
    fs::write(root.join("file"), "first").unwrap();
    git(root, &["add", "."], b"");
    git(root, &["commit", "-qm", "root"], b"");
    (
        Checkout::open(root).unwrap(),
        git(root, &["rev-parse", "HEAD"], b""),
    )
}

fn apply(c: &Checkout, action: Action) -> Plan {
    let plan = preview(c, &action).unwrap();
    assert_eq!(run(c, &plan), Ok(ResultState::Completed), "{action:?}");
    plan
}

fn id(c: &Checkout, path: &Path) -> String {
    list(c)
        .unwrap()
        .into_iter()
        .find(|r| r.path == path)
        .unwrap()
        .id
}

#[test]
fn existing_branch_attaches_lock_blocks_move_and_remove_keeps_the_branch() {
    let repo = tempfile::tempdir().unwrap();
    let (c, commit) = init(repo.path());
    let root = c.selected();
    let parent = tempfile::tempdir().unwrap();
    let path = parent.path().canonicalize().unwrap().join("free");
    let new = path.with_file_name("new name");
    let create = |branch: &str| Action::Create {
        path: path.clone(),
        branch: branch.into(),
        commit: commit.clone(),
        new_branch: false,
    };
    assert_eq!(preview(&c, &create("main")), Err(Error::Occupied));
    assert_eq!(
        preview(&c, &Action::Remove { id: id(&c, root) }),
        Err(Error::Main)
    );
    git(root, &["branch", "free"], b"");
    apply(&c, create("free"));
    assert_eq!(
        git(&path, &["symbolic-ref", "HEAD"], b""),
        "refs/heads/free"
    );
    let other = path.with_file_name("other");
    let occupied = Action::Create {
        path: other,
        branch: "free".into(),
        commit: commit.clone(),
        new_branch: false,
    };
    assert_eq!(preview(&c, &occupied), Err(Error::Occupied));
    apply(&c, Action::Lock { id: id(&c, &path) });
    assert_eq!(
        preview(
            &c,
            &Action::Move {
                id: id(&c, &path),
                path: new.clone()
            }
        ),
        Err(Error::Locked)
    );
    assert_eq!(
        preview(&c, &Action::Remove { id: id(&c, &path) }),
        Err(Error::Locked)
    );
    apply(&c, Action::Unlock { id: id(&c, &path) });
    let moved = apply(
        &c,
        Action::Move {
            id: id(&c, &path),
            path: new.clone(),
        },
    );
    assert_eq!(reconcile(&c, &moved), ResultState::Completed);
    assert!(!path.exists());
    let removed = apply(&c, Action::Remove { id: id(&c, &new) });
    assert_eq!(git(root, &["rev-parse", "refs/heads/free"], b""), commit);
    fs::create_dir(&new).unwrap();
    fs::write(new.join("unrelated"), "keep").unwrap();
    assert_eq!(reconcile(&c, &removed), ResultState::Unknown);
    assert!(new.join("unrelated").exists());
}

#[test]
fn removal_rechecks_dirty_untracked_ignored_and_hidden_index_changes() {
    let repo = tempfile::tempdir().unwrap();
    let (c, commit) = init(repo.path());
    let parent = tempfile::tempdir().unwrap();
    let path = parent.path().canonicalize().unwrap().join("copy");
    apply(
        &c,
        Action::Create {
            path: path.clone(),
            branch: "new".into(),
            commit,
            new_branch: true,
        },
    );
    let removal = Action::Remove { id: id(&c, &path) };
    let root = c.selected();
    git(root, &["config", "filter.lfs.required", "true"], b"");
    git(root, &["config", "filter.lfs.process", "exit 1"], b"");
    let p = preview(&c, &removal).unwrap();
    for file in ["temp", "out/ignored", "file"] {
        let changed = path.join(file);
        fs::create_dir_all(changed.parent().unwrap()).unwrap();
        fs::write(&changed, "unsaved").unwrap();
        assert_eq!(run(&c, &p), Err(Error::Dirty), "{file}");
        assert_eq!(fs::read(&changed).unwrap(), b"unsaved");
        fs::remove_file(changed).unwrap();
        if file == "out/ignored" {
            fs::remove_dir(path.join("out")).unwrap();
        }
    }
    git(&path, &["update-index", "--assume-unchanged", "file"], b"");
    fs::write(path.join("file"), "hidden").unwrap();
    assert_eq!(preview(&c, &removal), Err(Error::Dirty));
}

#[test]
fn removal_requires_a_safe_comparison_in_both_checkouts() {
    use std::time::{Duration, SystemTime};

    let tmp = tempfile::tempdir().unwrap();
    let parent = tmp.path().canonicalize().unwrap();
    let root = parent.join("repo");
    fs::create_dir(&root).unwrap();
    let (c, commit) = init(&root);
    let path = parent.join("topic");
    git(&root, &["worktree", "add", "-q", "../topic"], b"");
    let removal = Action::Remove { id: id(&c, &path) };
    let attrs = root.join(".git/info/attributes");
    fs::create_dir_all(attrs.parent().unwrap()).unwrap();
    fs::write(&attrs, "file filter=Case.trace\n").unwrap();
    let target = Checkout::open(&path).unwrap();
    for checkout in [&c, &target] {
        fs::File::open(checkout.layout().private.join("index"))
            .unwrap()
            .set_modified(SystemTime::now() + Duration::from_secs(60))
            .unwrap();
    }
    let plan = preview(&c, &removal).unwrap();
    git(&root, &["config", "extensions.worktreeConfig", "true"], b"");
    git(
        &path,
        &[
            "config",
            "--worktree",
            "filter.Case.trace.clean",
            "touch ../ran; cat",
        ],
        b"",
    );
    assert_eq!(run(&c, &plan), Err(Error::Unsupported));
    git(
        &root,
        &["config", "--unset", "extensions.worktreeConfig"],
        b"",
    );
    git(
        &root,
        &["config", "filter.Case.trace.clean", "touch ../ran; cat"],
        b"",
    );
    // Identical raw bytes do not prove a clean tree when Git needs an
    // optional conversion. Force a rehash without changing the contents.
    let rehash = |checkout: &Path| {
        fs::File::open(checkout.join("file"))
            .unwrap()
            .set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(120))
            .unwrap();
    };
    rehash(&path);
    assert_eq!(run(&c, &plan), Err(Error::ExternalFilter));
    assert_eq!(fs::read(path.join("file")).unwrap(), b"first");
    let local = root.join(".gitattributes");
    fs::rename(attrs, &local).unwrap();
    rehash(&root);
    assert_eq!(preview(&c, &removal), Err(Error::ExternalFilter));
    fs::remove_file(local).unwrap();
    assert_eq!(
        preview(
            &c,
            &Action::Create {
                path: parent.join("new"),
                branch: "new".into(),
                commit,
                new_branch: true,
            }
        ),
        Err(Error::ExternalFilter)
    );
    apply(&c, removal);
    assert!(!path.exists());
    assert!(!target.layout().private.exists());
    assert!(!parent.join("ran").exists());
}

#[test]
fn removal_keeps_its_configuration_through_gits_final_status() {
    use std::{env, os::unix::fs::PermissionsExt, process::Command};

    const CHILD: &str = "KEEPDECK_TEST_REMOVE_HOME";
    if let Some(home) = env::var_os(CHILD) {
        let home = Path::new(&home);
        let c = Checkout::open(&home.join("source")).unwrap();
        let path = home.join("topic");
        let plan = preview(&c, &Action::Remove { id: id(&c, &path) }).unwrap();
        assert_eq!(run(&c, &plan), Ok(ResultState::Unknown));
        return;
    }

    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().canonicalize().unwrap();
    let root = home.join("repo");
    fs::create_dir(&root).unwrap();
    let (main, _) = init(&root);
    for path in ["../source", "../topic"] {
        git(&root, &["worktree", "add", "-q", path], b"");
    }
    let before = list(&main).unwrap();
    fs::create_dir_all(root.join(".git/info")).unwrap();
    fs::write(root.join(".git/info/attributes"), "file filter=late\n").unwrap();
    git(&root, &["config", "include.path", "late"], b"");
    fs::write(
        home.join("system"),
        "[filter \"lfs\"]\nprocess = touch $HOME/ran\nrequired = true\n",
    )
    .unwrap();
    // Install a new driver only after the last check. A live config would
    // let that driver hide the concurrent edit from worktree remove.
    let script = home.join("git");
    fs::write(
        &script,
        r#"#!/bin/sh
set -e
for arg do
    if [ "$arg" = remove ]; then
        printf '%s\n' '[filter "late"]' 'clean = touch $HOME/ran && printf first' > "$HOME/repo/.git/late"
        printf edits > "$HOME/topic/file"
        touch -t 200201010000 "$HOME/topic/file"
    fi
done
exec "$REAL_GIT" "$@"
"#,
    )
    .unwrap();
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
    let path = keepdeck_env::augmented_path();
    let result = Command::new(env::current_exe().unwrap())
        .args([
            "--exact",
            "removal_keeps_its_configuration_through_gits_final_status",
        ])
        .env_clear()
        .env("HOME", &home)
        .env("GIT_CONFIG_SYSTEM", home.join("system"))
        .env("REAL_GIT", keepdeck_env::find_program("git", path).unwrap())
        .env(
            "PATH",
            env::join_paths(std::iter::once(home.clone()).chain(env::split_paths(path))).unwrap(),
        )
        .env(CHILD, &home)
        .status()
        .unwrap();
    assert!(result.success());
    assert!(!home.join("ran").exists());
    assert_eq!(fs::read(home.join("topic/file")).unwrap(), b"edits");
    assert_eq!(list(&main).unwrap(), before);

    fs::remove_file(root.join(".git/info/attributes")).unwrap();
    let topic = home.join("topic");
    git(&topic, &["restore", "file"], b"");
    let source = Checkout::open(&home.join("source")).unwrap();
    apply(
        &source,
        Action::Remove {
            id: id(&main, &topic),
        },
    );
    assert!(!topic.exists());
    assert_eq!(
        list(&main).unwrap(),
        before
            .into_iter()
            .filter(|row| row.path != topic)
            .collect::<Vec<_>>()
    );
    source.verify().unwrap();
}

#[test]
fn detached_removal_requires_a_surviving_ref_even_at_dispatch() {
    let repo = tempfile::tempdir().unwrap();
    let (c, commit) = init(repo.path());
    let parent = tempfile::tempdir().unwrap();
    let path = parent.path().canonicalize().unwrap().join("detached");
    apply(
        &c,
        Action::Detach {
            path: path.clone(),
            commit,
        },
    );
    git(&path, &["commit", "--allow-empty", "-qm", "only here"], b"");
    let head = git(&path, &["rev-parse", "HEAD"], b"");
    let removal = Action::Remove { id: id(&c, &path) };
    assert_eq!(preview(&c, &removal), Err(Error::Unsupported));

    git(&path, &["branch", "keep"], b"");
    let plan = preview(&c, &removal).unwrap();
    git(c.selected(), &["branch", "-D", "keep"], b"");
    assert_eq!(run(&c, &plan), Err(Error::Unsupported));
    assert_eq!(git(&path, &["rev-parse", "HEAD"], b""), head);

    git(&path, &["tag", "-a", "saved", "-m", "saved"], b"");
    let removed = apply(&c, removal);
    assert!(!path.exists());
    assert_eq!(git(c.selected(), &["rev-parse", "saved^{}"], b""), head);
    git(c.selected(), &["tag", "-d", "saved"], b"");
    assert_eq!(reconcile(&c, &removed), ResultState::Unknown);
}

#[test]
fn removal_protects_abandoned_commits_on_both_sides_of_the_private_log() {
    let repo = tempfile::tempdir().unwrap();
    let (c, commit) = init(repo.path());
    let parent = tempfile::tempdir().unwrap();
    let path = parent.path().canonicalize().unwrap().join("detached");
    git(
        c.selected(),
        &["worktree", "add", "--detach", path.to_str().unwrap(), "main"],
        b"",
    );
    git(&path, &["commit", "--allow-empty", "-qm", "only here"], b"");
    let abandoned = git(&path, &["rev-parse", "HEAD"], b"");
    git(&path, &["switch", "--detach", "main"], b"");
    let removal = Action::Remove { id: id(&c, &path) };
    assert_eq!(preview(&c, &removal), Err(Error::Unsupported));

    // Simulate expiry up to the switch and a long history after it. Only
    // the old side outside the recovery UI's last page still names the commit.
    let log = Checkout::open(&path).unwrap().layout().private.join("logs/HEAD");
    let history = fs::read_to_string(&log).unwrap();
    let switch = history.lines().next_back().unwrap();
    assert!(switch.starts_with(&abandoned));
    let later = format!("{commit} {commit} Test <test@example.invalid> 1700000000 +0000\treset\n");
    fs::write(&log, format!("{switch}\n{}", later.repeat(2048))).unwrap();
    assert_eq!(preview(&c, &removal), Err(Error::Unsupported));
    git(&path, &["tag", "keep-old", &abandoned], b"");
    preview(&c, &removal).unwrap();

    // A clean attached branch can also acquire an unprotected commit
    // between approval and dispatch without moving the selected HEAD.
    git(&path, &["switch", "-c", "topic"], b"");
    let attached = Action::Remove { id: id(&c, &path) };
    let approved = preview(&c, &attached).unwrap();
    git(&path, &["switch", "--detach", "HEAD"], b"");
    git(&path, &["commit", "--allow-empty", "-qm", "later"], b"");
    let later = git(&path, &["rev-parse", "HEAD"], b"");
    git(&path, &["switch", "topic"], b"");
    assert_eq!(run(&c, &approved), Err(Error::Unsupported));
    assert!(fs::read_to_string(&log).unwrap().contains(&later));
    git(&path, &["branch", "keep-later", &later], b"");
    apply(&c, attached);
    assert!(!path.exists());
}

#[test]
fn removal_checks_for_nested_git_directories_and_files_hidden_from_status() {
    let repo = tempfile::tempdir().unwrap();
    let (c, _) = init(repo.path());
    let parent = tempfile::tempdir().unwrap();
    let path = parent.path().canonicalize().unwrap().join("topic");
    git(
        c.selected(),
        &["worktree", "add", "-qb", "topic", path.to_str().unwrap()],
        b"",
    );
    let inner = path.join("tracked/inner");
    fs::create_dir_all(&inner).unwrap();
    fs::write(inner.join("file"), b"identical").unwrap();
    git(&path, &["add", "tracked"], b"");
    git(&path, &["commit", "-qm", "outer"], b"");
    let removal = Action::Remove { id: id(&c, &path) };
    let plan = preview(&c, &removal).unwrap();

    git(&inner, &["init", "-qb", "private"], b"");
    git(&inner, &["add", "file"], b"");
    git(&inner, &["commit", "-qm", "private history"], b"");
    let head = git(&inner, &["rev-parse", "HEAD"], b"");
    assert_eq!(git(&path, &["status", "--porcelain"], b""), "");
    assert_eq!(run(&c, &plan), Err(Error::Dirty));
    assert_eq!(git(&inner, &["rev-parse", "HEAD"], b""), head);

    let admin = parent.path().join("private.git");
    fs::rename(inner.join(".git"), &admin).unwrap();
    fs::write(inner.join(".git"), format!("gitdir: {}\n", admin.display())).unwrap();
    assert_eq!(preview(&c, &removal), Err(Error::Dirty));
    assert_eq!(git(&inner, &["rev-parse", "HEAD"], b""), head);
}

#[test]
fn a_new_checkout_at_the_same_path_needs_a_new_selection() {
    let repo = tempfile::tempdir().unwrap();
    let (c, _) = init(repo.path());
    let parent = tempfile::tempdir().unwrap();
    let path = parent.path().canonicalize().unwrap().join("topic");
    let name = path.to_str().unwrap();
    git(c.selected(), &["branch", "topic"], b"");
    let add = || git(c.selected(), &["worktree", "add", "-q", name, "topic"], b"");
    add();
    let old = id(&c, &path);
    // Prevent immediate reuse of the old inode on filesystems that recycle it.
    let _hold = fs::File::open(&path).unwrap();
    git(c.selected(), &["worktree", "remove", name], b"");
    add();
    assert_eq!(
        preview(&c, &Action::Remove { id: old }),
        Err(Error::Changed)
    );
    apply(&c, Action::Lock { id: id(&c, &path) });
}

#[test]
fn re_registering_the_same_empty_directory_invalidates_the_old_selection() {
    use std::os::unix::fs::MetadataExt;

    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    git(root, &["init", "-qb", "main"], b"");
    git(root, &["commit", "--allow-empty", "-qm", "root"], b"");
    let c = Checkout::open(root).unwrap();
    let parent = tempfile::tempdir().unwrap();
    let path = parent.path().canonicalize().unwrap().join("topic");
    let moved = path.with_file_name("offline");
    let name = path.to_str().unwrap();
    git(root, &["branch", "topic"], b"");
    let add = || git(root, &["worktree", "add", "-q", name, "topic"], b"");
    add();
    let old = list(&c).unwrap().into_iter().find(|r| r.path == path).unwrap();
    let original = Checkout::open(&path).unwrap();
    let admin = &original.layout().private;
    let previous = fs::metadata(admin).unwrap();
    let source = fs::metadata(&path).unwrap();
    let lock = admin.join("HEAD.lock");
    fs::write(&lock, b"").unwrap();
    assert_eq!(id(&c, &path), old.id);
    assert_eq!(old.verify_open(&c), Err(Error::Busy));
    fs::remove_file(lock).unwrap();

    // Keep the old descriptor open through prune to prevent inode reuse.
    fs::rename(&path, &moved).unwrap();
    git(root, &["worktree", "prune", "--expire=now"], b"");
    fs::rename(&moved, &path).unwrap();
    fs::remove_file(path.join(".git")).unwrap();
    add();
    assert_eq!(fs::metadata(&path).unwrap().ino(), source.ino());
    assert_ne!(fs::metadata(admin).unwrap().ino(), previous.ino());
    assert_eq!(old.verify_open(&c), Err(Error::Changed));
    assert_eq!(preview(&c, &Action::Remove { id: old.id }), Err(Error::Changed));
    apply(&c, Action::Remove { id: id(&c, &path) });
}

#[test]
fn locking_needs_no_commit_signature_and_accepts_explicit_absolute_paths() {
    let repo = tempfile::tempdir().unwrap();
    let (c, _) = init(repo.path());
    let root = c.selected();
    let parent = tempfile::tempdir().unwrap();
    let path = parent.path().canonicalize().unwrap().join("topic");
    git(
        root,
        &["worktree", "add", "-q", path.to_str().unwrap()],
        b"",
    );
    git(root, &["config", "commit.gpgSign", "true"], b"");
    git(root, &["config", "worktree.useRelativePaths", "false"], b"");
    apply(&c, Action::Lock { id: id(&c, &path) });
    apply(&c, Action::Unlock { id: id(&c, &path) });
    assert_eq!(git(root, &["config", "commit.gpgSign"], b""), "true");
    let lock = Action::Lock { id: id(&c, &path) };
    git(root, &["config", "worktree.useRelativePaths", "true"], b"");
    assert_eq!(preview(&c, &lock), Err(Error::Unsupported));
    git(root, &["config", "worktree.useRelativePaths", "false"], b"");
    git(root, &["config", "core.hooksPath", "custom"], b"");
    assert_eq!(preview(&c, &lock), Err(Error::Unsupported));
}

#[test]
fn pinned_parent_and_registration_cannot_be_substituted() {
    let repo = tempfile::tempdir().unwrap();
    let (c, commit) = init(repo.path());
    let tmp = tempfile::tempdir().unwrap();
    let parent = tmp.path().canonicalize().unwrap().join("parent");
    fs::create_dir(&parent).unwrap();
    let path = parent.join("detached");
    let gitlink = support::tree(c.selected(), &[("160000 commit", &commit, b"nested")]);
    let nested = git(
        c.selected(),
        &["commit-tree", &gitlink, "-m", "nested"],
        b"",
    );
    assert_eq!(
        preview(
            &c,
            &Action::Detach {
                path: path.clone(),
                commit: nested
            }
        ),
        Err(Error::Unsupported)
    );
    let create = Action::Detach {
        path: path.clone(),
        commit,
    };
    let plan = preview(&c, &create).unwrap();
    fs::rename(&parent, parent.with_file_name("old")).unwrap();
    fs::create_dir(&parent).unwrap();
    assert_eq!(run(&c, &plan), Err(Error::Changed));
    assert!(!path.exists());
    apply(&c, create);
    assert_eq!(git(&path, &["branch", "--show-current"], b""), "");
    let occupied = parent.join("here");
    fs::create_dir(&occupied).unwrap();
    assert_eq!(
        preview(
            &c,
            &Action::Move {
                id: id(&c, &path),
                path: occupied
            }
        ),
        Err(Error::Exists)
    );
    let before = preview(&c, &Action::Remove { id: id(&c, &path) }).unwrap();
    git(
        c.selected(),
        &[
            "worktree",
            "lock",
            "--reason",
            "outside",
            path.to_str().unwrap(),
        ],
        b"",
    );
    assert_eq!(run(&c, &before), Err(Error::Changed));
    assert!(path.exists());
}

#[test]
fn lock_reports_only_a_required_clean_conversion() {
    use keepdeck_git::snapshot::{read_for_index, SnapshotError};
    use std::time::{Duration, SystemTime};

    let repo = tempfile::tempdir().unwrap();
    let (c, _) = init(repo.path());
    let root = c.selected();
    let parent = tempfile::tempdir().unwrap();
    let path = parent.path().canonicalize().unwrap().join("topic");
    git(root, &["worktree", "add", "-q", path.to_str().unwrap()], b"");
    let lock = Action::Lock { id: id(&c, &path) };
    fs::create_dir_all(root.join(".git/info")).unwrap();
    let attrs = root.join(".git/info/attributes");
    fs::write(&attrs, "file filter=lfs\n").unwrap();
    for key in ["filter.lfs.clean", "filter.lfs.process", "filter.lfs.smudge"] {
        git(root, &["config", key, "touch .git/ran; exit 1"], b"");
    }
    git(root, &["config", "filter.lfs.required", "true"], b"");
    let index = fs::File::open(root.join(".git/index")).unwrap();
    index
        .set_modified(SystemTime::now() + Duration::from_secs(60))
        .unwrap();
    assert!(preview(&c, &lock).is_ok());

    // The edit has the same length as the cached file. Git must hash it.
    fs::write(root.join("file"), "edits").unwrap();
    fs::File::open(root.join("file"))
        .unwrap()
        .set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(120))
        .unwrap();
    assert_eq!(read_for_index(&c), Err(SnapshotError::ExternalFilter));
    assert_eq!(preview(&c, &lock), Err(Error::ExternalFilter));

    // A competing status error has the same exit code, even with LFS enabled.
    git(root, &["config", "status.renames", "invalid"], b"");
    assert_eq!(read_for_index(&c), Err(SnapshotError::Unavailable));
    assert_eq!(preview(&c, &lock), Err(Error::Unavailable));
    git(root, &["config", "--unset", "status.renames"], b"");

    fs::remove_file(attrs).unwrap();
    assert_eq!(read_for_index(&c).unwrap().status.entries[0].unstaged, 'M');
    assert!(preview(&c, &lock).is_ok());
    assert!(!root.join(".git/ran").exists());
}
