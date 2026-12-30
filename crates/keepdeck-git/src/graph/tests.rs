use super::*;
use crate::support;
use std::process::Command;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

fn wait_for(cancel: &Cancel, ready: impl Fn(&State) -> bool) {
    let (state, _) = cancel
        .0
        .changed
        .wait_timeout_while(
            cancel.0.state.lock().unwrap(),
            Duration::from_secs(5),
            |s| !ready(s),
        )
        .unwrap();
    let done = ready(&state);
    drop(state);
    assert!(done);
}

fn shell(script: &str, input: Vec<u8>) -> Cursor {
    let mut command = Command::new("sh");
    command.args(["-c", script]);
    stream::start(command, vec![], input, 40, None).unwrap()
}

#[test]
fn cancel_interrupts_a_page_while_both_pipes_are_blocked() {
    // The child ignores TERM, never drains stdin and holds stdout open.
    // Wait until the consumer has taken its first row and needs lookahead.
    let mut cursor = shell(
        r#"trap '' TERM; printf '%040d\0\0a\0001\0first\0' 1; exec sleep 60"#,
        vec![b'x'; 4 * 1024 * 1024],
    );
    let cancel = cursor.cancel_handle();
    wait_for(&cancel, |s| s.rows.len() == 1);
    let read = std::thread::spawn(move || cursor.next_page(1));
    wait_for(&cancel, |s| s.rows.is_empty());
    cancel.cancel();
    assert!(matches!(read.join().unwrap(), Err(Error::Cancelled)));
    // end is published after reaping and joining the pipe workers.
    wait_for(&cancel, |s| s.end.is_some());
}

#[test]
fn dropping_a_full_queue_stops_the_producer_and_child() {
    let cursor = shell(
        r#"while :; do printf '%040d\0\0a\0001\0subject\0' 1 || exit; done"#,
        vec![],
    );
    let cancel = cursor.cancel_handle();
    wait_for(&cancel, |s| s.rows.len() == QUEUE);
    drop(cursor);
    wait_for(&cancel, |s| s.end.is_some() && s.rows.is_empty());
}

#[test]
fn timeout_after_stdout_closed_still_reaps_the_child() {
    let mut cursor = shell("exec 1>&-; exec sleep 60", vec![]);
    let cancel = cursor.cancel_handle();
    assert!(matches!(
        cursor.page(1, Duration::from_millis(100)),
        Err(Error::Git(GitError::Timeout { .. }))
    ));
    wait_for(&cancel, |s| s.end.is_some());
}

#[test]
fn distinguish_incomplete_records_from_failed_commands() {
    for exit in [0, 3] {
        let mut cursor = shell(&format!("printf 'abc'; exit {exit}"), vec![]);
        let err = cursor.next_page(1).unwrap_err();
        match exit {
            0 => assert!(matches!(err, Error::Incomplete)),
            _ => assert!(matches!(
                err,
                Error::Git(GitError::Command {
                    status: Some(3),
                    ..
                })
            )),
        }
    }
}

#[test]
fn no_implicit_head_or_revision_expressions() {
    let before = cmd::spawns();
    let mut empty = Cursor::open(Path::new("."), [], None).unwrap();
    let page = empty.next_page(1).unwrap();
    assert!(page.rows.is_empty() && !page.has_more);
    for invalid in ["HEAD", "--all", &format!("{}\nmain", "a".repeat(40))] {
        assert!(matches!(
            Cursor::open(Path::new("."), [invalid], None),
            Err(Error::InvalidRecord)
        ));
    }
    let start = "a".repeat(40);
    for filter in [
        Filter::Text(String::new()),
        Filter::Text("one\rtwo".into()),
        Filter::Text("one\ntwo".into()),
        Filter::Text("a\0b".into()),
        Filter::Text("é".repeat(2049)),
        Filter::Message(String::new()),
        Filter::Message("one\ntwo".into()),
        Filter::Author("a\0b".into()),
        Filter::Author("x".repeat(4097)),
        Filter::Sha("HEAD".into()),
        Filter::Sha("0".repeat(41)),
        Filter::Sha(String::new()),
        Filter::Path(vec![]),
        Filter::Path(b"/file".to_vec()),
        Filter::Path(b"a//b".to_vec()),
        Filter::Path(b"a/../b".to_vec()),
        Filter::Path(b"./file".to_vec()),
        Filter::Path(b"a\0b".to_vec()),
        Filter::Path(vec![b'x'; 16 * 1024 + 1]),
    ] {
        assert!(
            matches!(
                Cursor::open(Path::new("."), [start.as_str()], Some(&filter)),
                Err(Error::InvalidRecord | Error::Limit)
            ),
            "{filter:?}"
        );
    }
    assert_eq!(cmd::spawns(), before);
}

