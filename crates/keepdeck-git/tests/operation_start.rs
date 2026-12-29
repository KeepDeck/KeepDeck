#![cfg(unix)]

use keepdeck_git::checkout::Checkout;
use keepdeck_git::operation::{
    control::{self, Action, Error, Outcome},
    plan::{self, Kind, Plan, Relation},
    start,
};
use keepdeck_git::snapshot;
use std::fs;
use std::path::Path;
use std::process::Command;
use tempfile::TempDir;

fn git(root: &Path, args: &[&str]) -> String {
    let result = Command::new("git")
        .current_dir(root)
        .env_clear()
        .env("PATH", keepdeck_env::augmented_path())
        .env("HOME", root)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_TEMPLATE_DIR", "")
        .env("GIT_EDITOR", ":")
        .args(args)
        .output()
        .unwrap();
    assert!(result.status.success(), "{args:?}: {result:?}");
    String::from_utf8(result.stdout)
        .unwrap()
        .trim_end()
        .to_owned()
}

fn commit(root: &Path, name: &str, content: &str) {
    fs::write(root.join(name), content).unwrap();
    git(root, &["add", "-f", "--", name]);
    git(root, &["commit", "-qm", name]);
}

fn base() -> TempDir {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    git(root, &["init", "-qb", "main"]);
    git(root, &["config", "user.name", "Test"]);
    git(root, &["config", "user.email", "test@example.invalid"]);
    commit(root, ".gitignore", "node_modules/\nsecret\n");
    fs::create_dir(root.join("node_modules")).unwrap();
    fs::write(root.join("node_modules/ignored"), "untouched").unwrap();
    commit(root, "one", "base\n");
    commit(root, "two", "base\n");
    git(root, &["checkout", "-qb", "topic"]);
    tmp
}

fn version(checkout: &Checkout) -> String {
    snapshot::read_for_index(checkout).unwrap().version
}

fn preview(checkout: &Checkout, kind: Kind, branch: &str) -> (String, Plan) {
    let version = version(checkout);
    let target = git(checkout.selected(), &["rev-parse", branch]);
    let plan = plan::preview(checkout, &version, kind, &target, Some(branch)).unwrap();
    (version, plan)
}

const TOPIC: &str = "refs/heads/topic";
const MAIN: &str = "refs/heads/main";

#[test]
fn pull_cannot_fast_forward_past_a_new_signature_requirement() {
    let tmp = base();
    let root = tmp.path();
    commit(root, "one", "incoming\n");
    let upstream = "refs/remotes/origin/main";
    git(root, &["update-ref", upstream, "HEAD"]);
    git(root, &["checkout", "-q", "main"]);
    let checkout = Checkout::open(root).unwrap();
    let (version, plan) = preview(&checkout, Kind::Merge, upstream);
    let start = || {
        start::run(
            &checkout,
            &version,
            Kind::Merge,
            &plan.target,
            Some(upstream),
            &plan,
        )
    };
    let policy = root.join(".git/policy");
    git(root, &["config", "include.path", "policy"]);
    for value in ["true", "unknown"] {
        fs::write(&policy, format!("[merge]\nverifySignatures = {value}\n")).unwrap();
        assert_eq!(
            plan::preview(
                &checkout,
                &version,
                Kind::Merge,
                &plan.target,
                Some(upstream)
            ),
            Err(Error::Unsupported)
        );
        assert_eq!(start(), Err(Error::Unsupported));
        assert_eq!(git(root, &["rev-parse", "HEAD"]), plan.head);
        assert!(!root.join(".git/ORIG_HEAD").exists());
        assert_eq!(fs::read(root.join("one")).unwrap(), b"base\n");
    }
    fs::write(policy, "[merge]\nverifySignatures = false\n").unwrap();
    assert_eq!(start(), Ok(Outcome::Completed));
    assert_eq!(git(root, &["rev-parse", "HEAD"]), plan.target);
}

