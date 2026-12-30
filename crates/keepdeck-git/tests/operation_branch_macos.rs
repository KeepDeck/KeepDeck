#![cfg(target_os = "macos")]
mod support;

use keepdeck_git::checkout::Checkout;
use keepdeck_git::operation::branch::{preview, run, Action, Error};
use keepdeck_git::operation::control::Outcome;
use keepdeck_git::snapshot;
use std::fs;
use support::git;

#[test]
fn precomposition_cannot_redirect_a_local_branch_command_to_a_packed_neighbor() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    git(root, &["init", "-qb", "main"], b"");
    let tree = support::tree(root, &[]);
    let base = git(root, &["commit-tree", &tree, "-m", "base"], b"");
    let tip = git(root, &["commit-tree", &tree, "-p", &base, "-m", "tip"], b"");
    git(root, &["update-ref", "HEAD", &tip], b"");
    git(root, &["read-tree", "HEAD"], b"");
    let nfd = "refs/heads/cafe\u{301}";
    let nfc = "refs/heads/café";
    let packed = format!("# pack-refs with: sorted \n{base} {nfd}\n{tip} {nfc}\n");
    let path = root.join(".git/packed-refs");
    fs::write(&path, &packed).unwrap();
    let setting = |value| git(root, &["config", "core.precomposeunicode", value], b"");
    setting("false");
    let checkout = Checkout::open(root).unwrap();
    let version = || snapshot::read_for_index(&checkout).unwrap().version;
    let v = version();
    let actions = [Action::Switch, Action::Rename { name: "other".into() }, Action::Delete];
    let plans = actions.each_ref().map(|action| {
        preview(&checkout, &v, action, &base, Some(nfd)).unwrap().evidence()
    });

    setting("true");
    let current = version();
    for (action, evidence) in actions.iter().zip(&plans) {
        assert_eq!(preview(&checkout, &current, action, &base, Some(nfd)), Err(Error::InvalidName));
        assert!(matches!(
            run(&checkout, &v, action, &base, Some(nfd), evidence),
            Err(Error::InvalidName | Error::Changed)
        ));
    }
    assert_eq!(git(root, &["symbolic-ref", "HEAD"], b""), "refs/heads/main");
    assert_eq!(fs::read_to_string(&path).unwrap(), packed);
    preview(&checkout, &current, &Action::Switch, &tip, Some(nfc)).unwrap();

    setting("false");
    let v = version();
    let plan = preview(&checkout, &v, &Action::Delete, &base, Some(nfd)).unwrap();
    assert_eq!(
        run(&checkout, &v, &Action::Delete, &base, Some(nfd), &plan.evidence()),
        Ok(Outcome::Completed)
    );
    assert_eq!(
        git(root, &["for-each-ref", "--format=%(objectname) %(refname)"], b""),
        format!("{tip} {nfc}\n{tip} refs/heads/main")
    );
}