fn matches_at(repo: &Path, tip: &str, filter: Filter) -> Vec<Row> {
    let before = cmd::spawns();
    let mut walk = Cursor::open(repo, [tip], Some(&filter)).unwrap();
    let mut rows = vec![];
    loop {
        let page = walk.next_page(1).unwrap();
        rows.extend(page.rows);
        if !page.has_more {
            break;
        }
    }
    assert_eq!(cmd::spawns() - before, 1);
    rows
}

#[test]
fn text_and_sha_search_the_fixed_walk_before_display_truncation() {
    use support::git;
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    git(dir, &["init", "-q"], b"");
    let tree = git(dir, &["mktree"], b"");
    let root = git(dir, &["commit-tree", &tree], b"first\n\n[Match].*");
    let other = git(dir, &["commit-tree", &tree, "-p", &root], b"Match only");
    let message = "a".repeat(5000) + "[MATCH].*";
    let tip = git(
        dir,
        &[
            "-c",
            "user.name=Test [dev]",
            "commit-tree",
            &tree,
            "-p",
            &other,
        ],
        message.as_bytes(),
    );
    let outside = git(dir, &["commit-tree", &tree, "-p", &tip], b"[Match].*");
    git(dir, &["update-ref", "HEAD", &outside], b"");
    let search = |filter| matches_at(dir, &tip, filter);
    let text = search(Filter::Message("[match].*".into()));
    assert_eq!(search(Filter::Text("[match].*".into())), text);
    assert_eq!(text.len(), 2);
    assert_eq!(text[0].commit.sha, tip);
    assert!(text[0].subject_truncated);
    assert_eq!(text[0].parents, [other.as_str()]);
    assert_eq!(text[1].commit.sha, root);
    assert_eq!(search(Filter::Author("[DEV]".into())), text[..1]);
    let sha = search(Filter::Sha(other[..12].to_ascii_uppercase()));
    assert_eq!(sha.len(), 1);
    assert_eq!(sha[0].commit.sha, other);
    assert!(search(Filter::Sha(outside)).is_empty());
}

#[test]
fn combined_search_pages_each_hit_once_across_complete_fields() {
    use support::git;
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    git(dir, &["init", "-q"], b"");
    let tree = git(dir, &["mktree"], b"");
    let root = git(dir, &["commit-tree", &tree], b"first\n\nNeedle");
    let commit = |parent: &str, name: &str, email: &str, message: &str| {
        git(
            dir,
            &[
                "-c",
                &format!("user.name={name}"),
                "-c",
                &format!("user.email={email}"),
                "commit-tree",
                &tree,
                "-p",
                parent,
            ],
            message.as_bytes(),
        )
    };
    let long = "x".repeat(1500) + "NEEDLE";
    let author = commit(&root, &long, "a@example.invalid", "author only");
    let email = commit(&author, "B", "needle@example.invalid", "email only");
    // Split the four-byte Deseret letter across the first window boundary.
    let body = "x".repeat(32 * 1024 - 2) + "𐐀Ж界" + &"y".repeat(1024 * 1024);
    let large = commit(&email, "C", "c@example.invalid", &body);
    let tip = commit(&large, "needle", "NEEDLE@example.invalid", "Needle");
    let rows = matches_at(dir, &tip, Filter::Text("needle".into()));
    let hits: Vec<_> = rows.iter().map(|row| row.commit.sha.as_str()).collect();
    assert_eq!(hits, [tip.as_str(), &email, &author, &root]);
    assert_eq!(rows[0].parents, [large.as_str()]);
    assert!(rows[2].author_truncated);
    let found = matches_at(dir, &tip, Filter::Text("𐐨ж界".into()));
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].commit.sha, large);
    assert!(found[0].subject_truncated);
}

