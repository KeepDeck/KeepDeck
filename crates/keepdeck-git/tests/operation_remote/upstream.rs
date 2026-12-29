use super::{git, init, track, version, Checkout, Error, Outcome, FETCH, NEW};
use keepdeck_git::operation::{
    branch,
    remote::{
        connection::{Access, Contact, Direction},
        upstream::{forget, preview, read, run, Action, Plan},
    },
};
use std::fs;

const NAME: &str = "team/fork";
const TOPIC: &str = "refs/remotes/team/fork/fix/ui";

fn set(branch: &str) -> Action {
    Action::Set {
        branch: branch.into(),
        remote: NAME.into(),
        merge: "refs/heads/fix/ui".into(),
    }
}

#[test]
fn forget_drops_only_the_selected_packed_ref_and_leaves_the_upstream_gone() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let c = init(dir);
    git(dir, &["remote", "add", NAME, FETCH], b"");
    git(dir, &["update-ref", TOPIC, "HEAD"], b"");
    let sibling = "refs/remotes/team/fork/fix/other";
    git(dir, &["update-ref", sibling, "HEAD"], b"");
    git(dir, &["branch", "second"], b"");
    apply(&c, set("main"));
    apply(&c, set("second"));
    git(dir, &["pack-refs", "--all", "--prune"], b"");
    let config = fs::read(dir.join(".git/config")).unwrap();
    let head = git(dir, &["rev-parse", "HEAD"], b"");
    let v = version(&c);
    let merge = "refs/heads/fix/ui";
    let plan = forget::preview(&c, &v, NAME, merge).unwrap();
    assert_eq!(plan.branches, ["main", "second"]);
    assert_eq!(plan.target.reference, TOPIC);
    assert_eq!(
        forget::run(&c, &v, NAME, merge, &plan.evidence()),
        Ok(Outcome::Completed)
    );
    assert_eq!(git(dir, &["for-each-ref", TOPIC], b""), "");
    assert_eq!(git(dir, &["rev-parse", sibling], b""), head);
    assert_eq!(git(dir, &["rev-parse", "HEAD"], b""), head);
    assert_eq!(fs::read(dir.join(".git/config")).unwrap(), config);
    let v = version(&c);
    let current = read(&c, &v).unwrap().unwrap();
    assert_eq!(current.target.oid, None);
    assert_eq!(current.target.reference, TOPIC);
    assert_eq!(forget::preview(&c, &v, NAME, merge), Err(Error::Changed));
}

#[test]
fn forget_rejects_moved_or_redirected_refs_and_symbolic_users() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let c = init(dir);
    track(dir);
    let merge = "refs/heads/main";
    let main = "refs/remotes/origin/main";
    let preview = || forget::preview(&c, &version(&c), "origin", merge);
    assert_eq!(preview(), Err(Error::Unsupported));
    git(
        dir,
        &["symbolic-ref", "-d", "refs/remotes/origin/HEAD"],
        b"",
    );
    let tree = git(dir, &["rev-parse", "HEAD^{tree}"], b"");
    let new = git(dir, &["commit-tree", &tree, "-m", "other"], b"");
    let v = version(&c);
    let expected = preview().unwrap().evidence();
    let run = || forget::run(&c, &v, "origin", merge, &expected);
    git(dir, &["update-ref", main, &new], b"");
    assert_eq!(run(), Err(Error::Changed));
    assert_eq!(git(dir, &["rev-parse", main], b""), new);
    git(dir, &["update-ref", main, "HEAD"], b"");
    git(dir, &["symbolic-ref", "refs/notes/alias", main], b"");
    assert_eq!(run(), Err(Error::Unsupported));
    git(dir, &["symbolic-ref", "-d", "refs/notes/alias"], b"");
    let other = tempfile::tempdir().unwrap();
    let linked = other.path().join("linked");
    git(dir, &["worktree", "add", "-qb", "linked", linked.to_str().unwrap()], b"");
    let alias = "refs/worktree/nested/alias";
    let v = version(&c);
    let proof = preview().unwrap().evidence();
    git(&linked, &["symbolic-ref", alias, main], b"");
    assert_eq!(preview(), Err(Error::Unsupported));
    assert!(forget::run(&c, &v, "origin", merge, &proof).is_err());
    assert_eq!(git(&linked, &["rev-parse", alias], b""), git(dir, &["rev-parse", main], b""));
    git(&linked, &["symbolic-ref", "-d", alias], b"");
    assert!(preview().is_ok());
    git(dir, &["symbolic-ref", main, merge], b"");
    assert!(run().is_err());
    assert_eq!(preview(), Err(Error::Unsupported));
    assert_eq!(git(dir, &["symbolic-ref", main], b""), merge);
    assert_eq!(git(dir, &["symbolic-ref", "HEAD"], b""), merge);
}

