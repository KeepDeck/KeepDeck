#![cfg(unix)]
mod support;
#[path = "operation_remote/upstream.rs"]
mod upstream;

use keepdeck_git::checkout::Checkout;
use keepdeck_git::operation::{
    control::Outcome,
    remote::{list, preview, run, Action, Error, Plan},
};
use keepdeck_git::snapshot;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use support::git;

const FETCH: &str = "https://example.invalid/team/project.git";
const PUSH: &str = "git@example.invalid:fork/project.git";
const NEW: &str = "ssh://git@example.invalid:22/other/project.git";

fn init(root: &Path) -> Checkout {
    git(root, &["init", "-qb", "main"], b"");
    let tree = support::tree(root, &[]);
    let commit = git(root, &["commit-tree", &tree, "-m", "root"], b"");
    git(root, &["update-ref", "HEAD", &commit], b"");
    Checkout::open(root).unwrap()
}

#[test]
fn approved_address_depends_on_direction_and_cannot_follow_a_rewrite() {
    use keepdeck_git::operation::remote::connection::{
        Access, Contact, Direction, Error as ContactError,
    };
    use std::sync::atomic::AtomicBool;
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let checkout = init(dir);
    git(dir, &["remote", "add", "origin", FETCH], b"");
    let inspect =
        |direction| Contact::plan(&checkout, "origin", direction, Access::Anonymous).unwrap();
    let fetch = inspect(Direction::Fetch);
    assert_eq!(fetch.address(), FETCH);
    assert_ne!(fetch.evidence(), inspect(Direction::Push).evidence());
    git(
        dir,
        &[
            "remote",
            "set-url",
            "--push",
            "origin",
            "https://example.invalid/fork.git",
        ],
        b"",
    );
    let push = inspect(Direction::Push);
    assert_eq!(push.address(), "https://example.invalid/fork.git");
    assert_eq!(fetch.evidence(), inspect(Direction::Fetch).evidence());
    git(dir, &["remote", "set-url", "--push", "origin", FETCH], b"");
    // All refusals happen before a connection is opened.
    assert_eq!(
        push.inspect(&checkout, &AtomicBool::new(false)),
        Err(ContactError::Changed)
    );
    git(
        dir,
        &[
            "config",
            "url.https://elsewhere.invalid/.insteadOf",
            "https://example.invalid/",
        ],
        b"",
    );
    assert_eq!(
        fetch.inspect(&checkout, &AtomicBool::new(false)),
        Err(ContactError::Unsupported)
    );
}

fn version(checkout: &Checkout) -> String {
    snapshot::read_for_index(checkout).unwrap().version
}

fn apply(checkout: &Checkout, action: &Action) -> Plan {
    let v = version(checkout);
    let plan = preview(checkout, &v, action).unwrap();
    assert_eq!(
        run(checkout, &v, action, &plan.evidence()),
        Ok(Outcome::Completed)
    );
    plan
}

fn add() -> Action {
    Action::Add {
        name: "origin".into(),
        url: FETCH.into(),
        push: Some(PUSH.into()),
    }
}

fn change(url: &str, push: Option<&str>) -> Action {
    Action::SetUrl {
        name: "origin".into(),
        url: url.into(),
        push: push.map(str::to_owned),
    }
}

fn track(root: &Path) {
    git(root, &["remote", "add", "origin", FETCH], b"");
    git(
        root,
        &["update-ref", "refs/remotes/origin/main", "HEAD"],
        b"",
    );
    git(
        root,
        &[
            "symbolic-ref",
            "refs/remotes/origin/HEAD",
            "refs/remotes/origin/main",
        ],
        b"",
    );
    for (key, value) in [
        ("branch.main.remote", "origin"),
        ("branch.main.merge", "refs/heads/main"),
        ("branch.main.pushRemote", "origin"),
        ("remote.pushDefault", "origin"),
    ] {
        git(root, &["config", key, value], b"");
    }
}

