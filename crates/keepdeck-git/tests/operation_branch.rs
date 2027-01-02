#![cfg(unix)]
mod support;

use keepdeck_git::checkout::Checkout;
use keepdeck_git::operation::{
    branch::{preview, run, Action, Error, Plan},
    control::Outcome,
};
use keepdeck_git::snapshot;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use support::git;

const MAIN: &str = "refs/heads/main";
const TOPIC: &str = "refs/heads/topic";

fn init(root: &Path) -> String {
    git(root, &["init", "-qb", "main"], b"");
    commit(root, "first");
    git(root, &["rev-parse", "HEAD"], b"")
}

fn commit(root: &Path, text: &str) {
    fs::write(root.join("file"), text).unwrap();
    git(root, &["add", "file"], b"");
    git(root, &["commit", "-qm", text], b"");
}

fn version(checkout: &Checkout) -> String {
    snapshot::read_for_index(checkout).unwrap().version
}

fn apply(checkout: &Checkout, action: Action, target: &str, reference: Option<&str>) {
    let v = version(checkout);
    let plan = preview(checkout, &v, &action, target, reference).unwrap();
    assert_eq!(
        run(checkout, &v, &action, target, reference, &plan.evidence()),
        Ok(Outcome::Completed),
        "{action:?}"
    );
}

fn create(name: &str) -> Action {
    Action::Create { name: name.into() }
}

fn restore(name: &str) -> Action {
    Action::Restore { name: name.into() }
}

#[test]
fn restore_uses_only_the_selected_log_and_preserves_a_dirty_checkout_after_reset() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let base = init(root);
    git(root, &["branch", "topic"], b"");
    commit(root, "lost");
    let lost = git(root, &["rev-parse", "HEAD"], b"");
    git(root, &["reflog", "expire", "--expire=all", "--all"], b"");
    git(root, &["reset", "--soft", &base], b"");
    fs::write(root.join("file"), "unsaved").unwrap();
    let before = fs::read(root.join(".git/index")).unwrap();
    let checkout = Checkout::open(root).unwrap();
    let v = version(&checkout);
    assert_eq!(
        preview(&checkout, &v, &create("ordinary"), &lost, None),
        Err(Error::Unsupported)
    );
    assert_eq!(
        preview(&checkout, &v, &restore("other"), &lost, Some(TOPIC)),
        Err(Error::Changed)
    );
    assert_eq!(
        preview(&checkout, &v, &restore("topic"), &lost, Some(MAIN)),
        Err(Error::Exists)
    );
    let head_log = fs::read(root.join(".git/logs/HEAD")).unwrap();
    let main_log = fs::read(root.join(".git/logs/refs/heads/main")).unwrap();
    apply(&checkout, restore("found"), &lost, Some(MAIN));
    assert_eq!(fs::read(root.join(".git/logs/HEAD")).unwrap(), head_log);
    assert_eq!(fs::read(root.join(".git/logs/refs/heads/main")).unwrap(), main_log);
    assert_eq!(git(root, &["rev-parse", "found"], b""), lost);
    assert_eq!(git(root, &["symbolic-ref", "HEAD"], b""), MAIN);
    assert_eq!(git(root, &["rev-parse", "HEAD"], b""), base);
    assert_eq!(fs::read(root.join(".git/index")).unwrap(), before);
    assert_eq!(fs::read(root.join("file")).unwrap(), b"unsaved");
}

