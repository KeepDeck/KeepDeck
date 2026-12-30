use super::super::{tests::peer, Access};
use super::*;
use crate::support::{self, git};
use std::fs;
use std::path::Path;
use std::sync::atomic::Ordering;

mod publish;

const MAIN: &str = "refs/remotes/origin/main";
const HEAD: &str = "refs/remotes/origin/HEAD";
const OLD: &str = "refs/remotes/origin/old";

fn init(dir: &Path, format: &str) -> (Checkout, String) {
    git(dir, &["init", "-qb", "main", format], b"");
    let tree = support::tree(dir, &[]);
    let old = git(dir, &["commit-tree", &tree, "-m", "local"], b"");
    git(dir, &["update-ref", "HEAD", &old], b"");
    git(
        dir,
        &[
            "remote",
            "add",
            "origin",
            "https://example.invalid/team/project",
        ],
        b"",
    );
    git(dir, &["update-ref", MAIN, &old], b"");
    git(dir, &["symbolic-ref", HEAD, MAIN], b"");
    (Checkout::open(dir).unwrap(), old)
}

fn server(dir: &Path, format: &str) -> String {
    git(dir, &["init", "--bare", "-qb", "main", format], b"");
    let tree = support::tree(dir, &[]);
    let id = git(dir, &["commit-tree", &tree, "-m", "remote"], b"");
    git(dir, &["update-ref", "refs/heads/main", &id], b"");
    id
}

fn plan(checkout: &Checkout) -> Contact {
    Contact::plan(checkout, "origin", Direction::Fetch, Access::Anonymous).unwrap()
}

fn fetch(checkout: &Checkout, dir: &Path, prune: bool) -> Result<Prepared, Error> {
    plan(checkout).prepare(checkout, prune, &AtomicBool::new(false), |_, client| {
        Ok(peer(client, dir))
    })
}

#[test]
fn fresh_heads_only_and_exact_optional_prune_leave_the_checkout_untouched() {
    for format in ["--object-format=sha1", "--object-format=sha256"] {
        let local = tempfile::tempdir().unwrap();
        let dir = local.path();
        let (checkout, old) = init(dir, format);
        git(dir, &["update-ref", OLD, &old], b"");
        fs::write(dir.join("file"), b"staged").unwrap();
        git(dir, &["add", "file"], b"");
        fs::write(dir.join("file"), b"working").unwrap();
        let before = || {
            (
                git(dir, &["for-each-ref"], b""),
                git(
                    dir,
                    &["cat-file", "--batch-all-objects", "--batch-check"],
                    b"",
                ),
                fs::read(dir.join(".git/index")).unwrap(),
                fs::read(dir.join(".git/HEAD")).unwrap(),
                fs::read(dir.join("file")).unwrap(),
            )
        };
        let original = before();
        let remote = tempfile::tempdir().unwrap();
        let repo = remote.path();
        let id = server(repo, format);
        for name in [
            "refs/heads/nested/new",
            "refs/tags/v1",
            "refs/archive/refs/heads/extra",
        ] {
            git(repo, &["update-ref", name, &id], b"");
        }
        let first = fetch(&checkout, repo, false).unwrap();
        assert_eq!(first.heads(), 2);
        let rows = first.changes();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].reference, MAIN);
        assert_eq!(rows[0].old.as_ref(), Some(&old));
        assert_eq!(rows[0].new.as_ref(), Some(&id));
        assert_eq!(rows[1].reference, "refs/remotes/origin/nested/new");
        assert!(rows[1].old.is_none());
        assert_eq!(rows[1].new.as_ref(), Some(&id));
        let path = first.scratch.root().to_owned();
        assert!(!path.join("FETCH_HEAD").exists());
        git(repo, &["update-ref", "-d", "refs/heads/nested/new"], b"");
        let second = fetch(&checkout, repo, true).unwrap();
        assert_eq!(second.heads(), 1);
        assert_eq!(second.changes().len(), 2);
        let removed = &second.changes()[1];
        assert_eq!(removed.reference, OLD);
        assert_eq!(removed.old.as_ref(), Some(&old));
        assert!(removed.new.is_none());
        assert_eq!(first.heads(), 2);
        drop(first);
        assert!(!path.exists());
        assert_eq!(original, before());
        assert!(!dir.join(".git/FETCH_HEAD").exists());
    }
}