#[test]
fn an_unfetched_remote_has_two_destinations_and_a_separate_config_version() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let c = init(root);
    assert!(list(&c).unwrap().is_empty());
    assert_eq!(
        preview(&c, &version(&c), &change(NEW, None)),
        Err(Error::Changed)
    );
    apply(&c, &add());
    let info = list(&c).unwrap().pop().unwrap();
    assert_eq!(info.name, "origin");
    assert_eq!(info.url.as_deref(), Some(FETCH));
    assert_eq!(info.push.as_deref(), Some(PUSH));
    let v = version(&c);
    assert_eq!(preview(&c, &v, &add()), Err(Error::Exists));
    let action = change(NEW, None);
    let plan = preview(&c, &v, &action).unwrap();
    assert_eq!(plan.old_url, info.url);
    assert_eq!(plan.old_push, info.push);
    assert!(plan.refs.is_empty() && plan.branches.is_empty());
    assert!(!format!("{action:?} {plan:?} {info:?}").contains("example.invalid"));
    git(root, &["config", "remote.origin.pushurl", NEW], b"");
    assert_eq!(version(&c), v);
    assert_eq!(run(&c, &v, &action, &plan.evidence()), Err(Error::Changed));
    assert_eq!(git(root, &["remote", "get-url", "origin"], b""), FETCH);
}

#[test]
fn push_only_keeps_tracking_but_new_fetch_retires_it_for_every_checkout() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let c = init(root);
    track(root);
    let worktree = tempfile::tempdir().unwrap();
    git(
        root,
        &[
            "worktree",
            "add",
            "-qb",
            "side",
            worktree.path().to_str().unwrap(),
        ],
        b"",
    );
    let side = Checkout::open(worktree.path()).unwrap();
    git(root, &["config", "branch.main.pushRemote", "fork"], b"");
    let push = apply(&side, &change(FETCH, Some(PUSH)));
    assert!(push.refs.is_empty());
    assert_eq!(push.branches, ["side"]);
    assert_eq!(list(&c).unwrap()[0].push.as_deref(), Some(PUSH));
    assert_eq!(
        git(
            root,
            &["rev-parse", "--symbolic-full-name", "main@{u}"],
            b""
        ),
        "refs/remotes/origin/main"
    );
    let plan = apply(&c, &change(NEW, None));
    assert_eq!(plan.branches, ["main", "side"]);
    assert_eq!(
        plan.refs,
        ["refs/remotes/origin/HEAD", "refs/remotes/origin/main"]
    );
    assert_eq!(list(&side).unwrap()[0].url.as_deref(), Some(NEW));
    assert_eq!(
        git(root, &["remote", "get-url", "--push", "origin"], b""),
        NEW
    );
    assert_eq!(
        git(worktree.path(), &["for-each-ref", "refs/remotes/"], b""),
        ""
    );
    let raw = fs::read_to_string(root.join(".git/config")).unwrap();
    assert!(!raw.contains("pushDefault") && !raw.contains("merge ="));
    assert_eq!(
        git(root, &["config", "branch.main.pushRemote"], b""),
        "fork"
    );
}

#[test]
fn rename_moves_symbolic_head_upstream_and_push_then_remove_leaves_the_name_reusable() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let c = init(root);
    track(root);
    let hook = root.join(".git/hooks/reference-transaction");
    fs::create_dir_all(hook.parent().unwrap()).unwrap();
    fs::write(&hook, "#!/bin/sh\necho ran > .git/ran\n").unwrap();
    fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();
    let plan = apply(
        &c,
        &Action::Rename {
            name: "origin".into(),
            new_name: "group/up".into(),
        },
    );
    assert_eq!(plan.branches, ["main"]);
    assert_eq!(
        git(
            root,
            &["rev-parse", "--symbolic-full-name", "main@{u}"],
            b""
        ),
        "refs/remotes/group/up/main"
    );
    assert_eq!(
        git(root, &["symbolic-ref", "refs/remotes/group/up/HEAD"], b""),
        "refs/remotes/group/up/main"
    );
    for key in [
        "branch.main.remote",
        "branch.main.pushRemote",
        "remote.pushDefault",
    ] {
        assert_eq!(git(root, &["config", key], b""), "group/up");
    }
    let remove = apply(
        &c,
        &Action::Remove {
            name: "group/up".into(),
        },
    );
    assert_eq!(
        remove.refs,
        ["refs/remotes/group/up/HEAD", "refs/remotes/group/up/main"]
    );
    assert!(list(&c).unwrap().is_empty());
    apply(
        &c,
        &Action::Add {
            name: "group/up".into(),
            url: NEW.into(),
            push: None,
        },
    );
    assert_eq!(git(root, &["for-each-ref", "refs/remotes/"], b""), "");
    assert!(!root.join(".git/ran").exists());
    git(root, &["update-ref", "refs/heads/witness", "HEAD"], b"");
    assert!(root.join(".git/ran").exists());
}