#[test]
fn restore_a_detached_tip_after_renaming_the_checked_out_branch() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let base = init(root);
    git(root, &["branch", "-m", "--", "main", "topic"], b"");
    git(root, &["switch", "--detach"], b"");
    git(root, &["commit", "--allow-empty", "-m", "lost"], b"");
    let lost = git(root, &["rev-parse", "HEAD"], b"");
    git(root, &["reset", "--soft", "HEAD^"], b"");
    let log = fs::read(root.join(".git/logs/HEAD")).unwrap();
    let checkout = Checkout::open(root).unwrap();
    let flag = std::sync::atomic::AtomicBool::new(false);
    let page = keepdeck_git::reflog::read(&checkout, None, &flag).unwrap();
    let reset = &page.entries[0];
    assert_eq!(reset.previous.as_ref(), Some(&lost));
    assert!(reset.previous_available);
    apply(&checkout, restore("rescued"), &lost, None);
    assert_eq!(git(root, &["rev-parse", "rescued"], b""), lost);
    assert_eq!(git(root, &["rev-parse", "HEAD"], b""), base);
    assert_eq!(fs::read(root.join(".git/logs/HEAD")).unwrap(), log);
}

#[test]
fn expiry_of_the_private_log_invalidates_approval_even_if_the_branch_log_survives() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let base = init(root);
    commit(root, "lost");
    let lost = git(root, &["rev-parse", "HEAD"], b"");
    git(root, &["reset", "--soft", &base], b"");
    let checkout = Checkout::open(root).unwrap();
    let v = version(&checkout);
    let action = restore("found");
    let plan = preview(&checkout, &v, &action, &lost, None).unwrap();
    git(root, &["reflog", "expire", "--expire=all", "HEAD"], b"");
    assert_eq!(version(&checkout), v);
    assert_eq!(
        run(&checkout, &v, &action, &lost, None, &plan.evidence()),
        Err(Error::Changed)
    );
    assert!(preview(&checkout, &v, &action, &lost, Some(MAIN)).is_ok());
    fs::remove_file(root.join(".git/objects").join(&lost[..2]).join(&lost[2..])).unwrap();
    assert_eq!(
        preview(&checkout, &v, &action, &lost, Some(MAIN)),
        Err(Error::Changed)
    );
    assert_eq!(git(root, &["branch", "--list", "found"], b""), "");
}

#[test]
fn an_unborn_head_stays_unborn_until_switch_and_uses_the_repository_object_width() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    git(
        root,
        &["init", "-qb", "main", "--object-format=sha256"],
        b"",
    );
    commit(root, "first");
    let tip = git(root, &["rev-parse", "HEAD"], b"");
    git(root, &["switch", "--orphan", "empty"], b"");
    let checkout = Checkout::open(root).unwrap();
    assert_eq!(
        preview(&checkout, &version(&checkout), &create("empty"), &tip, None),
        Err(Error::Exists)
    );
    let head_log = fs::read(root.join(".git/logs/HEAD")).unwrap();
    apply(&checkout, restore("from-head"), &tip, None);
    assert_eq!(fs::read(root.join(".git/logs/HEAD")).unwrap(), head_log);
    assert!(!root.join(".git/HEAD.lock").exists());
    assert_eq!(git(root, &["branch", "--list", "empty"], b""), "");
    assert_eq!(git(root, &["rev-parse", "from-head"], b""), tip);
    apply(&checkout, create("topic"), &tip, Some(MAIN));
    assert_eq!(
        git(root, &["symbolic-ref", "HEAD"], b""),
        "refs/heads/empty"
    );
    apply(&checkout, Action::Switch, &tip, Some(TOPIC));
    assert_eq!(git(root, &["rev-parse", "HEAD"], b""), tip);
}