#[test]
fn a_hex_query_also_searches_messages_even_when_it_names_a_pinned_tip() {
    use support::git;
    for format in ["sha1", "sha256"] {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        git(
            dir,
            &["init", "-q", &format!("--object-format={format}")],
            b"",
        );
        let tree = git(dir, &["mktree"], b"");
        let root = git(dir, &["commit-tree", &tree], b"root");
        let tip = git(dir, &["commit-tree", &tree, "-p", &root], root.as_bytes());
        for length in [3, 4, root.len()] {
            let query = Filter::Text(root[..length].to_ascii_uppercase());
            let mut cursor = Cursor::open(dir, [tip.as_str(), &root], Some(&query)).unwrap();
            let page = cursor.next_page(1).unwrap();
            assert_eq!(page.rows[0].commit.sha, tip);
            assert_eq!(page.has_more, length >= 4);
            if page.has_more {
                let last = cursor.next_page(1).unwrap();
                assert_eq!(last.rows[0].commit.sha, root);
                assert!(!last.has_more);
            }
        }
    }
}

#[test]
fn author_search_matches_the_displayed_name_even_with_a_mailmap() {
    use support::{git, tree};
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    git(dir, &["init", "-q"], b"");
    git(dir, &["config", "log.mailmap", "true"], b"");
    let blob = git(dir, &["hash-object", "-w", "--stdin"], b"contents");
    let tree = tree(dir, &[("100644 blob", &blob, b"file")]);
    let tip = git(dir, &["commit-tree", &tree], b"Mapped");
    std::fs::write(
        dir.join(".mailmap"),
        "Mapped <alias@example.invalid> <test@example.invalid>\n",
    )
    .unwrap();
    assert_eq!(
        git(dir, &["log", "--format=%an %aN", &tip], b""),
        "Test Mapped"
    );
    let search = |filter| matches_at(dir, &tip, filter);
    let rows = search(Filter::Sha(tip.clone()));
    assert_eq!(rows[0].commit.author, "Test");
    assert_eq!(search(Filter::Author("Test".into())), rows);
    assert!(search(Filter::Author("Mapped".into())).is_empty());
    assert!(search(Filter::Text("alias@example.invalid".into())).is_empty());
    assert_eq!(search(Filter::Text("TEST@example.invalid".into())), rows);
    assert_eq!(search(Filter::Message("Mapped".into())), rows);
    assert_eq!(search(Filter::Path(b"file".to_vec())), rows);
}