#[test]
fn new_operation_hooks_block_approved_integrations_without_running() {
    use std::os::unix::fs::PermissionsExt;
    let tmp = base();
    let root = tmp.path();
    commit(root, "one", "topic\n");
    git(root, &["checkout", "-q", "main"]);
    commit(root, "two", "main\n");
    let checkout = Checkout::open(root).unwrap();
    let hooks = root.join(".git/hooks");
    fs::create_dir_all(&hooks).unwrap();
    for (kind, event) in [
        (Kind::Merge, "pre-merge-commit"),
        (Kind::Merge, "post-merge"),
        (Kind::Rebase, "pre-rebase"),
        (Kind::Rebase, "post-checkout"),
        (Kind::Rebase, "post-rewrite"),
    ] {
        let hook = hooks.join(event);
        fs::write(&hook, "#!/bin/sh\ntouch ran\nexit 1\n").unwrap();
        let (version, plan) = preview(&checkout, kind, TOPIC);
        fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(
            plan::preview(&checkout, &version, kind, &plan.target, None),
            Err(Error::Unsupported),
            "{event}"
        );
        assert_eq!(
            start::run(&checkout, &version, kind, &plan.target, Some(TOPIC), &plan),
            Err(Error::Unsupported),
            "{event}"
        );
        assert!(!root.join("ran").exists());
        assert_eq!(git(root, &["rev-parse", "HEAD"]), plan.head);
        assert!(!root.join(".git/ORIG_HEAD").exists());
        fs::remove_file(hook).unwrap();
    }
}

#[test]
fn current_preserves_the_previous_tip_and_fast_forward_requires_the_same_source() {
    for kind in [Kind::Merge, Kind::Rebase] {
        let tmp = base();
        let root = tmp.path();
        commit(root, "one", "first\n");
        git(root, &["checkout", "-q", "main"]);
        let checkout = Checkout::open(root).unwrap();
        let (old, first) = preview(&checkout, kind, TOPIC);
        git(root, &["branch", "-f", "topic", "main"]);
        assert_eq!(
            start::run(&checkout, &old, kind, &first.target, Some(TOPIC), &first),
            Err(Error::Changed)
        );
        assert_eq!(git(root, &["rev-parse", "HEAD"]), first.head);
        git(root, &["branch", "-f", "topic", &first.target]);
        let (fresh, plan) = preview(&checkout, kind, TOPIC);
        assert_eq!(plan.relation, Relation::FastForward);
        assert_eq!(
            start::run(&checkout, &fresh, kind, &plan.target, Some(TOPIC), &plan),
            Ok(Outcome::Completed)
        );
        assert_eq!(git(root, &["rev-parse", "HEAD"]), plan.target);
        let (current, same) = preview(&checkout, kind, TOPIC);
        assert_eq!(same.relation, Relation::Current);
        assert_eq!(
            start::run(&checkout, &current, kind, &same.target, None, &same),
            Ok(Outcome::Completed)
        );
        assert_eq!(git(root, &["rev-parse", "ORIG_HEAD"]), first.head);
    }
}

#[test]
fn merge_commits_exactly_the_reviewed_parents_and_refuses_branch_options() {
    let tmp = base();
    let root = tmp.path();
    commit(root, "one", "topic\n");
    git(root, &["checkout", "-q", "main"]);
    commit(root, "two", "main\n");
    let checkout = Checkout::open(root).unwrap();
    let (version, plan) = preview(&checkout, Kind::Merge, TOPIC);
    let start = || start::run(&checkout, &version, Kind::Merge, &plan.target, None, &plan);
    git(root, &["config", "branch.main.mergeOptions", "--squash"]);
    assert_eq!(start(), Err(Error::Unsupported));
    git(root, &["config", "--unset", "branch.main.mergeOptions"]);
    assert_eq!(start(), Ok(Outcome::Completed));
    assert_eq!(
        git(root, &["show", "-s", "--format=%P", "HEAD"]),
        format!("{} {}", plan.head, plan.target)
    );
    assert_eq!(git(root, &["rev-parse", "ORIG_HEAD"]), plan.head);
    assert_eq!(
        fs::read(root.join("node_modules/ignored")).unwrap(),
        b"untouched"
    );
}

