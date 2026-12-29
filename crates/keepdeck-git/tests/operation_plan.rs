#![cfg(unix)]
mod support;

use keepdeck_git::{
    checkout::Checkout,
    operation::{
        control::Error,
        plan::{preview, Entry, Kind, Relation},
        remote::connection::{
            push::{BranchError, Error as PushError, History},
            Error as ContactError,
        },
    },
    snapshot,
};
use std::fs;
use std::path::Path;
use std::sync::atomic::AtomicBool;
use support::git;

fn version(c: &Checkout) -> String {
    snapshot::read(c, true).unwrap().version
}

fn commit(repo: &Path, subject: &str, parents: &[&str]) -> String {
    let tree = support::tree(repo, &[]);
    let mut args = vec!["commit-tree", &tree];
    for parent in parents {
        args.extend(["-p", parent]);
    }
    git(repo, &args, subject.as_bytes())
}

fn setup() -> (tempfile::TempDir, Checkout, String) {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path();
    git(repo, &["init", "-q", "-b", "main"], b"");
    let base = commit(repo, "root", &[]);
    git(repo, &["reset", "-q", "--hard", &base], b"");
    let c = Checkout::open(repo).unwrap();
    (dir, c, base)
}

#[test]
fn current_fast_forward_and_divergence_show_the_right_commits_without_writes() {
    let (dir, c, base) = setup();
    let repo = dir.path();
    let first = commit(repo, "первая", &[&base]);
    let tip = commit(repo, "second\n\nbody", &[&first]);
    let side = "refs/heads/topic/side";
    git(repo, &["update-ref", side, &tip], b"");
    let v = version(&c);
    let incoming = vec![
        Entry {
            oid: first.clone(),
            subject: "первая".into(),
        },
        Entry {
            oid: tip.clone(),
            subject: "second".into(),
        },
    ];
    for kind in [Kind::Merge, Kind::Rebase] {
        let plan = preview(&c, &v, kind, &tip, Some(side)).unwrap();
        assert_eq!(plan.head, base);
        assert_eq!(plan.target, tip);
        assert_eq!(plan.branch, "main");
        assert_eq!(plan.relation, Relation::FastForward);
        assert_eq!(plan.commits, incoming);
        assert!(!plan.published);
        assert_eq!(
            preview(&c, &v, kind, &base, None).unwrap().relation,
            Relation::Current
        );
    }

    let a = commit(repo, "local 1", &[&base]);
    let b = commit(repo, "local 2", &[&a]);
    git(repo, &["update-ref", "refs/heads/main", &b], b"");
    let remote = "refs/remotes/origin/other";
    git(repo, &["update-ref", remote, &tip], b"");
    let v = version(&c);
    let current = preview(&c, &v, Kind::Rebase, &base, None).unwrap();
    assert_eq!(current.relation, Relation::Current);
    assert!(current.commits.is_empty());
    let merge = preview(&c, &v, Kind::Merge, &tip, Some(remote)).unwrap();
    assert_eq!(merge.relation, Relation::Diverged);
    assert_eq!(merge.commits, incoming);
    let rebase = preview(&c, &v, Kind::Rebase, &tip, None).unwrap();
    assert_eq!(rebase.relation, Relation::Diverged);
    assert_eq!(
        rebase.commits,
        [
            Entry {
                oid: a.clone(),
                subject: "local 1".into()
            },
            Entry {
                oid: b.clone(),
                subject: "local 2".into()
            },
        ]
    );
    assert!(!rebase.published);

    // A different remote branch contains only the first commit to replay.
    let published = commit(repo, "remote", &[&a]);
    git(repo, &["update-ref", remote, &published], b"");
    assert_eq!(
        preview(&c, &v, Kind::Rebase, &tip, None),
        Err(Error::Changed)
    );
    let before = version(&c);
    let index = fs::read(repo.join(".git/index")).unwrap();
    let refs = git(repo, &["show-ref"], b"");
    assert!(
        preview(&c, &before, Kind::Rebase, &tip, None)
            .unwrap()
            .published
    );
    assert_eq!(version(&c), before);
    assert_eq!(fs::read(repo.join(".git/index")).unwrap(), index);
    assert_eq!(git(repo, &["show-ref"], b""), refs);
    assert!(!repo.join(".git/index.lock").exists());
    assert!(!repo.join(".git/rebase-merge").exists());
}

