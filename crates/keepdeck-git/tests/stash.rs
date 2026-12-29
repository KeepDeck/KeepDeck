#![cfg(unix)]
mod support;

use keepdeck_git::{
    checkout::Checkout,
    index::{stash, Error},
    snapshot,
};
use keepdeck_git::{index::stash::Action, operation::control::Outcome};
use std::fs;
use std::path::Path;
use support::git;

fn version(c: &Checkout) -> String {
    snapshot::read_for_index(c).unwrap().version
}

fn setup(dir: &Path, format: &str) -> Checkout {
    git(dir, &["init", "-qb", "main", format], b"");
    git(dir, &["config", "user.name", "Test"], b"");
    git(dir, &["config", "user.email", "test@example.invalid"], b"");
    let blob = git(dir, &["hash-object", "-w", "--stdin"], b"A");
    let tree = support::tree(
        dir,
        &[
            ("100644 blob", &blob, b"file"),
            ("100644 blob", &blob, b"other"),
        ],
    );
    let root = git(dir, &["commit-tree", &tree], b"root");
    git(dir, &["reset", "-q", "--hard", &root], b"");
    Checkout::open(dir).unwrap()
}

#[test]
fn git_stashes_expose_both_axes_and_untracked_paths_and_reject_a_shifted_position() {
    for format in ["--object-format=sha1", "--object-format=sha256"] {
        let home = tempfile::tempdir().unwrap();
        let dir = home.path();
        let c = setup(dir, format);
        assert!(stash::list(&c, &version(&c)).unwrap().is_empty());
        fs::write(dir.join("file"), b"B").unwrap();
        git(dir, &["add", "file"], b"");
        fs::write(dir.join("file"), b"A").unwrap();
        fs::write(dir.join("new"), b"untracked").unwrap();
        git(dir, &["stash", "push", "-u", "-qm", "selected"], b"");
        let v = version(&c);
        let entries = stash::list(&c, &v).unwrap();
        assert_eq!(entries.len(), 1);
        assert!(entries[0].message.ends_with("selected"));
        let key = &entries[0].key;
        let files = stash::read(&c, &v, key).unwrap();
        assert_eq!(files.len(), 2);
        assert_eq!(files[0].path, b"file");
        assert_eq!(files[0].base, files[0].working);
        assert_ne!(files[0].base, files[0].index);
        assert_eq!(files[1].path, b"new");
        assert!(files[1].untracked && files[1].index.is_none());
        fs::write(dir.join("other"), b"another").unwrap();
        git(dir, &["stash", "push", "-qm", "next"], b"");
        let v = version(&c);
        assert_eq!(stash::read(&c, &v, key), Err(Error::Changed));
        let entries = stash::list(&c, &v).unwrap();
        assert_eq!(entries[1].key.oid, key.oid);
        assert_eq!(stash::read(&c, &v, &entries[1].key).unwrap(), files);
    }
}

#[test]
fn cached_removal_keeps_both_stash_rows_and_blocks_ambiguous_writes() {
    for format in ["--object-format=sha1", "--object-format=sha256"] {
        let home = tempfile::tempdir().unwrap();
        let dir = home.path();
        let c = setup(dir, format);
        git(dir, &["rm", "--cached", "file"], b"");
        fs::write(dir.join("file"), b"new").unwrap();
        git(dir, &["stash", "push", "-u", "-qm", "cached"], b"");
        let v = version(&c);
        let key = stash::list(&c, &v).unwrap().remove(0).key;
        let files = stash::read(&c, &v, &key).unwrap();
        assert_eq!(files.len(), 2);
        let oid = |spec| git(dir, &["rev-parse", spec], b"");
        assert!(files.iter().all(|f| f.path == b"file" && f.index.is_none()));
        assert!(!files[0].untracked);
        assert_eq!(
            files[0].base.as_ref().unwrap().oid.as_ref(),
            oid("stash^1:file")
        );
        assert_eq!(
            files[0].working.as_ref().unwrap().oid.as_ref(),
            oid("stash:file")
        );
        assert!(files[1].untracked && files[1].base.is_none());
        assert_eq!(
            files[1].working.as_ref().unwrap().oid.as_ref(),
            oid("stash^3:file")
        );
        for pop in [false, true] {
            let action = Action::Apply {
                key: key.clone(),
                index: true,
                pop,
            };
            let plan = stash::preview(&c, &v, &action).unwrap();
            assert_eq!(plan.files, files);
            assert_eq!(plan.conflicts, [b"file".to_vec()]);
            assert_eq!(
                stash::run(&c, &v, &action, &plan.evidence),
                Err(Error::Changed)
            );
            assert_eq!(stash::read(&c, &v, &key).unwrap(), files);
        }
        let drop = Action::Drop { key };
        assert_eq!(stash::preview(&c, &v, &drop).unwrap().files, files);
        run(&c, &drop);
        assert!(stash::list(&c, &version(&c)).unwrap().is_empty());
    }
}