#[test]
fn a_new_destination_cannot_inherit_or_overwrite_orphan_tracking_refs() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let c = init(root);
    git(root, &["remote", "add", "old", FETCH], b"");
    let rename = Action::Rename {
        name: "old".into(),
        new_name: "origin".into(),
    };
    let head = "refs/remotes/origin/HEAD";
    let branch = "refs/remotes/origin/main";
    git(root, &["symbolic-ref", head, branch], b"");
    for action in [&rename, &add()] {
        assert_eq!(preview(&c, &version(&c), action), Err(Error::Unsupported));
    }
    git(root, &["update-ref", branch, "HEAD"], b"");
    for action in [&rename, &add()] {
        assert_eq!(preview(&c, &version(&c), action), Err(Error::Exists));
    }
    assert_eq!(list(&c).unwrap()[0].name, "old");
    assert_eq!(git(root, &["symbolic-ref", head], b""), branch);
}

#[test]
fn refused_ref_transaction_keeps_the_old_fetch_destination_and_bindings() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let c = init(root);
    track(root);
    let v = version(&c);
    let action = change(NEW, None);
    let evidence = preview(&c, &v, &action).unwrap().evidence();
    let config_lock = root.join(".git/config.lock");
    fs::write(&config_lock, "someone else").unwrap();
    assert_eq!(run(&c, &v, &action, &evidence), Err(Error::Busy));
    assert_eq!(fs::read_to_string(&config_lock).unwrap(), "someone else");
    fs::remove_file(config_lock).unwrap();
    fs::write(root.join(".git/refs/remotes/origin/main.lock"), "busy").unwrap();
    assert_eq!(run(&c, &v, &action, &evidence), Ok(Outcome::Unknown));
    assert_eq!(list(&c).unwrap()[0].url.as_deref(), Some(FETCH));
    assert_eq!(git(root, &["config", "branch.main.remote"], b""), "origin");
    assert_eq!(
        git(root, &["symbolic-ref", "refs/remotes/origin/HEAD"], b""),
        "refs/remotes/origin/main"
    );
}

#[test]
fn unsafe_urls_and_ambiguous_origins_never_become_a_display_or_write_target() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let c = init(root);
    track(root);
    let v = version(&c);
    for url in [
        "file:///tmp/x",
        "http://host/x",
        "ext::echo",
        "https://name:secret@host/x",
        "https://host/x?q=secret",
        "git@host:x\nbad",
    ] {
        assert_eq!(preview(&c, &v, &change(url, None)), Err(Error::InvalidUrl));
    }
    let action = change(NEW, None);
    for (key, value) in [
        ("remote.origin.url", "https://secret@host/x"),
        ("remote.origin.url", NEW),
        ("remote.origin.mirror", "true"),
        ("remote.origin.fetch", "+refs/*:refs/*"),
        (
            "url.ssh://git@example.invalid/.insteadOf",
            "https://example.invalid/",
        ),
        ("include.path", "override"),
    ] {
        let path = root.join(".git/config");
        let before = fs::read(&path).unwrap();
        fs::write(
            root.join(".git/override"),
            "[remote \"origin\"]\n pushurl = https://host/new\n",
        )
        .unwrap();
        git(root, &["config", "--add", key, value], b"");
        assert_eq!(preview(&c, &v, &action), Err(Error::Unsupported));
        let info = list(&c).unwrap().pop().unwrap();
        assert_eq!(info.name, "origin");
        assert!(info.url.is_none() && info.push.is_none());
        fs::write(path, before).unwrap();
    }
}