#[test]
fn literal_paths_keep_the_real_merge_parents_in_both_object_formats() {
    use support::{git, tree};
    for format in ["sha1", "sha256"] {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        git(
            dir,
            &["init", "-q", &format!("--object-format={format}")],
            b"",
        );
        let blob = git(dir, &["hash-object", "-w", "--stdin"], b"data");
        let initial = ("100644 blob", blob.as_str(), b"file2".as_slice());
        let base = tree(dir, &[initial, ("100644 blob", &blob, b"bad\xfe")]);
        let root = git(dir, &["commit-tree", &base], b"root");
        let nested = tree(dir, &[("100644 blob", &blob, b"bad\xff\n")]);
        let changed = tree(
            dir,
            &[
                initial,
                ("100644 blob", &blob, b"bad\xfe"),
                ("100644 blob", &blob, b"file*"),
                ("100644 blob", &blob, b":(glob)*"),
                ("040000 tree", &nested, b"-n"),
            ],
        );
        let left = git(dir, &["commit-tree", &changed, "-p", &root], b"left");
        let right = git(dir, &["commit-tree", &base, "-p", &root], b"right");
        let merge = git(
            dir,
            &["commit-tree", &changed, "-p", &right, "-p", &left],
            b"merge",
        );
        for path in [b"file*".as_slice(), b":(glob)*", b"-n", b"-n/bad\xff\n"] {
            let rows = matches_at(dir, &merge, Filter::Path(path.into()));
            assert_eq!(rows.len(), 2, "{path:?}");
            assert_eq!(rows[0].commit.sha, merge);
            assert_eq!(rows[0].parents, [right.as_str(), left.as_str()]);
            assert_eq!(rows[1].commit.sha, left);
            assert_eq!(rows[1].parents, [root.as_str()]);
        }
        assert!(matches_at(dir, &merge, Filter::Path(b"-n/bad\xfe\n".to_vec())).is_empty());
        let selected = dir.join("-n");
        std::fs::create_dir(&selected).unwrap();
        let relative = matches_at(&selected, &merge, Filter::Path(b"bad\xff\n".to_vec()));
        assert_eq!(relative.len(), 2);
        assert!(matches_at(&selected, &merge, Filter::Path(b"file*".to_vec())).is_empty());
    }
}

#[test]
fn missing_trees_cannot_trigger_fetch_or_look_like_empty_search_results() {
    use support::{git, tree};
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    git(dir, &["init", "-q"], b"");
    git(dir, &["config", "uploadpack.allowFilter", "true"], b"");
    git(
        dir,
        &["config", "uploadpack.allowAnySHA1InWant", "true"],
        b"",
    );
    let blob = git(dir, &["hash-object", "-w", "--stdin"], b"data");
    let tree = tree(dir, &[("100644 blob", &blob, b"file")]);
    let commit = git(dir, &["commit-tree", &tree], b"root");
    git(dir, &["update-ref", "HEAD", &commit], b"");
    git(
        dir,
        &[
            "clone",
            "-q",
            "--no-local",
            "--no-checkout",
            "--filter=tree:0",
            ".",
            "partial",
        ],
        b"",
    );
    let repo = dir.join("partial");
    let tree_missing = || {
        git(
            &repo,
            &["rev-list", "--objects", "--missing=print", "HEAD"],
            b"",
        )
        .lines()
        .any(|line| line == format!("?{tree}"))
    };
    assert!(tree_missing());
    let mut plain = Cursor::open(&repo, [commit.as_str()], None).unwrap();
    assert_eq!(plain.next_page(1).unwrap().rows.len(), 1);
    let mut missing = Cursor::open(&repo, [tree.as_str()], None).unwrap();
    assert!(matches!(
        missing.next_page(1),
        Err(Error::Git(GitError::Command { .. }))
    ));
    assert!(tree_missing());
    let filter = Filter::Path(b"file".to_vec());
    let mut filtered = Cursor::open(&repo, [commit.as_str()], Some(&filter)).unwrap();
    assert!(matches!(
        filtered.next_page(1),
        Err(Error::Git(GitError::Command { .. }))
    ));
    assert!(tree_missing());
}

#[test]
fn cancel_stops_the_process_while_waiting_for_another_rare_sha_match() {
    let mut command = Command::new("sh");
    command.args([
        "-c",
        r#"
        printf '%040d\0\0a\0001\0first\0' 1
        while :; do printf '%040d\0\0a\0001\0other\0' 2 || exit; done
    "#,
    ]);
    let prefix = Selection::Sha(format!("{:040}", 1));
    let mut cursor = stream::start(command, vec![], vec![], 40, Some(prefix)).unwrap();
    let cancel = cursor.cancel_handle();
    wait_for(&cancel, |s| !s.rows.is_empty());
    let read = std::thread::spawn(move || cursor.next_page(1));
    wait_for(&cancel, |s| s.rows.is_empty());
    cancel.cancel();
    assert!(matches!(read.join().unwrap(), Err(Error::Cancelled)));
    wait_for(&cancel, |s| s.end.is_some());
}

