use std::fs;
use std::path::Path;
use std::process::Command;

use keepdeck_git::checkout::{read_facts, FactsError, Kind};
use keepdeck_git::operation::worktree::worktree_link;
use keepdeck_git::{head, layout, repo, worktree};

fn git(dir: &Path, args: &[&str]) {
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
    assert!(output.status.success(), "{args:?}: {:?}", output.stderr);
}

#[test]
fn the_checkout_owns_an_index_even_before_its_first_commit() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().canonicalize().unwrap();
    git(&dir, &["init", "-q", "-b", "main"]);
    let sub = dir.join("search/src");
    fs::create_dir_all(&sub).unwrap();
    let unborn = layout::discover(&sub).unwrap();
    assert_eq!(unborn.root, dir);
    assert_eq!(unborn.private, dir.join(".git"));
    assert_eq!(unborn.common, unborn.private);
    assert!(layout::discover(&unborn.private).is_err());
    let facts = read_facts(&sub).unwrap().unwrap();
    assert_eq!(facts.selected, sub);
    assert_eq!(facts.layout, unborn);
    assert_eq!(facts.kind, Kind::Main);
    assert_eq!(facts.registrations.len(), 1);
    assert_eq!(facts.registrations[0].branch.as_deref(), Some("main"));
    assert_eq!(facts.registrations[0].head, None);
    git(&dir, &["commit", "-q", "--allow-empty", "-m", "root"]);
    git(
        &dir,
        &["worktree", "add", "-q", "--detach", "detached copy"],
    );
    let copy = dir.join("detached copy");
    let other = layout::discover(&copy).unwrap();
    assert_eq!(other.root, copy);
    assert_ne!(other.private, unborn.private);
    assert_eq!(other.common, unborn.common);
    assert_eq!(head::git_dir(&copy).unwrap(), other.private);
    assert_eq!(head::git_common_dir(&copy).unwrap(), other.common);
    assert!(matches!(
        head::read_head(&other.private),
        Some(head::Head::Detached(_))
    ));
    assert_eq!(layout::discover(&dir).unwrap(), unborn);
}

#[test]
fn a_bare_repository_is_not_a_checkout() {
    let tmp = tempfile::tempdir().unwrap();
    let parent = tmp.path().canonicalize().unwrap();
    let bare = parent.join("bare.git");
    git(&parent, &["init", "-q", "-b", "main", "seed"]);
    git(
        &parent.join("seed"),
        &["commit", "-q", "--allow-empty", "-m", "root"],
    );
    git(&parent, &["clone", "-q", "--bare", "seed", "bare.git"]);
    assert!(layout::discover(&bare).is_err());
    assert!(matches!(read_facts(&bare), Err(FactsError::Git(_))));
    git(&bare, &["worktree", "add", "-q", "-b", "topic", "topic"]);
    let topic = bare.join("topic");
    let sub = topic.join("src");
    fs::create_dir(&sub).unwrap();
    let linked = layout::discover(&sub).unwrap();
    assert_eq!(linked.root, topic);
    assert_eq!(linked.common, bare);
    assert_ne!(linked.private, linked.common);
    let facts = read_facts(&sub).unwrap().unwrap();
    assert_eq!(facts.kind, Kind::Linked);
    assert_eq!(facts.registrations.len(), 2);
    assert!(facts.registrations[0].bare);
    assert_eq!(facts.registrations[0].private, bare);
    assert!(repo::is_worktree_root(&topic));
    assert_eq!(
        repo::current_branch(&topic).unwrap().as_deref(),
        Some("topic")
    );
}

#[test]
fn only_an_available_directory_without_git_evidence_is_plain() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().canonicalize().unwrap();
    let plain = dir.join("plain");
    fs::create_dir(&plain).unwrap();
    assert_eq!(read_facts(&plain).unwrap(), None);
    assert!(matches!(
        read_facts(&dir.join("missing")),
        Err(FactsError::DirectoryUnavailable)
    ));

    // Git skips this incomplete gitdir, even when it discovers a valid parent.
    fs::create_dir(plain.join(".git")).unwrap();
    assert!(matches!(read_facts(&plain), Err(FactsError::Git(_))));
    git(&dir, &["init", "-q", "-b", "main"]);
    assert_eq!(layout::discover(&plain).unwrap().root, dir);
    assert!(matches!(read_facts(&plain), Err(FactsError::Incomplete(_))));
}