#[test]
fn unborn_restore_distinguishes_a_held_head_lock_from_an_unusable_path() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let tip = init(root);
    git(root, &["switch", "--orphan", "empty"], b"");
    let checkout = Checkout::open(root).unwrap();
    let v = version(&checkout);
    let action = restore("found");
    let plan = preview(&checkout, &v, &action, &tip, None).unwrap();
    let restore = || run(&checkout, &v, &action, &tip, None, &plan.evidence());
    let private = &checkout.layout().private;
    let log = fs::read(private.join("logs/HEAD")).unwrap();
    let lock = private.join("HEAD.lock");
    fs::write(&lock, "another writer").unwrap();
    assert_eq!(restore(), Err(Error::Busy));
    assert_eq!(fs::read(&lock).unwrap(), b"another writer");
    fs::remove_file(&lock).unwrap();

    fs::create_dir(&lock).unwrap();
    assert_eq!(restore(), Err(Error::Unavailable));
    fs::remove_dir(&lock).unwrap();

    // Git can also refuse prepare after the HEAD.lock check. Its reply
    // does not distinguish an occupied referent from a changed HEAD.
    let referent = checkout.layout().common.join("refs/heads/empty.lock");
    fs::write(&referent, "other branch writer").unwrap();
    assert_eq!(restore(), Err(Error::Changed));
    assert_eq!(fs::read(&referent).unwrap(), b"other branch writer");
    assert!(!lock.exists());
    assert_eq!(fs::read(private.join("logs/HEAD")).unwrap(), log);
    assert_eq!(git(root, &["branch", "--list", "found"], b""), "");
}

#[test]
fn an_unborn_linked_head_restores_to_shared_refs_without_changing_either_log() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let tip = init(root);
    let other = tempfile::tempdir().unwrap();
    let linked = other.path().canonicalize().unwrap().join("linked");
    git(
        root,
        &["worktree", "add", "--detach", linked.to_str().unwrap()],
        b"",
    );
    git(&linked, &["switch", "--orphan", "empty"], b"");
    let checkout = Checkout::open(&linked).unwrap();
    let layout = checkout.layout();
    assert!(layout.private.join("commondir").is_file());
    let logs = || {
        [
            fs::read(layout.private.join("logs/HEAD")).unwrap(),
            fs::read(layout.common.join("logs/HEAD")).unwrap(),
        ]
    };
    let before = logs();
    apply(&checkout, restore("from-linked"), &tip, None);
    assert_eq!(logs(), before);
    assert_eq!(git(root, &["rev-parse", "refs/heads/from-linked"], b""), tip);
    assert_eq!(
        git(&linked, &["symbolic-ref", "HEAD"], b""),
        "refs/heads/empty"
    );
    assert!(!layout.private.join("HEAD.lock").exists());
    assert!(!layout.common.join("refs/heads/empty.lock").exists());
    assert!(!layout.private.join("refs/heads/from-linked").exists());
}

#[test]
fn a_packed_branch_reserves_each_equivalent_component() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let tip = init(root);
    git(root, &["branch", "topic/café/first"], b"");
    git(root, &["pack-refs", "--all", "--prune"], b"");
    let checkout = Checkout::open(root).unwrap();
    let v = version(&checkout);
    for name in ["Topic/second", "topic/CAFE\u{301}/second", "topic/cafe\u{301}"] {
        assert_eq!(preview(&checkout, &v, &create(name), &tip, Some(MAIN)), Err(Error::Exists));
    }
    apply(&checkout, create("topic/café/second"), &tip, Some(MAIN));
    assert_eq!(git(root, &["rev-parse", "refs/heads/topic/café/second"], b""), tip);
}