#[test]
fn stopped_merge_can_be_resolved_and_continued() {
    let tmp = base();
    let root = tmp.path();
    commit(root, "one", "topic\n");
    git(root, &["checkout", "-q", "main"]);
    commit(root, "one", "main\n");
    let checkout = Checkout::open(root).unwrap();
    let (before, plan) = preview(&checkout, Kind::Merge, TOPIC);
    assert_eq!(
        start::run(
            &checkout,
            &before,
            Kind::Merge,
            &plan.target,
            Some(TOPIC),
            &plan
        ),
        Ok(Outcome::Conflict(
            snapshot::read_for_index(&checkout).unwrap().stop
        ))
    );
    let first = snapshot::read_for_index(&checkout).unwrap();
    assert!(first.stop.is_some());
    let _hold = fs::File::open(checkout.layout().private.join("MERGE_HEAD")).unwrap();
    git(root, &["merge", "--abort"]);
    let (fresh, plan) = preview(&checkout, Kind::Merge, TOPIC);
    let next = start::run(
        &checkout,
        &fresh,
        Kind::Merge,
        &plan.target,
        Some(TOPIC),
        &plan,
    );
    let restarted = snapshot::read_for_index(&checkout).unwrap();
    assert_eq!(next, Ok(Outcome::Conflict(restarted.stop)));
    assert_ne!(first.stop, restarted.stop);
    assert_eq!(first.graph_version, restarted.graph_version);
    assert_ne!(first.version, restarted.version);
    assert_eq!(
        control::run(&checkout, &first.version, Action::Abort),
        Err(Error::Changed)
    );
    fs::write(root.join("one"), "resolved\n").unwrap();
    git(root, &["add", "one"]);
    let resolved = version(&checkout);
    git(root, &["config", "merge.verifySignatures", "true"]);
    assert_eq!(
        control::run(&checkout, &resolved, Action::Continue),
        Err(Error::Unsupported)
    );
    assert_eq!(git(root, &["rev-parse", "HEAD"]), plan.head);
    git(root, &["config", "--unset", "merge.verifySignatures"]);
    assert_eq!(
        control::run(&checkout, &resolved, Action::Continue),
        Ok(Outcome::Completed)
    );
    assert_eq!(
        git(root, &["show", "-s", "--format=%P", "HEAD"]),
        format!("{} {}", plan.head, plan.target)
    );
}

#[test]
fn linear_replay_keeps_equivalent_patches_and_never_moves_other_refs() {
    let tmp = base();
    let root = tmp.path();
    commit(root, "one", "same\n");
    git(root, &["branch", "middle"]);
    commit(root, "two", "second\n");
    git(root, &["update-ref", "refs/remotes/origin/topic", "HEAD"]);
    git(root, &["checkout", "-q", "main"]);
    commit(root, "other", "base only\n");
    commit(root, "one", "same\n");
    git(root, &["checkout", "-q", "topic"]);
    git(root, &["config", "rebase.updateRefs", "true"]);
    git(root, &["config", "rebase.instructionFormat", "%s%nbreak"]);
    let checkout = Checkout::open(root).unwrap();
    let (version, plan) = preview(&checkout, Kind::Rebase, MAIN);
    assert!(plan.published);
    let mut unapproved = plan.clone();
    unapproved.published = false;
    let start = |expected| {
        start::run(
            &checkout,
            &version,
            Kind::Rebase,
            &plan.target,
            Some(MAIN),
            expected,
        )
    };
    assert_eq!(start(&unapproved), Err(Error::Changed));
    assert_eq!(git(root, &["rev-parse", "HEAD"]), plan.head);
    assert_eq!(start(&plan), Ok(Outcome::Completed));
    assert_eq!(git(root, &["rev-parse", "HEAD~2"]), plan.target);
    assert_eq!(git(root, &["rev-parse", "ORIG_HEAD"]), plan.head);
    assert_eq!(git(root, &["rev-parse", "middle"]), plan.commits[0].oid);
    assert_eq!(
        git(root, &["rev-parse", "refs/remotes/origin/topic"]),
        plan.head
    );
    assert_eq!(fs::read(root.join("two")).unwrap(), b"second\n");
}

#[test]
fn skip_reaches_the_second_conflict_and_abort_restores_the_original_tip() {
    for reschedule in ["false", "true"] {
        skip_then_abort(reschedule);
    }
}