#[test]
fn invalid_or_cancelled_branch_ranges_never_start_git() {
    let repo = Path::new(".");
    let before = cmd::spawns();
    let a = "a".repeat(40);
    let active = AtomicBool::new(false);
    let invalid: [(&str, &str); 5] = [
        ("HEAD", "HEAD"),
        ("--all", &a),
        (&a, &format!("{}^", "a".repeat(39))),
        (&"0".repeat(40), &a),
        (&a, &"b".repeat(64)),
    ];
    for (base, head) in invalid {
        assert!(matches!(
            branch_summary(repo, base, head, &active),
            Err(Error::InvalidRecord)
        ));
        assert!(matches!(
            Cursor::range(repo, head, Some(base)),
            Err(Error::InvalidRecord)
        ));
    }
    assert!(matches!(
        branch_summary(repo, &a, &a, &AtomicBool::new(true)),
        Err(Error::Cancelled)
    ));
    assert_eq!(cmd::spawns(), before);
}

#[test]
fn branch_counts_and_diff_boundary_are_independent() {
    for hash in ["sha1", "sha256"] {
        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path();
        let git = |args: &[&str]| support::git(repo, args, b"");
        git(&[
            "init",
            "-q",
            "-b",
            "main",
            &format!("--object-format={hash}"),
        ]);
        let tree = git(&["mktree"]);
        let root = git(&["commit-tree", &tree, "-m", "root"]);
        let base = git(&["commit-tree", &tree, "-p", &root, "-m", "base"]);
        let head = git(&["commit-tree", &tree, "-p", &root, "-m", "topic"]);
        let merge = git(&["commit-tree", &tree, "-p", &head, "-p", &base]);
        let reverse = git(&["commit-tree", &tree, "-p", &base, "-p", &head]);
        let newer = git(&["commit-tree", &tree, "-p", &base]);
        let other = git(&["commit-tree", &tree, "-m", "unrelated"]);
        let summary =
            |a: &str, b: &str| branch_summary(repo, a, b, &AtomicBool::new(false)).unwrap();
        let before = cmd::spawns();
        assert_eq!(
            summary(&head, &head),
            BranchSummary {
                ahead: 0,
                behind: 0,
                merge_base: MergeBase::Unique(head.clone()),
            }
        );
        assert_eq!(cmd::spawns(), before);
        for (left, right, ahead, behind, merge_base) in [
            (&base, &merge, 2, 0, MergeBase::Unique(base.clone())),
            (&merge, &base, 0, 2, MergeBase::Unique(base.clone())),
            (&newer, &head, 1, 2, MergeBase::Unique(root.clone())),
            (&newer, &merge, 2, 1, MergeBase::Unique(base.clone())),
            (&reverse, &merge, 1, 1, MergeBase::Multiple),
            (&other, &merge, 4, 1, MergeBase::None),
        ] {
            assert_eq!(
                summary(left, right),
                BranchSummary {
                    ahead,
                    behind,
                    merge_base
                }
            );
            let mut range = Cursor::range(repo, right, Some(left)).unwrap();
            let page = range.next_page(128).unwrap();
            assert!(!page.has_more);
            assert_eq!(page.rows.len() as u64, ahead);
        }
    }
}