#[test]
fn create_from_a_tag_or_ancestor_then_switch_rename_detach_and_delete() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let first = init(root);
    git(root, &["tag", "-am", "base", "base"], b"");
    commit(root, "second");
    let second = git(root, &["rev-parse", "HEAD"], b"");
    let checkout = Checkout::open(root).unwrap();
    apply(&checkout, create("topic"), &first, Some("refs/tags/base"));
    assert_eq!(git(root, &["rev-parse", TOPIC], b""), first);
    assert_eq!(git(root, &["symbolic-ref", "HEAD"], b""), MAIN);
    apply(&checkout, create("old"), &first, None);
    git(
        root,
        &["config", "branch.topic.description", "keep me"],
        b"",
    );
    apply(&checkout, Action::Switch, &first, Some(TOPIC));
    assert_eq!(fs::read_to_string(root.join("file")).unwrap(), "first");
    apply(
        &checkout,
        Action::Rename {
            name: "nested/renamed".into(),
        },
        &first,
        Some(TOPIC),
    );
    let renamed = "refs/heads/nested/renamed";
    assert_eq!(git(root, &["symbolic-ref", "HEAD"], b""), renamed);
    assert_eq!(
        git(root, &["config", "branch.nested/renamed.description"], b""),
        "keep me"
    );
    assert!(!git(root, &["reflog", "show", renamed], b"").is_empty());
    assert_eq!(
        preview(
            &checkout,
            &version(&checkout),
            &Action::Delete,
            &first,
            Some(renamed)
        ),
        Err(Error::Active)
    );
    assert_eq!(
        preview(
            &checkout,
            &version(&checkout),
            &Action::Delete,
            &second,
            Some(MAIN)
        ),
        Err(Error::Unmerged)
    );
    apply(&checkout, Action::Detach, &second, Some(MAIN));
    assert!(snapshot::read_for_index(&checkout).unwrap().status.detached);
    apply(&checkout, Action::Delete, &first, Some(renamed));
    assert_eq!(git(root, &["branch", "--list", "nested/*"], b""), "");
    apply(&checkout, Action::Switch, &second, Some(MAIN));
    assert_eq!(git(root, &["symbolic-ref", "HEAD"], b""), MAIN);
}

#[test]
fn invalid_names_hidden_objects_moved_refs_and_replaced_checkouts_are_rejected() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("repo");
    fs::create_dir(&root).unwrap();
    let first = init(&root);
    let hidden = git(
        &root,
        &["commit-tree", "HEAD^{tree}", "-m", "unreachable"],
        b"",
    );
    git(&root, &["branch", "topic"], b"");
    commit(&root, "second");
    let checkout = Checkout::open(&root).unwrap();
    let v = version(&checkout);
    let check = |action: Action, target: &str, reference: Option<&str>| -> Result<Plan, Error> {
        preview(&checkout, &v, &action, target, reference)
    };
    for name in ["-D", "a..b", "HEAD", "@{-1}", "a\nb", "path/.x", "bad.lock"] {
        assert_eq!(
            check(create(name), &first, None),
            Err(Error::InvalidName),
            "{name}"
        );
    }
    git(
        &root,
        &["symbolic-ref", "refs/heads/ghost", "refs/heads/missing"],
        b"",
    );
    for name in ["topic", "topic/sub", "MAIN", "ghost"] {
        assert_eq!(
            check(create(name), &first, None),
            Err(Error::Exists),
            "{name}"
        );
    }
    assert_eq!(check(create("new"), &hidden, None), Err(Error::Unsupported));
    assert_eq!(
        check(create("new"), &first, Some(MAIN)),
        Err(Error::Changed)
    );
    let action = Action::Rename { name: "new".into() };
    let plan = check(action.clone(), &first, Some(TOPIC)).unwrap();
    let run_rename = || {
        run(
            &checkout,
            &v,
            &action,
            &first,
            Some(TOPIC),
            &plan.evidence(),
        )
    };
    git(
        &root,
        &["config", "branch.topic.description", "changed"],
        b"",
    );
    assert_eq!(run_rename(), Err(Error::Changed));
    git(&root, &["update-ref", TOPIC, "HEAD"], b"");
    assert_eq!(run_rename(), Err(Error::Changed));
    assert_eq!(git(&root, &["branch", "--list", "new"], b""), "");
    fs::rename(&root, tmp.path().join("old")).unwrap();
    fs::create_dir(&root).unwrap();
    init(&root);
    assert_eq!(run_rename(), Err(Error::Changed));
}