#[test]
fn empty_visibility_and_a_symbolic_default_are_not_authority_to_prune() {
    let local = tempfile::tempdir().unwrap();
    let (checkout, _) = init(local.path(), "--object-format=sha1");
    let remote = tempfile::tempdir().unwrap();
    let repo = remote.path();
    let id = server(repo, "--object-format=sha1");
    git(repo, &["update-ref", "-d", "refs/heads/main"], b"");
    assert_eq!(fetch(&checkout, repo, false).unwrap().heads(), 0);
    assert_eq!(fetch(&checkout, repo, true).err(), Some(Unsupported));
    git(repo, &["update-ref", "refs/heads/other", &id], b"");
    assert_eq!(fetch(&checkout, repo, true).err(), Some(PruneHead));
    assert_eq!(fetch(&checkout, repo, false).unwrap().changes().len(), 1);
    assert_eq!(git(local.path(), &["symbolic-ref", HEAD], b""), MAIN);
    git(
        local.path(),
        &[
            "symbolic-ref",
            "refs/remotes/origin/other",
            "refs/heads/missing",
        ],
        b"",
    );
    assert_eq!(fetch(&checkout, repo, false).err(), Some(Unsupported));
}

#[test]
fn push_stale_and_cancelled_contacts_cannot_start_a_fetch() {
    let local = tempfile::tempdir().unwrap();
    let dir = local.path();
    let (checkout, _) = init(dir, "--object-format=sha1");
    let reject = |contact: Contact, cancelled| {
        contact
            .prepare(&checkout, false, &AtomicBool::new(cancelled), |_, _| {
                panic!("unexpected transport")
            })
            .err()
    };
    let push = Contact::plan(&checkout, "origin", Direction::Push, Access::Anonymous).unwrap();
    assert_eq!(reject(push, false), Some(Unsupported));
    assert_eq!(reject(plan(&checkout), true), Some(Cancelled));
    let stale = plan(&checkout);
    git(
        dir,
        &[
            "remote",
            "set-url",
            "origin",
            "https://elsewhere.invalid/team/project",
        ],
        b"",
    );
    assert_eq!(reject(stale, false), Some(Changed));
}

#[test]
fn invalid_objects_and_missing_servers_leave_no_plan_or_scratch() {
    let local = tempfile::tempdir().unwrap();
    let (checkout, _) = init(local.path(), "--object-format=sha1");
    let remote = tempfile::tempdir().unwrap();
    let repo = remote.path();
    assert_eq!(fetch(&checkout, repo, true).err(), Some(Failed));
    server(repo, "--object-format=sha1");
    let tree = support::tree(repo, &[]);
    let raw =
        format!("tree {tree}\ncommitter Fixture <a@example.invalid> 1700000000 +0000\n\ninvalid\n");
    let bad = git(
        repo,
        &[
            "hash-object",
            "--literally",
            "-t",
            "commit",
            "-w",
            "--stdin",
        ],
        raw.as_bytes(),
    );
    git(repo, &["update-ref", "refs/heads/main", &bad], b"");
    let mut created = None;
    let result = plan(&checkout).prepare(&checkout, true, &AtomicBool::new(false), |_, client| {
        created = Some(client.root().to_owned());
        Ok(peer(client, repo))
    });
    assert_eq!(result.err(), Some(Failed));
    assert!(!created.unwrap().exists());
}

#[test]
fn file_limit_constrains_index_pack_without_changing_parent_or_other_commands() {
    use rustix::process::{getrlimit, Resource};
    let remote = tempfile::tempdir().unwrap();
    let repo = remote.path();
    server(repo, "--object-format=sha1");
    let payload: Vec<u8> = (0..4096u32).flat_map(u32::to_le_bytes).collect();
    let blob = git(repo, &["hash-object", "-w", "--stdin"], &payload);
    let tree = support::tree(repo, &[("100644 blob", &blob, b"file")]);
    let tip = git(repo, &["commit-tree", &tree, "-m", "big"], b"");
    git(repo, &["update-ref", "refs/heads/main", &tip], b"");
    let flag = AtomicBool::new(false);
    let parent = getrlimit(Resource::Fsize);
    let client = Scratch::new(40, &flag).unwrap();
    assert!(receive::transfer(
        peer(&client, repo),
        2048,
        &flag,
        Instant::now() + crate::cmd::GIT_TIMEOUT
    )
    .is_err());
    assert_eq!(getrlimit(Resource::Fsize), parent);
    assert!(!client.root().join("refs/kd/in/main").exists());
    assert!(fs::read_dir(client.root().join("objects/pack"))
        .unwrap()
        .any(|entry| entry.unwrap().metadata().unwrap().len() == 2048));
    let fresh = Scratch::new(40, &flag).unwrap();
    let tips = receive::heads(
        &fresh,
        peer(&fresh, repo),
        40,
        &flag,
        Instant::now() + crate::cmd::GIT_TIMEOUT,
    )
    .unwrap();
    assert_eq!(tips["main"], tip);
}