fn skip_then_abort(reschedule: &str) {
    let tmp = base();
    let root = tmp.path();
    commit(root, "one", "first\n");
    commit(root, "two", "second\n");
    git(root, &["checkout", "-q", "main"]);
    commit(root, "one", "main\n");
    commit(root, "two", "main\n");
    git(root, &["checkout", "-q", "topic"]);
    git(root, &["config", "rebase.rescheduleFailedExec", reschedule]);
    let checkout = Checkout::open(root).unwrap();
    let (before, plan) = preview(&checkout, Kind::Rebase, MAIN);
    assert_eq!(
        start::run(
            &checkout,
            &before,
            Kind::Rebase,
            &plan.target,
            Some(MAIN),
            &plan
        ),
        Ok(Outcome::Conflict(
            snapshot::read_for_index(&checkout).unwrap().stop
        ))
    );
    assert_eq!(
        git(root, &["rev-parse", "REBASE_HEAD"]),
        plan.commits[0].oid
    );
    assert_eq!(
        control::run(&checkout, &version(&checkout), Action::Skip),
        Ok(Outcome::Conflict(
            snapshot::read_for_index(&checkout).unwrap().stop
        ))
    );
    assert_eq!(
        git(root, &["rev-parse", "REBASE_HEAD"]),
        plan.commits[1].oid
    );
    assert_eq!(
        control::run(&checkout, &version(&checkout), Action::Abort),
        Ok(Outcome::Completed)
    );
    assert_eq!(git(root, &["rev-parse", "HEAD"]), plan.head);
    assert_eq!(fs::read(root.join("one")).unwrap(), b"first\n");
    assert_eq!(fs::read(root.join("two")).unwrap(), b"second\n");
    assert_eq!(
        git(root, &["config", "rebase.rescheduleFailedExec"]),
        reschedule
    );
}

#[test]
fn ignored_collision_blocks_preview_and_an_earlier_approval() {
    let tmp = base();
    let root = tmp.path();
    commit(root, "one", "incoming\n");
    commit(root, "secret", "incoming\n");
    git(root, &["checkout", "-q", "main"]);
    let checkout = Checkout::open(root).unwrap();
    let (version, plan) = preview(&checkout, Kind::Rebase, TOPIC);
    fs::write(root.join("secret"), "local\n").unwrap();
    assert_eq!(
        plan::preview(&checkout, &version, Kind::Rebase, &plan.target, Some(TOPIC)),
        Err(Error::Dirty)
    );
    assert_eq!(
        start::run(
            &checkout,
            &version,
            Kind::Rebase,
            &plan.target,
            Some(TOPIC),
            &plan,
        ),
        Err(Error::Dirty)
    );
    assert_eq!(fs::read(root.join("secret")).unwrap(), b"local\n");
    assert_eq!(git(root, &["rev-parse", "HEAD"]), plan.head);
}

#[test]
fn hidden_edits_block_both_preview_and_start_even_with_the_same_version() {
    for flag in ["--assume-unchanged", "--skip-worktree"] {
        let tmp = base();
        let root = tmp.path();
        commit(root, "one", "incoming\n");
        git(root, &["checkout", "-q", "main"]);
        let checkout = Checkout::open(root).unwrap();
        let (before, plan) = preview(&checkout, Kind::Merge, TOPIC);
        git(root, &["update-index", flag, "one"]);
        fs::write(root.join("one"), "external\n").unwrap();
        assert_eq!(version(&checkout), before);
        let index = fs::read(root.join(".git/index")).unwrap();
        for kind in [Kind::Merge, Kind::Rebase] {
            assert_eq!(
                plan::preview(&checkout, &before, kind, &plan.target, Some(TOPIC)),
                Err(Error::Unsupported),
                "{kind:?} {flag}"
            );
            assert_eq!(
                start::run(&checkout, &before, kind, &plan.target, Some(TOPIC), &plan),
                Err(Error::Unsupported),
                "{kind:?} {flag}"
            );
        }
        assert_eq!(fs::read(root.join("one")).unwrap(), b"external\n");
        assert_eq!(fs::read(root.join(".git/index")).unwrap(), index);
        assert_eq!(git(root, &["rev-parse", "HEAD"]), plan.head);
    }
}