#[test]
fn cleanup_compares_the_observed_branch_tip_and_keeps_reused_or_attached_names() {
    use keepdeck_git::{operation::branch::delete_observed, provenance::observation};

    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let old = init(root);
    git(root, &["branch", "topic"], b"");
    let checkout = Checkout::open(root).unwrap();
    let first = observation(&checkout, "topic", &old).unwrap();
    commit(root, "later");
    git(root, &["branch", "-f", "topic", "HEAD"], b"");
    let tip = git(root, &["rev-parse", TOPIC], b"");
    assert!(!delete_observed(&checkout, "topic", &first).unwrap());
    assert_eq!(git(root, &["rev-parse", TOPIC], b""), tip);
    let main = observation(&checkout, "main", &tip).unwrap();
    assert_eq!(delete_observed(&checkout, "main", &main), Err(Error::Active));
    let direct = observation(&checkout, "topic", &tip).unwrap();
    git(root, &["symbolic-ref", TOPIC, MAIN], b"");
    assert_eq!(delete_observed(&checkout, "topic", &direct), Err(Error::Unsupported));
    assert_eq!(git(root, &["symbolic-ref", TOPIC], b""), MAIN);
    git(root, &["symbolic-ref", "--delete", TOPIC], b"");
    git(root, &["branch", "topic"], b"");
    let same_tip = observation(&checkout, "topic", &tip).unwrap();
    drop(checkout);
    git(root, &["branch", "-D", "topic"], b"");
    git(root, &["branch", "topic"], b"");
    let checkout = Checkout::open(root).unwrap();
    assert!(!delete_observed(&checkout, "topic", &same_tip).unwrap());
    assert_eq!(git(root, &["rev-parse", TOPIC], b""), tip);
    // Replace just the common directory while keeping the log inode.
    let other_repo = observation(&checkout, "topic", &tip).unwrap();
    drop(checkout);
    let common = root.join(".git");
    let previous = root.join("previous");
    fs::rename(&common, &previous).unwrap();
    fs::create_dir(&common).unwrap();
    for entry in fs::read_dir(&previous).unwrap() {
        let entry = entry.unwrap();
        fs::rename(entry.path(), common.join(entry.file_name())).unwrap();
    }
    let checkout = Checkout::open(root).unwrap();
    assert!(!delete_observed(&checkout, "topic", &other_repo).unwrap());
    let current = observation(&checkout, "topic", &tip).unwrap();
    let holder = tempfile::tempdir().unwrap();
    let linked = holder.path().join("linked");
    let linked = linked.to_str().unwrap();
    git(root, &["worktree", "add", "-q", linked, "topic"], b"");
    assert!(matches!(
        delete_observed(&checkout, "topic", &current),
        Err(Error::Occupied(_))
    ));
    git(root, &["worktree", "remove", linked], b"");
    // A rebase that does not say which branch it holds.
    let rebase = root.join(".git/rebase-merge");
    fs::create_dir(&rebase).unwrap();
    assert_eq!(delete_observed(&checkout, "topic", &current), Err(Error::Busy));
    fs::remove_dir(&rebase).unwrap();
    assert_eq!(git(root, &["rev-parse", TOPIC], b""), tip);
    git(root, &["config", "branch.topic.description", "retain"], b"");
    assert!(!delete_observed(&checkout, "topic", &current).unwrap());
    git(root, &["config", "--remove-section", "branch.topic"], b"");
    assert!(delete_observed(&checkout, "topic", &current).unwrap());
    assert!(!delete_observed(&checkout, "topic", &current).unwrap());
}

fn assert_occupied(checkout: &Checkout, path: &Path, error: Error) {
    let Error::Occupied(Some(owner)) = error else {
        panic!("expected a unique occupied worktree, got {error:?}");
    };
    let rows = keepdeck_git::operation::worktree::list(checkout).unwrap();
    let row = rows.iter().find(|r| r.path == path).unwrap();
    assert_eq!(owner.worktree_id(checkout).as_ref(), Some(&row.id));
}