#[test]
fn facts_require_both_worktree_pointers_after_an_external_move() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().canonicalize().unwrap();
    let main = dir.join("main");
    let linked = dir.join("linked");
    git(&dir, &["init", "-q", "-b", "main", "main"]);
    git(&main, &["commit", "-q", "--allow-empty", "-m", "root"]);
    git(
        &main,
        &["worktree", "add", "-q", "-b", "topic", "../linked"],
    );
    let alias = dir.join("link");
    std::os::unix::fs::symlink(&linked, &alias).unwrap();
    let facts = read_facts(&alias).unwrap().unwrap();
    assert_eq!(facts.selected, linked);
    assert_eq!(facts.kind, Kind::Linked);
    assert_eq!(facts.layout.common, main.join(".git"));
    assert_eq!(facts.registrations[1].path, linked);
    assert_eq!(facts.registrations[1].private, facts.layout.private);
    assert_eq!(facts.registrations[1].branch.as_deref(), Some("topic"));
    assert_eq!(
        facts.registrations[1].head,
        repo::head_commit(&linked).unwrap()
    );

    let moved_main = dir.join("moved-main");
    fs::rename(&main, &moved_main).unwrap();
    assert!(matches!(
        read_facts(&moved_main),
        Err(FactsError::Incomplete(_))
    ));
    git(&moved_main, &["worktree", "repair"]);
    assert_eq!(
        read_facts(&moved_main).unwrap().unwrap().registrations[1].path,
        linked
    );

    let moved_linked = dir.join("moved-linked");
    fs::rename(&linked, &moved_linked).unwrap();
    assert!(layout::discover(&moved_linked).is_ok());
    assert!(matches!(
        read_facts(&moved_linked),
        Err(FactsError::Incomplete(_))
    ));
    git(&moved_main, &["worktree", "repair", "../moved-linked"]);
    let repaired = read_facts(&moved_linked).unwrap().unwrap();
    assert_eq!(repaired.layout.common, moved_main.join(".git"));
    assert_eq!(repaired.registrations[1].path, moved_linked);

    // The session's directory was renamed and its registration disappeared.
    // Only the checkout's gitfile still points into the moved repository.
    let drivers = moved_linked.join("drivers");
    let start = drivers.join("tcp");
    fs::create_dir_all(&start).unwrap();
    fs::rename(&start, drivers.join("tcp-old")).unwrap();
    fs::rename(&repaired.layout.private, dir.join("held-admin")).unwrap();
    assert_eq!(
        worktree_link(&start),
        Some((moved_linked.as_path(), repaired.layout.common))
    );

    git(&drivers, &["init", "-q", "-b", "nested"]);
    assert_eq!(worktree_link(&start), None);
}

#[test]
fn facts_reject_an_admin_record_omitted_from_gits_listing() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().canonicalize().unwrap();
    git(&dir, &["init", "-q", "-b", "main"]);
    git(&dir, &["commit", "-q", "--allow-empty", "-m", "root"]);
    git(&dir, &["worktree", "add", "-q", "--detach", "linked"]);
    let linked = dir.join("linked");
    let private = layout::discover(&linked).unwrap().private;
    let pointer = fs::read(linked.join(".git")).unwrap();
    let admin_head = fs::read(private.join("HEAD")).unwrap();
    fs::rename(private.join("gitdir"), private.join("held-gitdir")).unwrap();
    assert_eq!(worktree::list(&dir).unwrap().len(), 1);

    assert!(matches!(read_facts(&dir), Err(FactsError::Incomplete(_))));
    assert_eq!(fs::read(linked.join(".git")).unwrap(), pointer);
    assert_eq!(fs::read(private.join("HEAD")).unwrap(), admin_head);
    assert!(private.join("held-gitdir").is_file());
    assert!(!private.join("gitdir").exists());
}

#[cfg(unix)]
#[test]
fn aliases_and_unusual_path_bytes_keep_the_same_identity() {
    use std::os::unix::{ffi::OsStrExt, fs::symlink};
    let tmp = tempfile::tempdir().unwrap();
    let parent = tmp.path().canonicalize().unwrap();
    // APFS requires valid UTF-8. Linux also exercises non-UTF-8 paths.
    let name: &[u8] = if cfg!(target_os = "linux") {
        b"raw-\xff\ncheckout "
    } else {
        "пример\ncheckout ".as_bytes()
    };
    let dir = parent.join(std::ffi::OsStr::from_bytes(name));
    fs::create_dir(&dir).unwrap();
    git(&dir, &["init", "-q", "-b", "main"]);
    let alias = parent.join("alias");
    symlink(&dir, &alias).unwrap();
    let through_alias = layout::discover(&alias).unwrap();
    assert_eq!(through_alias.root, dir);
    assert_eq!(through_alias.private, dir.join(".git"));
    assert_eq!(head::git_dir(&alias).unwrap(), through_alias.private);
    assert!(repo::is_worktree_root(&alias));
}