fn run(c: &Checkout, action: &Action) -> stash::Plan {
    let v = version(c);
    let plan = stash::preview(c, &v, action).unwrap();
    assert!(plan.conflicts.is_empty());
    assert_eq!(
        stash::run(c, &v, action, &plan.evidence),
        Ok(Outcome::Completed)
    );
    plan
}

#[test]
fn only_selected_images_enter_the_stash_and_pop_restores_the_partial_index() {
    for format in ["--object-format=sha1", "--object-format=sha256"] {
        let home = tempfile::tempdir().unwrap();
        let dir = home.path();
        let c = setup(dir, format);
        fs::write(dir.join("file"), b"B").unwrap();
        fs::write(dir.join("other"), b"neighbour").unwrap();
        git(dir, &["add", "file", "other"], b"");
        fs::write(dir.join("file"), b"C\0\xff").unwrap();
        fs::write(dir.join("other"), b"unsaved").unwrap();
        fs::write(dir.join("new"), b"new file").unwrap();
        fs::write(dir.join("private"), b"unselected").unwrap();
        let action = Action::Save {
            paths: vec![(b"new".to_vec(), true), (b"file".to_vec(), false)],
            message: "Selected".into(),
        };
        let saved = run(&c, &action);
        assert_eq!(git(dir, &["show", "stash^2:other"], b""), "A");
        assert_eq!(git(dir, &["show", "stash:other"], b""), "A");
        assert_eq!(
            git(dir, &["ls-tree", "-r", "--name-only", "stash^3"], b""),
            "new"
        );
        assert_eq!(git(dir, &["show", ":file"], b""), "A");
        assert_eq!(fs::read(dir.join("file")).unwrap(), b"A");
        assert!(!dir.join("new").exists());
        let key = stash::list(&c, &version(&c)).unwrap().remove(0).key;
        assert_eq!(key.oid, saved.oid);
        assert_eq!(stash::read(&c, &version(&c), &key).unwrap(), saved.files);
        run(
            &c,
            &Action::Apply {
                key,
                index: true,
                pop: true,
            },
        );
        assert_eq!(git(dir, &["show", ":file"], b""), "B");
        assert_eq!(fs::read(dir.join("file")).unwrap(), b"C\0\xff");
        assert_eq!(fs::read(dir.join("new")).unwrap(), b"new file");
        assert_eq!(fs::read(dir.join("private")).unwrap(), b"unselected");
        assert_eq!(fs::read(dir.join("other")).unwrap(), b"unsaved");
        assert_eq!(git(dir, &["show", ":other"], b""), "neighbour");
        assert_eq!(git(dir, &["stash", "list"], b""), "");
    }
}