#[test]
fn pins_the_exact_visible_commit_and_direct_branch_across_refreshes() {
    let (dir, c, base) = setup();
    let repo = dir.path();
    let target = commit(repo, "topic", &[&base]);
    let next = commit(repo, "descendant", &[&target]);
    git(repo, &["update-ref", "refs/hidden/secret", &next], b"");
    let read =
        |id: &str, reference: Option<&str>| preview(&c, &version(&c), Kind::Merge, id, reference);
    assert_eq!(read(&target, None), Err(Error::Unsupported));
    git(repo, &["tag", "-am", "release", "v1", &next], b"");
    assert_eq!(read(&target, None).unwrap().commits.len(), 1);
    let tag = git(repo, &["rev-parse", "refs/tags/v1"], b"");
    assert_eq!(read(&tag, None), Err(Error::Unsupported));
    assert_eq!(read(&next, Some("refs/tags/v1")), Err(Error::Unsupported));
    for invalid in [
        "HEAD",
        "--all",
        &target[..10],
        &"0".repeat(40),
        &"A".repeat(40),
    ] {
        assert_eq!(read(invalid, None), Err(Error::Unsupported));
    }
    let side = "refs/heads/side";
    git(repo, &["update-ref", side, &target], b"");
    git(
        repo,
        &["symbolic-ref", "refs/remotes/origin/HEAD", side],
        b"",
    );
    assert_eq!(
        read(&target, Some("refs/remotes/origin/HEAD")),
        Err(Error::Unsupported)
    );
    let old = version(&c);
    git(repo, &["update-ref", side, &next], b"");
    assert_eq!(
        preview(&c, &old, Kind::Merge, &target, Some(side)),
        Err(Error::Changed)
    );
    assert_eq!(read(&target, Some(side)), Err(Error::Changed));
    assert_eq!(read(&target, Some("side")), Err(Error::Unsupported));
    fs::write(repo.join("local"), "untouched").unwrap();
    assert_eq!(read(&next, None), Err(Error::Dirty));
    fs::remove_file(repo.join("local")).unwrap();
    git(repo, &["checkout", "-q", "--detach"], b"");
    assert_eq!(read(&next, None), Err(Error::Unsupported));
}

#[test]
fn refuses_missing_or_ambiguous_bases_and_non_linear_replay() {
    let (dir, c, root) = setup();
    let repo = dir.path();
    let a = commit(repo, "a", &[&root]);
    let b = commit(repo, "b", &[&root]);
    let head = commit(repo, "merge", &[&a, &b]);
    git(repo, &["update-ref", "refs/heads/main", &head], b"");
    let check = |target: &str, kind| {
        git(repo, &["update-ref", "refs/heads/topic", target], b"");
        preview(&c, &version(&c), kind, target, None)
    };
    let other = commit(repo, "unrelated", &[]);
    assert_eq!(check(&other, Kind::Merge), Err(Error::Unsupported));
    let crossed = commit(repo, "cross", &[&b, &a]);
    assert_eq!(check(&crossed, Kind::Merge), Err(Error::Unsupported));
    let linear = commit(repo, "topic", &[&root]);
    assert_eq!(check(&linear, Kind::Rebase), Err(Error::Unsupported));
    assert_eq!(
        check(&linear, Kind::Merge).unwrap().relation,
        Relation::Diverged
    );
    fs::write(repo.join(".git/shallow"), format!("{root}\n")).unwrap();
    assert_eq!(check(&linear, Kind::Merge), Err(Error::Unsupported));
    fs::remove_file(repo.join(".git/shallow")).unwrap();
    fs::write(repo.join(".git/MERGE_HEAD"), format!("{linear}\n")).unwrap();
    assert_eq!(check(&linear, Kind::Merge), Err(Error::Busy));
}