#[cfg(unix)]
#[test]
fn replacing_a_folder_at_the_same_path_invalidates_a_read() {
    use keepdeck_git::checkout::Checkout;
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().canonicalize().unwrap();
    git(&dir, &["init", "-q", "-b", "main"]);
    let sub = dir.join("search");
    fs::create_dir(&sub).unwrap();
    let root = Checkout::open(&dir).unwrap();
    let held = Checkout::open(&sub).unwrap();
    assert_eq!(held.selected(), sub);
    assert_eq!(held.layout(), root.layout());
    fs::rename(&sub, dir.join("old")).unwrap();
    fs::create_dir(&sub).unwrap();
    assert!(held.verify().is_err());
    root.verify().unwrap();
    fs::rename(dir.join(".git"), dir.join("former.git")).unwrap();
    git(&dir, &["init", "-q", "-b", "main"]);
    assert_eq!(&layout::discover(&dir).unwrap(), root.layout());
    assert!(root.verify().is_err());
}

#[cfg(unix)]
#[test]
fn switching_a_symlink_or_nesting_another_repository_revokes_the_checkout() {
    use keepdeck_git::checkout::Checkout;
    use std::os::unix::fs::symlink;
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().canonicalize().unwrap();
    git(&dir, &["init", "-q", "-b", "main"]);
    let sub = dir.join("search");
    let link = dir.join("current");
    fs::create_dir(&sub).unwrap();
    symlink(&sub, &link).unwrap();
    let held = Checkout::open(&link).unwrap();
    assert_eq!(held.selected(), sub);
    fs::remove_file(&link).unwrap();
    symlink(&dir, &link).unwrap();
    assert!(held.verify().is_err());
    let nested = Checkout::open(&sub).unwrap();
    git(&sub, &["init", "-q", "-b", "topic"]);
    assert!(nested.verify().is_err());
}

#[cfg(unix)]
#[test]
fn a_linked_checkout_tracks_its_private_directory_and_shared_repository() {
    use keepdeck_git::checkout::Checkout;
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().canonicalize().unwrap();
    git(&dir, &["init", "-q", "-b", "main"]);
    git(&dir, &["commit", "-q", "--allow-empty", "-m", "root"]);
    git(&dir, &["worktree", "add", "-q", "--detach", "copy"]);
    git(&dir, &["worktree", "add", "-q", "--detach", "other"]);
    let copy = dir.join("copy");
    let held = Checkout::open(&copy).unwrap();
    let other = Checkout::open(&dir.join("other")).unwrap();
    assert_eq!(held.layout().common, other.layout().common);
    assert_ne!(held.layout().private, other.layout().private);
    fs::copy(dir.join("other/.git"), copy.join(".git")).unwrap();
    assert!(held.verify().is_err());
    other.verify().unwrap();
    fs::rename(dir.join(".git"), dir.join("former.git")).unwrap();
    assert!(other.verify().is_err());
}

#[test]
fn the_callers_environment_cannot_redirect_checkout_or_index() {
    const CHILD: &str = "KEEPDECK_TEST_GIT_SELECTED";
    if let Some(selected) = std::env::var_os(CHILD) {
        let path = Path::new(&selected);
        assert_eq!(layout::discover(path).unwrap().root, path);
        let status = keepdeck_git::status::status(path).unwrap();
        assert_eq!(status.branch.as_deref(), Some(b"selected".as_slice()));
        assert_eq!(status.entries.len(), 1);
        assert_eq!(status.entries[0].staged, 'A');
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().canonicalize().unwrap();
    let selected = dir.join("selected");
    git(&dir, &["init", "-q", "-b", "selected", "selected"]);
    fs::write(selected.join("new"), "staged").unwrap();
    git(&selected, &["add", "new"]);
    git(&dir, &["init", "-q", "-b", "other", "other"]);
    let other = dir.join("other");
    let result = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "the_callers_environment_cannot_redirect_checkout_or_index",
        ])
        .env(CHILD, selected)
        .env("GIT_DIR", other.join(".git"))
        .env("GIT_WORK_TREE", &other)
        .env("GIT_INDEX_FILE", other.join(".git/index"))
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stdout)
    );
}
