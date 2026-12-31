//! Integration tests for the repo helpers around HEAD — a real `git` against
//! throwaway repositories in the states a changes view meets: unborn,
//! on a branch, detached.

mod support;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use keepdeck_git::repo;

static COUNTER: AtomicU64 = AtomicU64::new(0);

fn unique_dir(label: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "keepdeck-git-{label}-{}-{nanos}-{n}",
        std::process::id()
    ));
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn git(dir: &Path, args: &[&str]) {
    support::git(dir, args, b"");
}

/// `git init` and nothing else: HEAD names a branch no commit sits behind.
fn init_unborn() -> PathBuf {
    let dir = unique_dir("unborn");
    git(&dir, &["init", "-q", "-b", "main"]);
    git(&dir, &["config", "user.email", "test@keepdeck.ai"]);
    git(&dir, &["config", "user.name", "KeepDeck Test"]);
    // The machine's global excludes must not reach into the stand.
    git(&dir, &["config", "core.excludesfile", ""]);
    dir
}

fn commit_readme(dir: &Path) {
    fs::write(dir.join("README.md"), "hello\n").unwrap();
    git(dir, &["add", "."]);
    git(dir, &["commit", "-q", "-m", "init"]);
}

#[test]
fn an_unborn_branch_has_a_name_and_no_commit() {
    let dir = init_unborn();

    assert_eq!(repo::current_branch(&dir).unwrap().as_deref(), Some("main"));
    assert_eq!(repo::head_commit(&dir).unwrap(), None);
    assert!(repo::list_branches(&dir).unwrap().is_empty());
    // The strict resolver still refuses: for a caller naming a revision, an
    // absent one is an error.
    assert!(repo::resolve_commit(&dir, "HEAD").is_err());

    fs::remove_dir_all(&dir).ok();
}

#[test]
fn the_branch_listing_stops_at_its_cap_in_refname_order() {
    let dir = init_unborn();
    commit_readme(&dir);
    git(&dir, &["branch", "a-first"]);
    git(&dir, &["branch", "b-second"]);
    git(&dir, &["branch", "c-third"]);

    let all = repo::list_branches(&dir).unwrap();
    assert_eq!(all, vec!["a-first", "b-second", "c-third", "main"]);
    let capped = repo::list_branches_up_to(&dir, 2).unwrap();
    assert_eq!(capped, vec!["a-first", "b-second"]);

    fs::remove_dir_all(&dir).ok();
}

#[cfg(unix)]
#[test]
fn build_batches_keep_forced_files_and_recheck_ignores_for_each_worktree() {
    use keepdeck_git::repo::watch::Filter;
    use std::sync::{mpsc, Arc};
    use std::time::Duration;

    let temp = tempfile::tempdir().unwrap();
    let main = temp.path().canonicalize().unwrap();
    git(&main, &["init", "-qb", "main"]);
    // Both workers inherit the process configuration outside support::git.
    git(&main, &["config", "core.excludesFile", ""]);
    fs::write(main.join(".gitignore"), "target/\n").unwrap();
    commit_readme(&main);
    let other = tempfile::tempdir().unwrap();
    let side = other.path().canonicalize().unwrap();
    git(
        &main,
        &["worktree", "add", "-qb", "side", side.to_str().unwrap()],
    );
    let open = |path: &Path| {
        let dirs = keepdeck_git::layout::discover(path).unwrap();
        fs::create_dir_all(path.join("target/sub")).unwrap();
        Filter::open(path, &dirs.private, &dirs.common).unwrap()
    };
    let a = open(&main);
    let b = open(&side);
    let layout = keepdeck_git::layout::discover(&side).unwrap();
    assert!(Filter::open(&side.join("target"), &layout.private, &layout.common).is_none());
    let duplicate = open(&main);
    let (tx, rx) = mpsc::channel();
    let signal = |id| {
        let tx = tx.clone();
        let callback: Arc<dyn Fn(bool) + Send + Sync> = Arc::new(move |lost| {
            let _ = tx.send((id, lost));
        });
        callback
    };
    let primary = signal(1);
    let linked = signal(2);
    let stale = signal(3);
    type Callback = Arc<dyn Fn(bool) + Send + Sync>;
    let batch = |worker: &Filter, root: &Path, cb: &Callback, paths: [&str; 2]| {
        let before = keepdeck_git::spawns();
        for path in paths {
            assert!(worker.defer(&root.join(path), cb));
        }
        assert_eq!(keepdeck_git::spawns(), before);
    };
    for path in ["", "target", "target/.gitignore", "target/é", "../escape/x"] {
        assert!(!a.defer(&main.join(path), &primary));
    }
    let kept = "target/sub/kept";
    let noise = "target/build";
    batch(&a, &main, &primary, [noise, kept]);
    assert!(rx.recv_timeout(Duration::from_secs(1)).is_err());
    fs::write(main.join(kept), "kept").unwrap();
    git(&main, &["add", "-f", kept]);
    batch(&duplicate, &main, &stale, [kept, noise]);
    drop(stale);
    drop(duplicate);
    batch(&b, &side, &linked, [kept, noise]);
    for paths in [[noise, kept], [kept, noise], [noise, "target/sub"]] {
        batch(&a, &main, &primary, paths);
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap(), (1, false));
        fs::remove_file(main.join(kept)).ok();
    }
    // The forced entry does not make its ignored siblings visible.
    batch(&a, &main, &primary, [noise, "target/sub/kept.o"]);
    assert!(rx.recv_timeout(Duration::from_secs(1)).is_err());
    git(&main, &["config", "core.excludesFile", "target/rules"]);
    fs::write(main.join("visible.txt"), "outside the ignored tree").unwrap();
    let visible = || {
        !support::git(&main, &["status", "--porcelain", "--", "visible.txt"], b"").is_empty()
    };
    assert!(visible());
    fs::write(main.join("target/rules"), "visible.txt\n").unwrap();
    assert!(!visible());
    batch(&a, &main, &primary, [noise, "target/rules"]);
    assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap(), (1, false));
    git(&main, &["config", "core.excludesFile", ""]);
    fs::write(side.join(".gitignore"), "").unwrap();
    batch(&b, &side, &linked, [kept, noise]);
    assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap(), (2, false));
}

