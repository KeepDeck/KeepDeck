use super::*;
use crate::{index::stash, support::git};
use std::fs;

fn setup(dir: &Path) -> Checkout {
    git(dir, &["init", "-qb", "main"], b"");
    fs::write(dir.join("file"), b"base").unwrap();
    git(dir, &["add", "file"], b"");
    git(dir, &["commit", "-qm", "base"], b"");
    for message in ["older", "newest"] {
        fs::write(dir.join("file"), message).unwrap();
        git(dir, &["stash", "push", "-qm", message], b"");
    }
    Checkout::open(dir).unwrap()
}

#[test]
fn failed_stash_tip_rename_restores_only_our_own_reflog() {
    let home = tempfile::tempdir().unwrap();
    let dir = home.path();
    let c = setup(dir);
    let stack = Stack::read(&c).unwrap();
    let key = stack.top().unwrap();
    let path = c.layout().common.join(LOG);
    let tip = c.layout().common.join("refs/stash");
    let before = fs::read(&tip).unwrap();
    let result = stack.remove_with(&c, key, |lock, stamp| {
        assert_eq!(lock.owned().unwrap(), stamp);
        assert_ne!(fs::read(&path).unwrap(), stack.bytes);
        assert_eq!(fs::read(&tip).unwrap(), before);
        Err(Error::Unavailable)
    });
    assert_eq!(result, Err(Error::Unavailable));
    assert_eq!(fs::read(&path).unwrap(), stack.bytes);
    assert_eq!(fs::read(&tip).unwrap(), before);
    assert_eq!(Stack::read(&c).unwrap().top(), Some(key));

    let result = stack.remove_with(&c, key, |_, _| {
        fs::write(&path, b"external writer\n").unwrap();
        Err(Error::Unavailable)
    });
    assert_eq!(result, Err(Error::Uncertain));
    assert_eq!(fs::read(&path).unwrap(), b"external writer\n");
    assert_eq!(fs::read(&tip).unwrap(), before);
}

#[test]
fn interrupted_stash_drop_refuses_replay_and_preserves_a_foreign_lock() {
    let home = tempfile::tempdir().unwrap();
    let dir = home.path();
    let c = setup(dir);
    let stack = Stack::read(&c).unwrap();
    let key = stack.top().unwrap().clone();
    let version = snapshot::read_for_index(&c).unwrap().version;
    let action = stash::Action::Drop { key: key.clone() };
    let plan = stash::preview(&c, &version, &action).unwrap();
    let log = c.layout().common.join(LOG);
    let lock = c.layout().common.join("refs/stash.lock");
    let older = stack.bytes.split_inclusive(|&b| b == b'\n').next().unwrap();
    let pending = format!("{}\n", stack.entries[1].key.oid);
    fs::write(&lock, &pending).unwrap();
    fs::write(&log, older).unwrap();
    drop(c);

    let reopened = Checkout::open(dir).unwrap();
    let now = snapshot::read_for_index(&reopened).unwrap().version;
    assert!(matches!(stash::list(&reopened, &now), Err(Changed)));
    assert!(matches!(
        stash::preview(&reopened, &now, &action),
        Err(Changed)
    ));
    assert_eq!(
        stash::run(&reopened, &now, &action, &plan.evidence),
        Err(Changed)
    );
    assert_eq!(fs::read(&log).unwrap(), older);
    assert_eq!(fs::read_to_string(&lock).unwrap(), pending);
    assert_eq!(git(dir, &["rev-parse", "refs/stash"], b""), key.oid);
    git(dir, &["branch", "rescue", &key.oid], b"");
    assert_eq!(git(dir, &["rev-parse", "rescue"], b""), key.oid);
}
