#![cfg(unix)]
mod support;

use keepdeck_git::{
    checkout::Checkout,
    operation::{
        control::Outcome,
        tag::{preview, read, run, Action, Error, Tag},
    },
    snapshot,
};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use support::git;

fn init(dir: &Path, format: &str) -> (Checkout, String) {
    git(dir, &["init", "-qb", "main", format], b"");
    git(dir, &["config", "user.name", "Tagger"], b"");
    git(
        dir,
        &["config", "user.email", "private@example.invalid"],
        b"",
    );
    git(dir, &["commit", "--allow-empty", "-qm", "root"], b"");
    let id = git(dir, &["rev-parse", "HEAD"], b"");
    git(dir, &["commit", "--allow-empty", "-qm", "next"], b"");
    (Checkout::open(dir).unwrap(), id)
}

fn version(c: &Checkout) -> String {
    snapshot::read_for_index(c).unwrap().version
}

fn create(name: &str, commit: &str, message: Option<&str>) -> Action {
    Action::Create {
        name: name.into(),
        commit: commit.into(),
        message: message.map(str::to_owned),
    }
}

fn delete(tag: &Tag) -> Action {
    Action::Delete {
        name: tag.name.clone(),
        oid: tag.oid.clone(),
    }
}

#[test]
fn packed_tags_and_each_existing_directory_keep_their_exact_spelling() {
    for precompose in ["true", "false"] {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let (c, first) = init(dir, "--object-format=sha1");
        git(dir, &["config", "core.precomposeunicode", precompose], b"");
        let next = git(dir, &["rev-parse", "HEAD"], b"");
        for name in ["café", "v/Release/first", "d/Å/one"] {
            git(dir, &["tag", name, &first], b"");
        }
        git(dir, &["pack-refs", "--all", "--prune"], b"");
        let packed = fs::read(dir.join(".git/packed-refs")).unwrap();
        let v = version(&c);
        for name in ["cafe\u{301}", "v/release/second", "d/a\u{30a}/two"] {
            assert_eq!(preview(&c, &v, &create(name, &next, Some("tag"))), Err(Error::Exists));
        }
        let action = create("v/Release/second", &next, Some("tag"));
        let plan = preview(&c, &v, &action).unwrap();
        assert_eq!(run(&c, &v, &action, &plan.evidence()), Ok(Outcome::Completed));
        assert_eq!(read(&c, &version(&c), "v/Release/second").unwrap(), plan.tag);
        assert_eq!(fs::read(dir.join(".git/packed-refs")).unwrap(), packed);
        assert_eq!(git(dir, &["rev-parse", "refs/tags/café"], b""), first);
    }
}

#[test]
fn an_empty_directory_with_a_different_spelling_can_appear_after_preview() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let (c, first) = init(dir, "--object-format=sha1");
    let action = create("release/next", &first, Some("tag"));
    let v = version(&c);
    let plan = preview(&c, &v, &action).unwrap();
    fs::create_dir(dir.join(".git/refs/tags/Release")).unwrap();
    assert!(run(&c, &v, &action, &plan.evidence()).is_err());
    assert_eq!(git(dir, &["tag", "--list"], b""), "");
}

#[test]
fn preview_predicts_the_exact_object_without_writing_and_delete_keeps_the_other_tag() {
    for format in ["--object-format=sha1", "--object-format=sha256"] {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let (c, commit) = init(dir, format);
        let head = git(dir, &["rev-parse", "HEAD"], b"");
        let v = version(&c);
        let simple = create("base", &commit, None);
        let plan = preview(&c, &v, &simple).unwrap();
        assert_eq!(plan.tag.oid, commit);
        assert_eq!(
            run(&c, &v, &simple, &plan.evidence()),
            Ok(Outcome::Completed)
        );
        let v = version(&c);
        assert_eq!(read(&c, &v, "base").unwrap(), plan.tag);
        assert_eq!(preview(&c, &v, &simple), Err(Error::Exists));

        let name = "release/1";
        let message = "Первый выпуск\n\ndetails\n";
        let action = create(name, &commit, Some(message));
        let plan = preview(&c, &v, &action).unwrap();
        assert_ne!(plan.tag.oid, commit);
        assert_eq!(plan.tag.commit, commit);
        assert_eq!(plan.evidence().len(), 32);
        let diagnostics = format!("{action:?} {plan:?} {:?} {}", plan.tag, plan.evidence());
        assert!(!diagnostics.contains("Первый") && !diagnostics.contains("private@"));
        let objects = git(
            dir,
            &["cat-file", "--batch-check", "--batch-all-objects"],
            b"",
        );
        assert!(!objects.contains(&plan.tag.oid));
        let wrong = create(name, &commit, Some("other"));
        assert_eq!(run(&c, &v, &wrong, &plan.evidence()), Err(Error::Changed));
        assert_eq!(
            run(&c, &v, &action, &plan.evidence()),
            Ok(Outcome::Completed)
        );
        let tag = read(&c, &version(&c), name).unwrap();
        assert_eq!(tag, plan.tag);
        assert_eq!(tag.message.as_deref(), Some(message));
        let raw = git(dir, &["cat-file", "tag", &tag.oid], b"");
        assert!(raw.starts_with(&format!(
            "object {commit}\ntype commit\ntag {name}\ntagger Tagger <private@example.invalid> "
        )));
        git(dir, &["pack-refs", "--all", "--prune"], b"");
        let v = version(&c);
        let action = delete(&tag);
        let plan = preview(&c, &v, &action).unwrap();
        assert_eq!(plan.tag, tag);
        assert_eq!(
            run(&c, &v, &action, &plan.evidence()),
            Ok(Outcome::Completed)
        );
        assert_eq!(read(&c, &version(&c), name), Err(Error::Changed));
        assert_eq!(git(dir, &["rev-parse", "refs/tags/base"], b""), commit);
        assert_eq!(git(dir, &["rev-parse", "HEAD"], b""), head);
    }
}

