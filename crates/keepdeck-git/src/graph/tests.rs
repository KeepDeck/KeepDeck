use super::*;
use std::process::Command;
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
    stream::start(command, vec![], input, 40).unwrap()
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
    let mut empty = Cursor::open(Path::new("."), []).unwrap();
    let page = empty.next_page(1).unwrap();
    assert!(page.rows.is_empty() && !page.has_more);
    for invalid in ["HEAD", "--all", &format!("{}\nmain", "a".repeat(40))] {
        assert!(matches!(
            Cursor::open(Path::new("."), [invalid]),
            Err(Error::InvalidRecord)
        ));
    }
    assert_eq!(cmd::spawns(), before);
}

#[test]
fn fixed_tips_walk_merge_and_nested_tag_once_in_both_object_formats() {
    for hash in ["sha1", "sha256"] {
        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path();
        let git = |args: &[&str]| {
            let out = Command::new("git")
                .current_dir(repo)
                .env_clear()
                .env("HOME", repo)
                .env("PATH", keepdeck_env::augmented_path())
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .env("GIT_TEMPLATE_DIR", "")
                .args([
                    "-c",
                    "user.name=Ирина",
                    "-c",
                    "user.email=test@example.invalid",
                ])
                .args(args)
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "{args:?}: {}",
                String::from_utf8_lossy(&out.stderr)
            );
            String::from_utf8(out.stdout).unwrap().trim_end().to_owned()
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
        let mut cursor = Cursor::open(repo, tips).unwrap();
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
        assert!(rows
            .iter()
            .any(|r| r.commit.sha == root && r.parents.is_empty()));
        let mut no_commits = Cursor::open(repo, [file.as_str(), &directory]).unwrap();
        let empty = no_commits.next_page(1).unwrap();
        assert!(empty.rows.is_empty() && !empty.has_more);
        let mut missing = Cursor::open(repo, ["f".repeat(root.len()).as_str()]).unwrap();
        assert!(matches!(
            missing.next_page(1),
            Err(Error::Git(GitError::Command { .. }))
        ));

        // A display preference can recode both text and NUL separators.
        for encoding in ["UTF-16", "windows-1251"] {
            git(&["config", "--local", "i18n.logOutputEncoding", encoding]);
            let mut cursor = Cursor::open(repo, [root.as_str()]).unwrap();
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