#[test]
fn branch_pages_keep_both_tips_when_refs_move() {
    use std::fmt::Write;
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path();
    let git = |args: &[&str]| support::git(repo, args, b"");
    git(&["init", "-q", "-b", "main"]);
    let mut input = String::new();
    for i in 0..=129 {
        writeln!(
            input,
            "commit refs/heads/main\ncommitter Test <t@example.invalid> {} +0000\ndata 0\n",
            1700000000 + i
        )
        .unwrap();
    }
    support::git(repo, &["fast-import", "--quiet"], input.as_bytes());
    let head = git(&["rev-parse", "HEAD"]);
    let base = git(&["rev-parse", "HEAD~129"]);
    git(&["branch", "base", &base]);
    let summary = branch_summary(repo, &base, &head, &AtomicBool::new(false)).unwrap();
    assert_eq!((summary.ahead, summary.behind), (129, 0));
    git(&["update-ref", "refs/heads/base", &head]);
    git(&["update-ref", "refs/heads/main", &base]);
    let before = cmd::spawns();
    let mut cursor = Cursor::range(repo, &head, Some(&base)).unwrap();
    let first = cursor.next_page(128).unwrap();
    assert!(first.has_more);
    assert_eq!(first.rows.len(), 128);
    assert_eq!(first.rows[0].commit.sha, head);
    let last = cursor.next_page(128).unwrap();
    assert!(!last.has_more);
    assert_eq!(last.rows.len(), 1);
    assert_eq!(first.rows[127].parents, [last.rows[0].commit.sha.clone()]);
    assert_eq!(last.rows[0].parents, [base]);
    assert_eq!(cmd::spawns(), before + 1);
}