#[test]
fn same_commit_does_not_authorize_another_annotation_or_symbolic_reference() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let (c, commit) = init(dir, "--object-format=sha1");
    let annotate = |message| git(dir, &["tag", "-fa", "rel", "-m", message, &commit], b"");
    annotate("before");
    let v = version(&c);
    let tag = read(&c, &v, "rel").unwrap();
    let action = delete(&tag);
    let proof = preview(&c, &v, &action).unwrap().evidence();
    annotate("after");
    let now = version(&c);
    let replacement = read(&c, &now, "rel").unwrap();
    assert_eq!(replacement.commit, commit);
    assert_ne!(tag.oid, replacement.oid);
    assert_eq!(run(&c, &v, &action, &proof), Err(Error::Changed));
    assert_eq!(preview(&c, &now, &action), Err(Error::Changed));
    let action = delete(&replacement);
    git(
        dir,
        &["symbolic-ref", "refs/notes/alias", "refs/tags/rel"],
        b"",
    );
    assert_eq!(preview(&c, &version(&c), &action), Err(Error::Unsupported));
    git(dir, &["symbolic-ref", "-d", "refs/notes/alias"], b"");
    let other = tempfile::tempdir().unwrap();
    let linked = other.path().join("linked");
    git(dir, &["worktree", "add", "-qb", "linked", linked.to_str().unwrap()], b"");
    let linked = Checkout::open(&linked).unwrap();
    let version_before = version(&linked);
    let plan = preview(&linked, &version_before, &action).unwrap();
    let alias = "refs/worktree/tag-alias";
    git(dir, &["symbolic-ref", alias, "refs/tags/rel"], b"");
    assert_eq!(preview(&linked, &version(&linked), &action), Err(Error::Unsupported));
    assert!(run(&linked, &version_before, &action, &plan.evidence()).is_err());
    assert_eq!(git(dir, &["rev-parse", alias], b""), replacement.oid);
    git(dir, &["symbolic-ref", "-d", alias], b"");
    git(
        dir,
        &["update-ref", "refs/tags/other", &replacement.oid],
        b"",
    );
    git(
        dir,
        &["symbolic-ref", "refs/tags/rel", "refs/tags/other"],
        b"",
    );
    assert_eq!(preview(&c, &version(&c), &action), Err(Error::Unsupported));
    assert_eq!(
        git(dir, &["rev-parse", "refs/tags/other"], b""),
        replacement.oid
    );
}

#[test]
fn identity_signing_and_reference_hooks_are_rechecked_before_writing() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let (c, commit) = init(dir, "--object-format=sha1");
    let v = version(&c);
    let action = create("rel", &commit, Some("notes"));
    let expected = preview(&c, &v, &action).unwrap().evidence();
    git(dir, &["config", "user.name", "Other"], b"");
    assert_eq!(run(&c, &v, &action, &expected), Err(Error::Changed));
    git(dir, &["config", "user.name", "Tagger"], b"");
    let hook = dir.join(".git/hooks/reference-transaction");
    fs::create_dir_all(hook.parent().unwrap()).unwrap();
    fs::write(&hook, "#!/bin/sh\ntouch .git/ran\nexit 1\n").unwrap();
    fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();
    git(dir, &["config", "gpg.program", hook.to_str().unwrap()], b"");
    assert_eq!(run(&c, &v, &action, &expected), Err(Error::Unsupported));
    fs::rename(&hook, dir.join(".git/signer")).unwrap();
    git(
        dir,
        &[
            "config",
            "gpg.program",
            dir.join(".git/signer").to_str().unwrap(),
        ],
        b"",
    );
    for key in ["tag.gpgSign", "tag.forceSignAnnotated"] {
        git(dir, &["config", key, "true"], b"");
        assert_eq!(run(&c, &v, &action, &expected), Err(Error::Signing));
        git(dir, &["config", "--unset", key], b"");
    }
    assert!(!dir.join(".git/ran").exists());
    assert_eq!(git(dir, &["for-each-ref", "refs/tags"], b""), "");
}

#[test]
fn creation_never_accepts_unreachable_objects_or_a_dangling_destination() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let (c, commit) = init(dir, "--object-format=sha1");
    let tree = support::tree(dir, &[]);
    let orphan = git(dir, &["commit-tree", &tree, "-m", "orphan"], b"");
    let v = version(&c);
    for id in [&tree, &orphan] {
        assert_eq!(
            preview(&c, &v, &create("rel", id, None)),
            Err(Error::Unsupported)
        );
    }
    assert_eq!(
        preview(&c, &v, &create("bad\nname", &commit, None)),
        Err(Error::InvalidName)
    );
    assert_eq!(
        preview(&c, &v, &create("rel", &commit, Some("  "))),
        Err(Error::InvalidMessage)
    );
    git(
        dir,
        &["symbolic-ref", "refs/tags/rel", "refs/heads/gone"],
        b"",
    );
    assert_eq!(
        preview(&c, &version(&c), &create("rel", &commit, None)),
        Err(Error::Exists)
    );
}