#[test]
fn pop_recreates_only_missing_stash_parents_after_approval() {
    for format in ["--object-format=sha1", "--object-format=sha256"] {
        let home = tempfile::tempdir().unwrap();
        let dir = home.path();
        let c = setup(dir, format);
        let fresh = dir.join("fresh");
        fs::create_dir_all(fresh.join("nested")).unwrap();
        fs::write(fresh.join("only"), b"one").unwrap();
        fs::write(fresh.join("nested/other"), b"two").unwrap();
        git(dir, &["stash", "push", "-u", "-qm", "fresh"], b"");
        assert!(!fresh.exists());
        let v = version(&c);
        let key = stash::list(&c, &v).unwrap().remove(0).key;
        let action = Action::Apply {
            key: key.clone(),
            index: true,
            pop: true,
        };
        let plan = stash::preview(&c, &v, &action).unwrap();
        assert!(plan.conflicts.is_empty());
        assert!(!fresh.exists());

        // Empty directories are invisible in status, but not in the proof.
        fs::create_dir(&fresh).unwrap();
        assert_eq!(
            stash::run(&c, &v, &action, &plan.evidence),
            Err(Error::Changed)
        );
        fs::remove_dir(&fresh).unwrap();
        let elsewhere = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(elsewhere.path(), &fresh).unwrap();
        let conflict = stash::preview(&c, &version(&c), &action).unwrap();
        assert_eq!(conflict.conflicts.len(), 2);
        assert!(fs::read_dir(elsewhere.path()).unwrap().next().is_none());
        assert_eq!(git(dir, &["rev-parse", "stash"], b""), key.oid);
        fs::remove_file(&fresh).unwrap();

        run(&c, &action);
        assert_eq!(fs::read(fresh.join("only")).unwrap(), b"one");
        assert_eq!(fs::read(fresh.join("nested/other")).unwrap(), b"two");
        assert_eq!(git(dir, &["ls-files", "fresh"], b""), "");
        assert!(stash::list(&c, &version(&c)).unwrap().is_empty());
    }
}

#[test]
fn a_conflicting_pop_keeps_the_entry_and_working_only_apply_keeps_the_index() {
    let home = tempfile::tempdir().unwrap();
    let dir = home.path();
    let c = setup(dir, "--object-format=sha1");
    fs::write(dir.join("file"), b"B").unwrap();
    git(dir, &["add", "file"], b"");
    fs::write(dir.join("file"), b"C").unwrap();
    git(dir, &["stash", "push", "-qm", "wip"], b"");
    fs::write(dir.join("file"), b"editor").unwrap();
    let v = version(&c);
    let key = stash::list(&c, &v).unwrap().remove(0).key;
    let action = Action::Apply {
        key: key.clone(),
        index: true,
        pop: true,
    };
    let conflict = stash::preview(&c, &v, &action).unwrap();
    assert_eq!(conflict.conflicts, [b"file"]);
    assert_eq!(
        stash::run(&c, &v, &action, &conflict.evidence),
        Err(Error::Changed)
    );
    assert_eq!(fs::read(dir.join("file")).unwrap(), b"editor");
    assert_eq!(git(dir, &["rev-parse", "stash"], b""), key.oid);
    fs::write(dir.join("file"), b"A").unwrap();
    let restored = run(
        &c,
        &Action::Apply {
            key: key.clone(),
            index: false,
            pop: false,
        },
    );
    assert!(restored.retains);
    assert_eq!(git(dir, &["show", ":file"], b""), "A");
    assert_eq!(fs::read(dir.join("file")).unwrap(), b"C");
    assert_eq!(git(dir, &["rev-parse", "stash"], b""), key.oid);
}

#[test]
fn dropping_an_older_entry_rewrites_only_that_position_and_rechecks_after_preview() {
    let home = tempfile::tempdir().unwrap();
    let dir = home.path();
    let c = setup(dir, "--object-format=sha1");
    let add = |value: &str| {
        fs::write(dir.join("file"), value).unwrap();
        git(dir, &["stash", "push", "-qm", value], b"");
        git(dir, &["rev-parse", "stash"], b"")
    };
    let one = add("one");
    add("two");
    let v = version(&c);
    let action = Action::Drop {
        key: stash::list(&c, &v).unwrap().remove(0).key,
    };
    let plan = stash::preview(&c, &v, &action).unwrap();
    let three = add("three");
    assert_eq!(
        stash::run(&c, &v, &action, &plan.evidence),
        Err(Error::Changed)
    );
    let entries = stash::list(&c, &version(&c)).unwrap();
    assert_eq!(entries.len(), 3);
    run(
        &c,
        &Action::Drop {
            key: entries[1].key.clone(),
        },
    );
    assert_eq!(
        git(dir, &["stash", "list", "--format=%H"], b""),
        format!("{three}\n{one}")
    );
    let key = stash::list(&c, &version(&c)).unwrap().remove(0).key;
    run(&c, &Action::Drop { key });
    assert_eq!(git(dir, &["stash", "list", "--format=%H"], b""), one);
    assert_eq!(git(dir, &["rev-parse", "refs/stash"], b""), one);
}