#[test]
fn fixed_tips_walk_merge_and_nested_tag_once_in_both_object_formats() {
    for hash in ["sha1", "sha256"] {
        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path();
        let git = |args: &[&str]| {
            support::git(repo, &[&["-c", "user.name=Ирина"][..], args].concat(), b"")
        };
        git(&[
            "init",
            "-q",
            "-b",
            "main",
            &format!("--object-format={hash}"),
        ]);
        let tree = git(&["mktree"]);
        let blob = git(&["hash-object", "-w", "--stdin"]);
        let root = git(&["commit-tree", &tree, "-m", "Начало"]);
        let left = git(&["commit-tree", &tree, "-p", &root, "-m", "left"]);
        let right = git(&["commit-tree", &tree, "-p", &root, "-m", "right"]);
        std::fs::write(repo.join("msg"), "界".repeat(90_000)).unwrap();
        let merge = git(&["commit-tree", &tree, "-p", &right, "-p", &left, "-F", "msg"]);
        let mut range = Cursor::range(repo, &merge, Some(&left)).unwrap();
        let first = range.next_page(1).unwrap();
        assert!(first.has_more);
        assert_eq!(first.rows[0].commit.sha, merge);
        assert_eq!(first.rows[0].parents, [right.clone(), left.clone()]);
        let rest = range.next_page(1).unwrap();
        assert!(!rest.has_more);
        assert_eq!(rest.rows[0].commit.sha, right);
        assert!(Cursor::range(repo, &merge, Some("HEAD")).is_err());
        let other_width = "a".repeat(if hash == "sha1" { 64 } else { 40 });
        assert!(Cursor::range(repo, &merge, Some(&other_width)).is_err());
        git(&["update-ref", "refs/heads/main", &merge]);
        let other = git(&["commit-tree", &tree, "-m", "other"]);
        git(&["tag", "-am", "inner", "inner", &other]);
        git(&["tag", "-am", "outer", "outer", "inner"]);
        git(&["tag", "-am", "file", "file", &blob]);
        git(&["tag", "-am", "dir", "dir", &tree]);
        let file = git(&["rev-parse", "file"]);
        let directory = git(&["rev-parse", "dir"]);
        let outer = git(&["rev-parse", "outer"]);
        let tips = [
            blob.as_str(),
            &tree,
            &file,
            &directory,
            &outer,
            &merge,
            &merge,
        ];
        let before = cmd::spawns();
        let mut cursor = Cursor::open(repo, tips, None).unwrap();
        git(&["update-ref", "refs/heads/main", &root]);
        let mut rows = vec![];
        loop {
            let page = cursor.next_page(1).unwrap();
            assert_eq!(page.rows.len(), 1);
            rows.extend(page.rows);
            if !page.has_more {
                break;
            }
        }
        assert_eq!(cmd::spawns() - before, 1);
        let expected = git(&["rev-list", "--topo-order", "--parents", &outer, &merge]);
        let actual: Vec<_> = rows
            .iter()
            .map(|r| {
                std::iter::once(&r.commit.sha)
                    .chain(&r.parents)
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .collect();
        assert_eq!(actual.join("\n"), expected);
        assert_eq!(rows.len(), 5);
        let row = rows.iter().find(|r| r.commit.sha == merge).unwrap();
        assert_eq!(row.parents, [right, left]);
        assert!(row.subject_truncated);
        assert_eq!(row.commit.subject, "界".repeat(4096 / 3));
        let lookup = |filter| {
            let mut cursor = Cursor::open(repo, tips, Some(&filter)).unwrap();
            let page = cursor.next_page(1).unwrap();
            assert!(!page.has_more);
            page.rows
        };
        let expected = std::slice::from_ref(row);
        assert_eq!(lookup(Filter::Sha(merge.to_uppercase())), expected);
        assert_eq!(lookup(Filter::Tip(merge.clone())), expected);
        assert!(lookup(Filter::Sha(outer.clone())).is_empty());
        assert_eq!(lookup(Filter::Tip(outer.clone()))[0].commit.sha, other);
        assert!(lookup(Filter::Tip(file.clone())).is_empty());
        assert!(matches!(
            Cursor::open(repo, tips, Some(&Filter::Tip(root.clone()))),
            Err(Error::InvalidRecord)
        ));
        assert!(rows
            .iter()
            .any(|r| r.commit.sha == root && r.parents.is_empty()));
        let mut no_commits = Cursor::open(repo, [file.as_str(), &directory], None).unwrap();
        let empty = no_commits.next_page(1).unwrap();
        assert!(empty.rows.is_empty() && !empty.has_more);
        let mut missing = Cursor::open(repo, ["f".repeat(root.len()).as_str()], None).unwrap();
        assert!(matches!(
            missing.next_page(1),
            Err(Error::Git(GitError::Command { .. }))
        ));

        // A display preference can recode both text and NUL separators.
        for encoding in ["UTF-16", "windows-1251"] {
            git(&["config", "--local", "i18n.logOutputEncoding", encoding]);
            let mut cursor = Cursor::open(repo, [root.as_str()], None).unwrap();
            let page = cursor.next_page(1).unwrap();
            assert!(!page.has_more);
            assert_eq!(page.rows.len(), 1);
            let commit = &page.rows[0].commit;
            assert_eq!(commit.author, "Ирина", "{encoding}");
            assert_eq!(commit.subject, "Начало", "{encoding}");
        }
    }
}

#[test]
fn the_byte_bound_keeps_the_lookahead_and_the_next_record_aligned() {
    let mut cursor = shell(
        r#"i=0
           while [ "$i" -lt 140 ]; do
               i=$((i + 1))
               printf '%040d\0\0%01200d\0001\0%05000d\0' "$i" 1 1
           done"#,
        vec![],
    );
    let first = cursor.next_page(MAX_ROWS).unwrap();
    assert!(first.has_more && !first.rows.is_empty());
    assert!(first.rows.iter().map(Row::bytes).sum::<usize>() <= PAGE_BYTES);
    let last = cursor.next_page(MAX_ROWS).unwrap();
    assert!(!last.has_more);
    assert_eq!(first.rows.len() + last.rows.len(), 140);
    for (i, row) in first.rows.iter().chain(&last.rows).enumerate() {
        assert_eq!(row.commit.sha, format!("{:040}", i + 1));
        assert!(row.author_truncated && row.subject_truncated);
    }
}