fn apply(checkout: &Checkout, action: Action) -> Plan {
    let v = version(checkout);
    let plan = preview(checkout, &v, &action).unwrap();
    assert_eq!(
        run(checkout, &v, &action, &plan.evidence()),
        Ok(Outcome::Completed)
    );
    plan
}

#[test]
fn create_then_track_a_slash_remote_and_read_the_exact_fetch_pair() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let c = init(dir);
    git(dir, &["remote", "add", NAME, FETCH], b"");
    git(dir, &["update-ref", TOPIC, "HEAD"], b"");
    let oid = git(dir, &["rev-parse", TOPIC], b"");
    git(dir, &["commit", "--allow-empty", "-qm", "advance"], b"");
    let create = branch::Action::Create {
        name: "local/topic".into(),
    };
    let v = version(&c);
    let plan = branch::preview(&c, &v, &create, &oid, Some(TOPIC)).unwrap();
    assert_eq!(
        branch::run(&c, &v, &create, &oid, Some(TOPIC), &plan.evidence()),
        Ok(Outcome::Completed)
    );
    let plan = apply(&c, set("local/topic"));
    assert_eq!(plan.before, None);
    assert_eq!(plan.local_oid, oid);
    assert_eq!(read(&c, &version(&c)), Ok(None));
    git(dir, &["switch", "-q", "local/topic"], b"");
    let current = read(&c, &version(&c)).unwrap().unwrap();
    assert_eq!(current.branch, "local/topic");
    assert_eq!(current.head, oid);
    assert_eq!(current.target.remote, NAME);
    assert_eq!(current.target.merge, "refs/heads/fix/ui");
    assert_eq!(current.target.reference, TOPIC);
    assert_eq!(current.target.oid, Some(oid));
    assert_eq!(
        current.target.destination,
        Contact::plan(&c, NAME, Direction::Fetch, Access::Anonymous)
            .unwrap()
            .evidence()
    );
    assert_eq!(Some(current.target), plan.after);
    // Older Git allowed these overlapping remotes via remote add.
    git(dir, &["config", "remote.team.url", NEW], b"");
    git(
        dir,
        &[
            "config",
            "remote.team.fetch",
            "+refs/heads/*:refs/remotes/team/*",
        ],
        b"",
    );
    assert_eq!(read(&c, &version(&c)), Err(Error::Unsupported));
}

#[test]
fn retarget_preserves_push_override_and_can_unset_a_gone_upstream() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let c = init(dir);
    track(dir);
    git(dir, &["remote", "add", NAME, NEW], b"");
    let action = set("main");
    assert_eq!(preview(&c, &version(&c), &action), Err(Error::Changed));
    git(dir, &["update-ref", TOPIC, "HEAD"], b"");
    let plan = apply(&c, action);
    assert_eq!(plan.before.unwrap().remote, "origin");
    assert_eq!(
        git(dir, &["rev-parse", "--symbolic-full-name", "@{u}"], b""),
        TOPIC
    );
    git(dir, &["update-ref", "-d", TOPIC], b"");
    let gone = read(&c, &version(&c)).unwrap().unwrap().target;
    assert_eq!(gone.oid, None);
    assert_eq!(gone.reference, TOPIC);
    let plan = apply(
        &c,
        Action::Unset {
            branch: "main".into(),
        },
    );
    assert_eq!(plan.before, Some(gone));
    assert_eq!(read(&c, &version(&c)), Ok(None));
    assert_eq!(
        git(dir, &["config", "branch.main.pushRemote"], b""),
        "origin"
    );
}