#[test]
fn rename_identifies_only_a_unique_worktree_across_case_and_prefix_conflicts() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let tip = init(root);
    let checkout = Checkout::open(root).unwrap();
    let other = tempfile::tempdir().unwrap();
    let parent = other.path().canonicalize().unwrap();
    let source = parent.join("source");
    let destination = parent.join("destination");
    git(root, &["worktree", "add", "-b", "topic", source.to_str().unwrap()], b"");
    git(root, &["worktree", "add", "--detach", destination.to_str().unwrap()], b"");
    let rename = Action::Rename { name: "new".into() };
    let check = || preview(&checkout, &version(&checkout), &rename, &tip, Some(TOPIC));
    for name in ["NEW", "new/sub"] {
        let error = check().unwrap_err();
        assert_occupied(&checkout, &source, error.clone());
        let Error::Occupied(Some(previous)) = error else { unreachable!() };
        git(&destination, &["switch", "--orphan", name], b"");
        assert!(previous.worktree_id(&checkout).is_none());
        assert_eq!(check(), Err(Error::Occupied(None)));
        git(&source, &["switch", "--detach"], b"");
        assert_occupied(&checkout, &destination, check().unwrap_err());
        git(&source, &["switch", "topic"], b"");
        git(&destination, &["switch", "--detach", "main"], b"");
    }
}

#[test]
fn an_unborn_branch_in_another_checkout_holds_both_sides_of_a_ref_prefix() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let tip = init(root);
    git(root, &["branch", "topic"], b"");
    let other = tempfile::tempdir().unwrap();
    let linked = other.path().canonicalize().unwrap().join("linked");
    git(
        root,
        &["worktree", "add", "--detach", linked.to_str().unwrap()],
        b"",
    );
    git(&linked, &["switch", "--orphan", "release/v1"], b"");
    let checkout = Checkout::open(root).unwrap();
    let v = version(&checkout);
    for name in ["release", "release/v1/fix"] {
        let rename = Action::Rename { name: name.into() };
        for action in [create(name), rename] {
            assert_occupied(
                &checkout,
                &linked,
                preview(&checkout, &v, &action, &tip, Some(TOPIC)).unwrap_err(),
            );
        }
    }
    preview(&checkout, &v, &create("release/v10"), &tip, Some(TOPIC)).unwrap();
}

#[test]
fn a_linked_checkout_holds_its_branch_even_after_preview() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let first = init(root);
    git(root, &["branch", "topic"], b"");
    let checkout = Checkout::open(root).unwrap();
    let v = version(&checkout);
    let plan = preview(&checkout, &v, &Action::Switch, &first, Some(TOPIC)).unwrap();
    let other = tempfile::tempdir().unwrap();
    let linked = other.path().canonicalize().unwrap().join("line\nbreak");
    git(
        root,
        &[
            "worktree",
            "add",
            "-q",
            "--lock",
            linked.to_str().unwrap(),
            "topic",
        ],
        b"",
    );
    assert_occupied(
        &checkout,
        &linked,
        run(&checkout, &v, &Action::Switch, &first, Some(TOPIC), &plan.evidence()).unwrap_err(),
    );
    for action in [Action::Rename { name: "new".into() }, Action::Delete] {
        assert_occupied(
            &checkout,
            &linked,
            preview(&checkout, &v, &action, &first, Some(TOPIC)).unwrap_err(),
        );
    }
    assert_eq!(git(&linked, &["symbolic-ref", "HEAD"], b""), TOPIC);
    git(&linked, &["switch", "-q", "--detach"], b"");
    let admin = Checkout::open(&linked).unwrap().layout().private.clone();
    fs::write(admin.join("BISECT_START"), "topic\n").unwrap();
    assert_occupied(
        &checkout,
        &linked,
        preview(&checkout, &v, &Action::Switch, &first, Some(TOPIC)).unwrap_err(),
    );
}