#[test]
fn push_comparison_pins_both_sides_and_requires_visible_unmodified_history() {
    let (dir, c, base) = setup();
    let repo = dir.path();
    let local = commit(repo, "local", &[&base]);
    let remote = commit(repo, "peer", &[&base]);
    git(repo, &["update-ref", "refs/heads/topic", &local], b"");
    let cancelled = AtomicBool::new(false);
    let read = |old: &str| History::read(&c, &version(&c), "topic", &local, Some(old), &cancelled);
    for unavailable in [&"1".repeat(40), &remote] {
        assert_eq!(
            read(unavailable),
            Err(BranchError::NeedFetch(unavailable.clone()))
        );
    }
    let stale = version(&c);
    git(
        repo,
        &["update-ref", "refs/remotes/team/fork/main", &remote],
        b"",
    );
    let changed = BranchError::Push(PushError::Contact(ContactError::Changed));
    assert_eq!(
        History::read(&c, &stale, "topic", &local, None, &cancelled),
        Err(changed.clone())
    );
    assert_eq!(
        History::read(&c, &version(&c), "main", &local, None, &cancelled),
        Err(changed)
    );
    assert_eq!(
        read(&local),
        Err(BranchError::Push(PushError::AlreadyCurrent))
    );
    let ff = read(&base).unwrap();
    assert_eq!((ff.outgoing_total, ff.lost_total), (1, 0));
    let comparison = read(&remote).unwrap();
    assert_eq!(comparison.before.as_ref(), Some(&remote));
    assert_eq!((comparison.outgoing_total, comparison.lost_total), (1, 1));
    assert_eq!(comparison.outgoing[0].oid, local);
    assert_eq!(comparison.lost[0].oid, remote);
    let unsupported = BranchError::Push(PushError::Contact(ContactError::Unsupported));
    for path in ["shallow", "info/grafts"] {
        let path = repo.join(".git").join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, format!("{remote}\n")).unwrap();
        assert_eq!(read(&remote), Err(unsupported.clone()));
        fs::remove_file(path).unwrap();
    }
    git(repo, &["replace", &remote, &local], b"");
    assert_eq!(read(&remote), Err(unsupported));
}

#[test]
fn oversized_preview_is_refused_instead_of_showing_a_partial_list() {
    let (dir, c, base) = setup();
    let repo = dir.path();
    let target = commit(repo, &"x".repeat(1024 * 1024), &[&base]);
    git(repo, &["update-ref", "refs/heads/large", &target], b"");
    assert_eq!(
        preview(&c, &version(&c), Kind::Merge, &target, None),
        Err(Error::Unsupported)
    );
    let mut stream = String::new();
    for i in 0..257 {
        stream.push_str("commit refs/heads/long\ncommitter Test <test@example.invalid> 1700000000 +0000\ndata 4\nitem\n");
        if i == 0 {
            stream.push_str(&format!("from {base}\n"));
        }
        stream.push('\n');
    }
    git(repo, &["fast-import", "--quiet"], stream.as_bytes());
    let tip = git(repo, &["rev-parse", "long"], b"");
    let parent = git(repo, &["rev-parse", "long^"], b"");
    let v = version(&c);
    assert_eq!(
        preview(&c, &v, Kind::Merge, &parent, None)
            .unwrap()
            .commits
            .len(),
        256
    );
    assert_eq!(
        preview(&c, &v, Kind::Merge, &tip, None),
        Err(Error::Unsupported)
    );

    let cancelled = AtomicBool::new(false);
    let new = History::read(&c, &v, "long", &tip, None, &cancelled).unwrap();
    assert_eq!((new.outgoing_total, new.outgoing.len()), (258, 256));
    assert_eq!(new.outgoing.last().unwrap().oid, tip);
    let rewind = History::read(&c, &v, "main", &base, Some(&tip), &cancelled).unwrap();
    assert_eq!((rewind.lost_total, rewind.lost.len()), (257, 256));
    assert_eq!(rewind.lost.last().unwrap().oid, tip);
}