#[test]
fn reading_head_does_not_fetch_a_promised_commit() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    git(dir, &["init", "-q", "-b", "main", "origin"]);
    let origin = dir.join("origin");
    let tree = support::tree(&origin, &[]);
    let seed = support::git(&origin, &["commit-tree", &tree], b"seed");
    git(&origin, &["update-ref", "HEAD", &seed]);
    git(&origin, &["config", "uploadpack.allowFilter", "true"]);
    git(dir, &["clone", "-q", "--no-local", "origin", "copy"]);
    let copy = dir.join("copy");
    git(&copy, &["config", "core.repositoryFormatVersion", "1"]);
    git(&copy, &["config", "extensions.partialClone", "origin"]);
    git(&copy, &["config", "remote.origin.promisor", "true"]);
    git(
        &copy,
        &["config", "remote.origin.partialCloneFilter", "blob:none"],
    );
    // Keep the ref and a reachable local remote, but remove the local objects.
    let objects = copy.join(".git/objects");
    fs::rename(&objects, dir.join("held")).unwrap();
    fs::create_dir(&objects).unwrap();

    assert!(repo::head_commit(&copy).is_err());
    assert!(fs::read_dir(objects).unwrap().next().is_none());
}

#[test]
fn a_missing_commit_object_does_not_make_the_repository_unborn() {
    let dir = init_unborn();
    commit_readme(&dir);
    let head = repo::head_commit(&dir).unwrap().unwrap();
    let object = dir.join(".git/objects").join(&head[..2]).join(&head[2..]);
    fs::rename(object, dir.join("held")).unwrap();
    assert!(repo::head_commit(&dir).is_err());
    fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_branch_and_a_detached_head_read_as_themselves() {
    let dir = init_unborn();
    commit_readme(&dir);

    assert_eq!(repo::current_branch(&dir).unwrap().as_deref(), Some("main"));
    let head = repo::head_commit(&dir).unwrap().expect("a commit behind HEAD");
    assert_eq!(head, repo::resolve_commit(&dir, "HEAD").unwrap());

    git(&dir, &["checkout", "-q", "--detach"]);
    assert_eq!(repo::current_branch(&dir).unwrap(), None);
    assert_eq!(repo::head_commit(&dir).unwrap().as_deref(), Some(head.as_str()));

    fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_ref_is_created_where_none_is_and_never_moved_once_there() {
    let dir = init_unborn();
    commit_readme(&dir);
    let first = repo::resolve_commit(&dir, "HEAD").unwrap();
    git(&dir, &["commit", "-q", "--allow-empty", "-m", "next"]);
    let next = repo::resolve_commit(&dir, "HEAD").unwrap();

    repo::create_ref(&dir, "refs/tags/kept", &first).expect("created");
    assert_eq!(repo::resolve_commit(&dir, "refs/tags/kept").unwrap(), first);

    assert!(repo::create_ref(&dir, "refs/tags/kept", &next).is_err());
    assert_eq!(repo::resolve_commit(&dir, "refs/tags/kept").unwrap(), first);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn the_reference_snapshot_distinguishes_same_named_tags_tracking_and_local_heads() {
    for format in ["sha1", "sha256"] {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        git(dir, &["init", "-q", "-b", "main", &format!("--object-format={format}")]);
        assert!(keepdeck_git::refs::read(dir).unwrap().is_empty());
        git(dir, &["config", "user.email", "test@example.invalid"]);
        git(dir, &["config", "user.name", "Ref test"]);
        commit_readme(dir);
        git(dir, &["remote", "add", "origin", "."]);
        git(dir, &["update-ref", "refs/remotes/origin/main", "HEAD"]);
        git(dir, &["branch", "--set-upstream-to=origin/main", "main"]);
        git(dir, &["symbolic-ref", "refs/remotes/origin/HEAD", "refs/remotes/origin/main"]);
        git(dir, &["tag", "-a", "main", "-m", "annotated"]);
        git(dir, &["update-ref", "refs/private/hidden", "HEAD"]);
        let refs = keepdeck_git::refs::read(dir).unwrap();
        assert_eq!(refs.len(), 4);
        assert_eq!(refs[0].name, b"refs/heads/main");
        assert_eq!(refs[0].upstream.as_deref(), Some(&b"refs/remotes/origin/main"[..]));
        assert_eq!(refs[1].name, b"refs/remotes/origin/HEAD");
        assert_eq!(refs[1].symbolic.as_deref(), Some(&b"refs/remotes/origin/main"[..]));
        assert_eq!(refs[2].name, b"refs/remotes/origin/main");
        assert_eq!(refs[0].oid, refs[2].oid);
        assert_eq!(refs[0].oid.len(), if format == "sha1" { 40 } else { 64 });
        assert_eq!(refs[3].name, b"refs/tags/main");
        assert_ne!(refs[3].oid, refs[0].oid);
        assert!(refs.iter().all(|r| r.commit.as_ref() == Some(&refs[0].oid)));
        git(dir, &["commit", "-q", "--allow-empty", "-m", "branch advanced"]);
        let tip = repo::resolve_commit(dir, "HEAD").unwrap();
        git(dir, &["checkout", "-q", "--detach", "refs/tags/main"]);
        assert_ne!(repo::resolve_commit(dir, "HEAD").unwrap(), tip);
        let choices = repo::list_branches(dir).unwrap();
        assert_eq!(choices.len(), 1);
        assert_eq!(repo::resolve_commit(dir, &choices[0]).unwrap(), tip);
        assert_eq!(
            repo::local_branch_ref(dir, &choices[0]).unwrap().as_deref(),
            Some("refs/heads/main")
        );
        assert!(repo::list_branches_up_to(dir, 0).unwrap().is_empty());
        git(dir, &["update-ref", "-d", "refs/remotes/origin/main"]);
        let removed = keepdeck_git::refs::read(dir).unwrap();
        assert_eq!(removed[0].upstream, refs[0].upstream);
    }
}

#[test]
fn tag_dates_use_the_direct_creator_without_dating_branches_or_trees() {
    for format in ["sha1", "sha256"] {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        git(
            dir,
            &[
                "init",
                "-q",
                "-b",
                "main",
                &format!("--object-format={format}"),
            ],
        );
        support::git(
            dir,
            &["fast-import", "--quiet"],
            b"commit refs/heads/main\nauthor Test <a@example.invalid> 1600000000 +0000\n\
              committer Test <c@example.invalid> 1700000000 +0000\ndata 0\n\n\
              tag release/annotated\nfrom refs/heads/main\n\
              tagger Test <t@example.invalid> 1700000123 +0000\ndata 0\n\n",
        );
        git(dir, &["tag", "release/light"]);
        git(dir, &["tag", "tree", "HEAD^{tree}"]);
        let refs = keepdeck_git::refs::read(dir).unwrap();
        let date = |name: &str| {
            refs.iter()
                .find(|r| r.name == name.as_bytes())
                .unwrap()
                .tag_date
        };
        assert_eq!(date("refs/heads/main"), None);
        assert_eq!(date("refs/tags/release/annotated"), Some(1_700_000_123));
        assert_eq!(date("refs/tags/release/light"), Some(1_700_000_000));
        assert_eq!(date("refs/tags/tree"), None);
    }
}

#[test]
fn tags_keep_direct_targets_but_only_local_commits_decorate_history() {
    use keepdeck_git::refs::read;
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    git(dir, &["init", "-q", "-b", "main"]);
    commit_readme(dir);
    let head = repo::resolve_commit(dir, "HEAD").unwrap();
    git(dir, &["tag", "light"]);
    git(dir, &["tag", "-a", "inner", "-m", "inside"]);
    git(dir, &["tag", "-a", "outer", "inner", "-m", "outside"]);
    git(
        dir,
        &["tag", "-a", "tree", "HEAD^{tree}", "-m", "directory"],
    );
    git(dir, &["tag", "blob", "HEAD:README.md"]);
    let outer = support::git(dir, &["rev-parse", "refs/tags/outer"], b"");
    let other = support::git(dir, &["commit-tree", "HEAD^{tree}"], b"other");
    git(dir, &["tag", "-a", "unavailable", &other, "-m", "missing"]);
    git(dir, &["tag", "direct", &other]);

    // The local promisor can supply this commit. Snapshotting must not ask it.
    let origin = tempfile::tempdir().unwrap();
    git(
        dir,
        &[
            "clone",
            "-q",
            "--bare",
            "--no-local",
            ".",
            origin.path().to_str().unwrap(),
        ],
    );
    git(
        dir,
        &["remote", "add", "origin", origin.path().to_str().unwrap()],
    );
    git(dir, &["config", "core.repositoryFormatVersion", "1"]);
    git(dir, &["config", "extensions.partialClone", "origin"]);
    git(dir, &["config", "remote.origin.promisor", "true"]);
    let object = dir.join(".git/objects").join(&other[..2]).join(&other[2..]);
    let hidden = dir.join(".git/hidden");
    fs::rename(&object, &hidden).unwrap();

    let refs = read(dir).unwrap();
    let find = |name: &str| refs.iter().find(|r| r.name == name.as_bytes()).unwrap();
    for name in [
        "refs/heads/main",
        "refs/tags/light",
        "refs/tags/inner",
        "refs/tags/outer",
    ] {
        assert_eq!(find(name).commit.as_deref(), Some(head.as_str()));
    }
    assert_eq!(find("refs/tags/outer").oid, outer);
    assert_ne!(outer, head);
    for name in [
        "refs/tags/blob",
        "refs/tags/tree",
        "refs/tags/unavailable",
        "refs/tags/direct",
    ] {
        assert!(find(name).commit.is_none());
    }
    assert_eq!(find("refs/tags/direct").oid, other);
    assert_eq!(find("refs/tags/direct").tag_date, None);
    assert!(find("refs/tags/unavailable").tag_date.is_some());
    assert!(find("refs/tags/light").tag_date.is_some());
    assert!(find("refs/tags/tree").tag_date.is_some());
    let local = support::git(
        dir,
        &[
            "cat-file",
            "--batch-all-objects",
            "--batch-check=%(objectname)",
        ],
        b"",
    );
    assert!(!local.lines().any(|id| id == other));
    fs::rename(hidden, object).unwrap();
    let restored = read(dir).unwrap();
    let tag = restored
        .iter()
        .find(|r| r.name == b"refs/tags/unavailable")
        .unwrap();
    assert_eq!(tag.commit, Some(other));
}

#[cfg(unix)]
#[test]
fn thousands_of_tag_targets_share_one_peel_and_one_date_read_across_both_passes() {
    use keepdeck_git::{checkout::Checkout, snapshot, spawns};
    use std::fmt::Write;
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    git(dir, &["init", "-q", "-b", "main"]);
    let mut commits = String::new();
    for n in 0..2048 {
        writeln!(
            commits,
            "commit refs/heads/history\ncommitter Test <test@example.invalid> {} +0000\ndata 0\n",
            1_700_000_000 + n
        )
        .unwrap();
    }
    support::git(dir, &["fast-import", "--quiet"], commits.as_bytes());
    let checkout = Checkout::open(dir).unwrap();
    let start = spawns();
    let plain = snapshot::read(&checkout, true).unwrap();
    let baseline = spawns() - start;
    assert_eq!(plain.refs.unwrap().len(), 1);
    let history = support::git(dir, &["rev-list", "history"], b"");
    let mut packed = String::new();
    for (n, oid) in history.lines().enumerate() {
        for alias in 0..5 {
            writeln!(packed, "{oid} refs/tags/v{n:060}-{alias}").unwrap();
        }
    }
    fs::write(dir.join(".git/packed-refs"), &packed).unwrap();
    let start = spawns();
    let tagged = snapshot::read(&checkout, true).unwrap();
    assert_eq!(spawns() - start, baseline + 2);
    let refs = tagged.refs.unwrap();
    assert_eq!(refs.len(), 10_241);
    assert_eq!(refs[1].tag_date, Some(1_700_002_047));
    assert!(refs.iter().all(|r| r.commit.as_ref() == Some(&r.oid)));

    // One missing target forces a named date lookup exceeding 128 KiB.
    writeln!(packed, "{} refs/tags/z-missing", "a".repeat(40)).unwrap();
    fs::write(dir.join(".git/packed-refs"), packed).unwrap();
    let start = spawns();
    let available = keepdeck_git::refs::read(dir).unwrap();
    assert!(spawns() - start <= 8);
    assert_eq!(available.len(), refs.len() + 1);
    for (before, after) in refs.iter().zip(&available) {
        assert_eq!(before, after);
    }
    assert_eq!(available.last().unwrap().tag_date, None);
}