#[test]
fn fetch_keeps_exact_packed_source_names_or_refuses_before_prune() {
    let local = tempfile::tempdir().unwrap();
    let (checkout, old) = init(local.path(), "--object-format=sha1");
    let remote = tempfile::tempdir().unwrap();
    let repo = remote.path();
    let tip = server(repo, "--object-format=sha1");
    git(repo, &["config", "core.precomposeunicode", "false"], b"");
    git(local.path(), &["config", "core.precomposeunicode", "false"], b"");
    let name = "cafe\u{301}";
    fs::write(repo.join("packed-refs"), format!("{tip} refs/heads/{name}\n")).unwrap();
    let first = fetch(&checkout, repo, true).unwrap();
    assert_eq!(first.incoming().get(&format!("refs/heads/{name}")), Some(&tip));
    assert!(!first.scratch.root().join("FETCH_HEAD").exists());
    fs::write(repo.join("packed-refs"), format!(
        "{tip} refs/heads/Feature/ui\n{tip} refs/heads/feature/api\n"
    )).unwrap();
    assert_eq!(fetch(&checkout, repo, true).err(), Some(Unsupported));
    assert_eq!(git(local.path(), &["rev-parse", MAIN], b""), old);
    assert!(!local.path().join(".git/FETCH_HEAD").exists());
}

#[test]
fn the_combined_plan_rejects_aliases_and_limits_names_and_deletions_together() {
    let oid = "a".repeat(40);
    let incoming = Tips::from([("topic".to_string(), oid.clone())]);
    for name in ["Topic", "topic/child", "Topic/child"] {
        let local = Local {
            direct: Tips::from([(format!("refs/remotes/origin/{name}"), oid.clone())]),
            head: None,
        };
        assert_eq!(
            local.changes("origin", &incoming, true).err(),
            Some(Unsupported)
        );
    }
    let local = |n, pad: usize| Local {
        direct: (0..n)
            .map(|i| {
                (
                    format!("refs/remotes/origin/old-{i}{}", "a".repeat(pad)),
                    oid.clone(),
                )
            })
            .collect(),
        head: None,
    };
    let many = local(MAX_REFS, 0);
    assert_eq!(many.changes("origin", &incoming, false).unwrap().len(), 1);
    assert_eq!(many.changes("origin", &incoming, true).err(), Some(Limit));
    let wide = local(2048, 200);
    let new = (0..2048)
        .map(|i| (format!("new-{i}{}", "b".repeat(200)), oid.clone()))
        .collect();
    assert_eq!(wide.changes("origin", &new, true).err(), Some(Limit));
}

#[test]
fn cancelling_a_live_upload_discards_only_its_scratch() {
    use std::{thread, time::Duration};
    let local = tempfile::tempdir().unwrap();
    let (checkout, old) = init(local.path(), "--object-format=sha1");
    let remote = tempfile::tempdir().unwrap();
    let repo = remote.path();
    server(repo, "--object-format=sha1");
    // A test-only server blocks at pack creation, after negotiation.
    let config = repo.join("fixture-config");
    let started = repo.join("started");
    git(
        repo,
        &[
            "config",
            "--file",
            "fixture-config",
            "uploadpack.packObjectsHook",
            r#"wait_for_cancel() { touch "$PROBE"; exec sleep 60; }; wait_for_cancel"#,
        ],
        b"",
    );
    let cancelled = AtomicBool::new(false);
    let mut created = None;
    thread::scope(|scope| {
        let task = scope.spawn(|| {
            plan(&checkout).prepare(&checkout, true, &cancelled, |_, client| {
                created = Some(client.root().to_owned());
                let mut cmd = peer(client, repo);
                cmd.env("GIT_CONFIG_GLOBAL", &config).env("PROBE", &started);
                Ok(cmd)
            })
        });
        let until = Instant::now() + Duration::from_secs(8);
        while !started.exists() && !task.is_finished() && Instant::now() < until {
            thread::sleep(Duration::from_millis(5));
        }
        cancelled.store(true, Ordering::Release);
        assert!(started.exists());
        assert_eq!(task.join().unwrap().err(), Some(Cancelled));
    });
    assert!(!created.unwrap().exists());
    assert_eq!(git(local.path(), &["rev-parse", MAIN], b""), old);
}