#[test]
fn repair_gone_upstream_without_touching_a_dangling_head_or_nested_branch() {
    for replacement in ["trunk", "main/feature"] {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let c = init(dir);
        track(dir);
        let head = "refs/remotes/origin/HEAD";
        let old = "refs/remotes/origin/main";
        let new = format!("refs/remotes/origin/{replacement}");
        if replacement != "trunk" {
            git(dir, &["symbolic-ref", "-d", head], b"");
        }
        git(dir, &["update-ref", "-d", old], b"");
        git(dir, &["update-ref", &new, "HEAD"], b"");
        let before = git(dir, &["for-each-ref"], b"");
        let unset = Action::Unset { branch: "main".into() };
        let merge = format!("refs/heads/{replacement}");
        let v = version(&c);
        assert!(forget::preview(&c, &v, "origin", "refs/heads/main").is_err());
        assert_eq!(apply(&c, unset).before.unwrap().oid, None);
        assert_eq!(read(&c, &version(&c)), Ok(None));
        git(dir, &["config", "branch.main.remote", "origin"], b"");
        git(dir, &["config", "branch.main.merge", "refs/heads/main"], b"");
        let plan = apply(&c, Action::Set {
            branch: "main".into(),
            remote: "origin".into(),
            merge: merge.clone(),
        });
        let previous = plan.before.unwrap();
        assert_eq!(previous.reference, old);
        assert_eq!(previous.oid, None);
        assert_eq!(plan.after.unwrap().reference, new);
        assert_eq!(git(dir, &["config", "branch.main.merge"], b""), merge);
        assert_eq!(git(dir, &["config", "branch.main.pushRemote"], b""), "origin");
        assert_eq!(git(dir, &["for-each-ref"], b""), before);
        if replacement == "trunk" {
            assert_eq!(git(dir, &["symbolic-ref", head], b""), old);
            assert!(forget::preview(&c, &version(&c), "origin", &merge).is_err());
        }
    }
}

#[test]
fn stale_address_head_or_checkout_and_foreign_config_lock_stop_the_write() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let c = init(dir);
    track(dir);
    git(dir, &["branch", "other"], b"");
    let action = Action::Unset {
        branch: "main".into(),
    };
    let v = version(&c);
    let expected = preview(&c, &v, &action).unwrap().evidence();
    let check = || run(&c, &v, &action, &expected);
    let lock = dir.join(".git/config.lock");
    fs::write(&lock, "busy").unwrap();
    assert_eq!(check(), Err(Error::Busy));
    assert_eq!(fs::read_to_string(&lock).unwrap(), "busy");
    fs::remove_file(lock).unwrap();
    git(dir, &["remote", "set-url", "origin", NEW], b"");
    assert_eq!(check(), Err(Error::Changed));
    git(dir, &["remote", "set-url", "origin", FETCH], b"");
    git(dir, &["switch", "-q", "other"], b"");
    assert_eq!(read(&c, &v), Err(Error::Changed));
    assert_eq!(check(), Err(Error::Changed));
    git(dir, &["switch", "-q", "main"], b"");
    git(dir, &["commit", "--allow-empty", "-qm", "move"], b"");
    assert_eq!(read(&c, &v), Err(Error::Changed));
    assert_eq!(check(), Err(Error::Changed));
    assert_eq!(git(dir, &["config", "branch.main.remote"], b""), "origin");
    git(dir, &["switch", "-q", "--detach"], b"");
    assert_eq!(read(&c, &version(&c)), Err(Error::Unsupported));
}

#[test]
fn never_infer_a_pair_from_partial_or_ambiguous_tracking() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let c = init(dir);
    track(dir);
    let config = dir.join(".git/config");
    let original = fs::read(&config).unwrap();
    for args in [
        vec!["--unset", "branch.main.merge"],
        vec!["--unset", "branch.main.remote"],
        vec!["--add", "branch.main.merge", "refs/heads/another"],
        vec!["--add", "branch.main.remote", "origin"],
        vec![
            "--add",
            "remote.origin.fetch",
            "+refs/heads/*:refs/remotes/other/*",
        ],
        vec![
            "remote.origin.fetch",
            "+refs/heads/main:refs/remotes/origin/main",
        ],
        vec!["branch.main.merge", "refs/heads/HEAD"],
    ] {
        fs::write(&config, &original).unwrap();
        let mut command = vec!["config"];
        command.extend_from_slice(&args);
        git(dir, &command, b"");
        let v = version(&c);
        assert!(read(&c, &v).is_err(), "{args:?}");
        assert!(
            preview(
                &c,
                &v,
                &Action::Unset {
                    branch: "main".into()
                }
            )
            .is_err(),
            "{args:?}"
        );
    }
}