#[test]
fn detach_cannot_bring_in_a_gitlink_or_interrupt_an_operation() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let first = init(root);
    let tree = support::tree(root, &[("160000 commit", &first, b"nested")]);
    let tip = git(
        root,
        &["commit-tree", &tree, "-p", &first, "-m", "nested"],
        b"",
    );
    git(root, &["update-ref", TOPIC, &tip], b"");
    let checkout = Checkout::open(root).unwrap();
    assert_eq!(
        preview(&checkout, &version(&checkout), &Action::Detach, &tip, None),
        Err(Error::Unsupported)
    );
    fs::write(root.join(".git/MERGE_HEAD"), format!("{tip}\n")).unwrap();
    assert_eq!(
        preview(
            &checkout,
            &version(&checkout),
            &Action::Detach,
            &first,
            None
        ),
        Err(Error::Busy)
    );
    assert_eq!(git(root, &["symbolic-ref", "HEAD"], b""), MAIN);
}

#[test]
fn switch_refuses_dirty_hidden_and_ignored_edits_and_never_invokes_drivers() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    init(root);
    git(root, &["switch", "-qc", "topic"], b"");
    fs::write(root.join("secret"), "tracked").unwrap();
    git(root, &["add", "-f", "secret"], b"");
    commit(root, "second");
    let target = git(root, &["rev-parse", "HEAD"], b"");
    git(root, &["switch", "-q", "main"], b"");
    let checkout = Checkout::open(root).unwrap();
    let check = || {
        preview(
            &checkout,
            &version(&checkout),
            &Action::Switch,
            &target,
            Some(TOPIC),
        )
    };
    let clean = version(&checkout);
    let plan = check().unwrap();
    fs::create_dir_all(root.join(".git/info")).unwrap();
    fs::write(root.join(".git/info/exclude"), "secret\n").unwrap();
    fs::write(root.join("secret"), "ignored").unwrap();
    assert_eq!(
        run(
            &checkout,
            &clean,
            &Action::Switch,
            &target,
            Some(TOPIC),
            &plan.evidence()
        ),
        Err(Error::Dirty)
    );
    assert_eq!(fs::read_to_string(root.join("secret")).unwrap(), "ignored");
    fs::remove_file(root.join("secret")).unwrap();
    fs::write(root.join("file"), "local change").unwrap();
    assert_eq!(check(), Err(Error::Dirty));
    git(root, &["update-index", "--assume-unchanged", "file"], b"");
    assert_eq!(check(), Err(Error::Unsupported));
    git(
        root,
        &["update-index", "--no-assume-unchanged", "file"],
        b"",
    );
    git(root, &["add", "file"], b"");
    assert_eq!(check(), Err(Error::Dirty));
    git(
        root,
        &["restore", "--source=HEAD", "--staged", "--worktree", "file"],
        b"",
    );
    let before = version(&checkout);
    let pending = check().unwrap();
    let hook = root.join(".git/hooks/post-checkout");
    fs::create_dir_all(hook.parent().unwrap()).unwrap();
    fs::write(&hook, "#!/bin/sh\necho ran > .git/ran\n").unwrap();
    fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();
    git(
        root,
        &["config", "filter.probe.smudge", "echo ran > .git/ran; cat"],
        b"",
    );
    fs::write(root.join(".git/info/attributes"), "file filter=probe\n").unwrap();
    assert_eq!(check(), Err(Error::ExternalFilter));
    assert_eq!(
        run(
            &checkout,
            &before,
            &Action::Switch,
            &target,
            Some(TOPIC),
            &pending.evidence()
        ),
        Err(Error::ExternalFilter)
    );
    assert_eq!(git(root, &["symbolic-ref", "HEAD"], b""), MAIN);
    git(root, &["config", "--unset", "filter.probe.smudge"], b"");
    apply(&checkout, Action::Switch, &target, Some(TOPIC));
    assert!(!root.join(".git/ran").exists());
    git(root, &["switch", "-q", "main"], b"");
    assert!(root.join(".git/ran").exists());
}
