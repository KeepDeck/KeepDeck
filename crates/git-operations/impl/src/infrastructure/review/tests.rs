use super::*;
use crate::infrastructure::tests::git;
use std::{fs, path::Path};

#[test]
fn the_checkout_wire_allows_rounds_and_revocation_without_a_snapshot() {
    use keepdeck_discussions_api::{Assignment, DiscussionPage, DiscussionScope};
    use serde_json::json;
    let read = |action| {
        serde_json::from_value::<Action>(action)
            .unwrap()
            .for_checkout()
    };
    let review = |page| json!({"kind":"review","reviewUid":"r","page":page});
    let change = |who: Option<&str>, epoch: Option<&str>| {
        json!({
            "kind":"assign","current":{"reviewUid":"r","number":1},
            "expectedEpoch":epoch,"assignmentUuid":who
        })
    };
    assert!(matches!(
        read(json!({"kind":"reviews"})),
        Ok(Request::Reviews { .. })
    ));
    assert!(matches!(
        read(review(json!({"kind":"rounds","after":0}))),
        Ok(Request::Review { .. })
    ));
    assert!(matches!(
        read(json!({
            "kind":"discussions",
            "of":{"kind":"branch","head":"a","branch":"topic","base":{"kind":"ref","name":"main","oid":"b"}},
            "from":{"after":{"revision":3,"review":2,"message":5}}
        })),
        Ok(Request::Discussions {
            open_only: false,
            page: DiscussionPage::After(_),
            ..
        })
    ));
    // Opening a few of them asks no pane who could be told.
    let named = json!({"kind":"discussionsAt","threads":[{"reviewUid":"r","at":5}]});
    let named: Action = serde_json::from_value(named).unwrap();
    assert!(!named.needs_recipients(false));
    assert!(matches!(
        named.for_checkout(),
        Ok(Request::DiscussionsAt { .. })
    ));
    assert!(matches!(
        read(json!({"kind":"discussedReviews","of":{"kind":"unrecorded"}})),
        Ok(Request::DiscussedReviews {
            of: DiscussionScope::Unrecorded,
            after: None
        })
    ));
    assert!(matches!(
        read(review(json!({"kind":"replies","threadId":"t","after":4}))),
        Ok(Request::Review { .. })
    ));
    assert!(matches!(
        read(review(json!({"kind":"earlierReplies","threadId":"t"}))),
        Ok(Request::Review { .. })
    ));
    assert!(matches!(
        read(change(None, Some("e"))),
        Ok(Request::Assign { .. })
    ));
    assert!(matches!(
        read(json!({"kind":"deleteComment","message":{"reviewUid":"r","messageId":"m"}})),
        Ok(Request::DeleteComment { .. })
    ));
    for action in [
        json!({"kind":"list"}),
        review(json!({"kind":"threads","after":0})),
        review(json!({"kind":"rounds","after":1})),
        review(json!({"kind":"decisions","threadId":"t","after":0})),
        change(Some("agent"), Some("e")),
        change(None, None),
    ] {
        assert_eq!(read(action), Err(Failure::Denied));
    }
    let revoked = Answer::for_checkout(Reply::Assignment(Assignment {
        assignment_uuid: None,
        epoch: "next".into(),
    }))
    .unwrap();
    assert_eq!(
        serde_json::to_value(revoked).unwrap(),
        json!({
            "result":{"kind":"assignment","assignment":{"assignmentUuid":null,"epoch":"next"}}
        })
    );
}

#[test]
fn only_the_author_gets_a_delivery_handle_from_thread_or_reply_history() {
    use keepdeck_discussions_api::{
        Draft, Message, PublishedMessage, Review, ReviewItems, ReviewRound, Thread, ThreadStatus,
    };
    let first = Author::Agent {
        assignment_uuid: "one".into(),
    };
    let other = Author::Agent {
        assignment_uuid: "two".into(),
    };
    for author in [&first, &Author::User] {
        let post = PublishedMessage {
            publication_id: "sent".into(),
            author: author.clone(),
            deleted: author == &Author::User,
            revision: Draft {
                message: Message {
                    review_uid: "r".into(),
                    message_id: "m".into(),
                },
                thread_id: "t".into(),
                is_reply: false,
                round: 1,
                version: 1,
                anchor: None,
                body: "note".into(),
            },
        };
        let root = Thread {
            root: post.clone(),
            status: ThreadStatus::Open,
            closure: None,
            version: 1,
            can_mark_ready: false,
            can_decide: false,
            can_resolve: false,
            can_reopen: false,
        };
        for (items, path) in [
            (
                ReviewItems::Threads(vec![root]),
                "/result/items/rows/0/root",
            ),
            (
                ReviewItems::Replies(vec![PublishedMessage {
                    revision: Draft {
                        is_reply: true,
                        ..post.revision
                    },
                    ..post
                }]),
                "/result/items/rows/0",
            ),
        ] {
            let history = Review {
                assignment: None,
                number: 12,
                current: ReviewRound {
                    review_uid: "r".into(),
                    number: 1,
                },
                presentation: Presentation::Git {
                    snapshot: "s".into(),
                },
                items,
                span: None,
                next: None,
            };
            for reader in [&Author::User, &first, &other] {
                let view = Answer::project(
                    Some("s".into()),
                    Reply::Review(history.clone()),
                    reader,
                    |_, _| unreachable!(),
                )
                .unwrap();
                let data = serde_json::to_value(view).unwrap();
                let message = data.pointer(path).unwrap();
                assert_eq!(message["revision"]["body"], "note");
                assert_eq!(
                    message["deleted"].as_bool(),
                    (author == &Author::User).then_some(true)
                );
                assert_eq!(
                    message["revision"]["isReply"].as_bool(),
                    matches!(&history.items, ReviewItems::Replies(_)).then_some(true)
                );
                if author == reader {
                    assert_eq!(message["publicationId"], "sent");
                } else {
                    assert!(message.get("publicationId").is_none());
                }
            }
        }
    }
}

#[test]
fn the_client_chooses_lines_but_cannot_supply_the_author_anchor_or_snapshot() {
    use serde_json::{from_value, json, to_value};
    let temp = repo();
    let dir = temp.path();
    let input = json!({"kind":"local","version":changes(Checkout::open(dir).unwrap()).unwrap().version,"index":0,"attempt":1,"view":{"kind":"working"}});
    let file = read(dir, from_value(input).unwrap());
    let draft =
        json!({"kind":"create","side":"after","first":1,"end":2,"body":"note","key":"first"});
    for field in ["author", "anchor", "snapshot", "threadId", "path"] {
        let mut foreign = draft.clone();
        foreign[field] = json!("spoof");
        assert!(from_value::<Action>(foreign).is_err());
    }
    let action = || from_value::<Action>(draft.clone()).unwrap().prepare();
    let list = file
        .request(None, Action::List { before: None }.prepare())
        .unwrap();
    assert!(matches!(list, Request::List { before: None }));
    let initial = file
        .answer(
            Reply::Drafts {
                items: vec![],
                before: Some(7),
            },
            &Author::User,
        )
        .unwrap();
    assert_eq!(to_value(&initial).unwrap()["result"]["before"], 7);
    let next = || Action::List { before: Some(7) }.prepare();
    assert_eq!(file.request(None, next()), Err(Failure::Conflict));
    assert_eq!(
        file.request(initial.snapshot.as_deref(), next()),
        Ok(Request::List { before: Some(7) })
    );
    for id in [None, Some("other")] {
        assert_eq!(file.request(id, action()), Err(Failure::Conflict));
    }
    let Request::Create { anchor, body, .. } =
        file.request(initial.snapshot.as_deref(), action()).unwrap()
    else {
        panic!()
    };
    let message = keepdeck_discussions_api::Draft {
        message: keepdeck_discussions_api::Message {
            review_uid: "r".into(),
            message_id: "m".into(),
        },
        thread_id: "t".into(),
        is_reply: false,
        anchor,
        body,
        round: 1,
        version: 1,
    };
    let reply = to_value(
        file.answer(Reply::Draft(message.clone()), &Author::User)
            .unwrap(),
    )
    .unwrap();
    assert_eq!(
        reply["result"]["draft"]["anchor"],
        json!({"path":"a","side":"after","lines":{"start":1,"end":2},"quote":"item\r\n","position":{"kind":"exact","lines":{"start":1,"end":2}}})
    );
    fs::write(dir.join("a"), "line\n").unwrap();
    let next = local(dir, 0, GitLocalView::Working);
    assert_eq!(
        next.request(initial.snapshot.as_deref(), action()),
        Err(Failure::Conflict)
    );
    let reply = to_value(next.answer(Reply::Draft(message), &Author::User).unwrap()).unwrap();
    assert_eq!(
        reply["result"]["draft"]["anchor"]["position"]["kind"],
        "missing"
    );
    assert_eq!(reply["result"]["draft"]["anchor"]["quote"], "item\r\n");
}

const BODY: &str = "🦀\r\nitem\r\nend";
fn repo() -> tempfile::TempDir {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    git(dir, &["init", "-q"], b"");
    fs::write(dir.join("a"), "before\n").unwrap();
    git(dir, &["add", "a"], b"");
    git(dir, &["commit", "-qm", "original"], b"");
    fs::write(dir.join("a"), BODY).unwrap();
    temp
}

fn state(dir: &Path) -> keepdeck_git::snapshot::Snapshot {
    keepdeck_git::snapshot::read_for_index(&Checkout::open(dir).unwrap()).unwrap()
}
fn read(dir: &Path, selection: Selection) -> ReviewFile {
    ReviewFile::open(
        Checkout::open(dir).unwrap(),
        selection,
        &AtomicBool::new(false),
    )
    .unwrap()
}
fn local(dir: &Path, index: u32, view: GitLocalView) -> ReviewFile {
    read(
        dir,
        Selection::Local(GitLocalRequest {
            version: state(dir).version,
            attempt: 1,
            index,
            view,
        }),
    )
}
fn commit(dir: &Path) -> ReviewFile {
    read(
        dir,
        Selection::Commit {
            graph: state(dir).graph_version.unwrap(),
            range: GitCommitRange {
                commit: git(dir, &["rev-parse", "HEAD"], b""),
                parent: Some(git(dir, &["rev-parse", "HEAD^"], b"")),
            },
            index: 0,
        },
    )
}

#[test]
fn repeated_positions_share_one_digest_per_side_only_for_the_open_file() {
    let temp = repo();
    let dir = temp.path();
    let line = "a".repeat(31) + "\n";
    fs::write(dir.join("a"), line.repeat(8192)).unwrap();
    let initial = local(dir, 0, GitLocalView::Working);
    let note = initial
        .capture(&initial.presentation(), Side::After, 4..5)
        .unwrap();
    let next = local(dir, 0, GitLocalView::Working);
    assert!(next.contents.iter().all(|cell| cell.get().is_none()));
    for _ in 0..1024 {
        assert_eq!(
            next.locate(initial.source(), &note, Side::After),
            Position::Exact(4..5)
        );
    }
    assert!(next.contents[0].get().is_none());
    assert_eq!(
        next.contents[1].get().unwrap(),
        initial.contents[1].get().unwrap()
    );
    assert_eq!(
        next.locate(initial.source(), &note, Side::Before),
        Position::Missing
    );
    assert_eq!(
        next.contents[0].get().unwrap(),
        initial.contents[0].get().unwrap()
    );
    fs::write(dir.join("a"), "changed\n").unwrap();
    let changed = local(dir, 0, GitLocalView::Working);
    assert_eq!(
        changed.locate(initial.source(), &note, Side::After),
        Position::Missing
    );
}

#[test]
fn working_review_streams_large_neighbors_and_never_follows_their_links() {
    use std::os::unix::fs::symlink;
    let repo = repo();
    let dir = repo.path();
    git(dir, &["config", "core.excludesFile", ""], b"");
    let outside = tempfile::tempdir().unwrap();
    let target = outside.path().join("target");
    let link = dir.join("link");
    let large = dir.join("large");
    symlink(&target, &link).unwrap();
    let mut bytes = vec![0; keepdeck_git::blob::BLOB_MAX_BYTES + 1];
    fs::write(&large, &bytes).unwrap();
    let working = || local(dir, 0, GitLocalView::Working);
    let first = working();
    first
        .capture(&first.presentation(), Side::After, 1..2)
        .unwrap();
    fs::write(&target, "outside").unwrap();
    assert_eq!(first.presentation(), working().presentation());
    *bytes.last_mut().unwrap() = 1;
    fs::write(&large, &bytes).unwrap();
    let second = working();
    assert_ne!(first.presentation(), second.presentation());
    fs::remove_file(&link).unwrap();
    symlink(outside.path().join("second"), &link).unwrap();
    assert_ne!(second.presentation(), working().presentation());

    fs::File::create(large)
        .unwrap()
        .set_len(64 * 1024 * 1024)
        .unwrap();
    let result = ReviewFile::open(
        Checkout::open(dir).unwrap(),
        Selection::Local(GitLocalRequest {
            version: state(dir).version,
            attempt: 1,
            index: 0,
            view: GitLocalView::Working,
        }),
        &AtomicBool::new(false),
    );
    assert!(matches!(result, Err(GitFailure::RangeTooLarge)));
}

#[test]
fn the_whole_working_comparison_is_pinned_but_unstaged_edits_do_not_change_the_index_review() {
    let repo = repo();
    let dir = repo.path();
    fs::write(dir.join("b"), "another").unwrap();
    let a = local(dir, 0, GitLocalView::Working);
    let b = local(dir, 1, GitLocalView::Working);
    assert_eq!(a.presentation(), b.presentation());
    let saved = a.capture(&a.presentation(), Side::After, 1..2).unwrap();
    let Anchor::GitV1(anchor) = &saved else {
        panic!()
    };
    assert_eq!(anchor.excerpt.quote, "item\r\n");
    assert_eq!(anchor.excerpt.start, 4);
    assert_eq!(
        anchor
            .before
            .as_ref()
            .unwrap()
            .context
            .as_ref()
            .unwrap()
            .text,
        "before\n"
    );
    assert_eq!(
        a.locate(a.source(), &saved, Side::After),
        Position::Exact(1..2)
    );
    assert_eq!(
        a.capture(&a.presentation(), Side::After, 2..4),
        Err(GitFailure::Stale)
    );
    fs::write(dir.join("b"), "changed").unwrap();
    let later = local(dir, 0, GitLocalView::Working);
    assert_eq!(
        later.capture(&a.presentation(), Side::After, 1..2),
        Err(GitFailure::Stale)
    );
    git(dir, &["add", "a"], b"");
    let staged = local(dir, 0, GitLocalView::Staged);
    fs::write(dir.join("a"), "not staged").unwrap();
    assert_eq!(
        staged.presentation(),
        local(dir, 0, GitLocalView::Staged).presentation()
    );
    assert_ne!(
        staged.presentation(),
        local(dir, 0, GitLocalView::Working).presentation()
    );
}

#[test]
fn a_committed_rename_can_move_a_thread_but_a_copy_or_another_checkout_cannot() {
    let temp = repo();
    let dir = temp.path();
    let a = local(dir, 0, GitLocalView::Working);
    let saved = a.capture(&a.presentation(), Side::After, 2..3).unwrap();
    git(dir, &["commit", "-qam", "reviewed"], b"");
    let before = commit(dir);
    assert_eq!(
        before.locate(a.source(), &saved, Side::After),
        Position::Exact(2..3)
    );
    fs::write(dir.join("copy"), BODY).unwrap();
    assert_eq!(
        local(dir, 0, GitLocalView::Working).locate(a.source(), &saved, Side::After),
        Position::Unavailable
    );
    git(dir, &["mv", "a", "b"], b"");
    git(dir, &["commit", "-qm", "rename"], b"");
    let after = commit(dir);
    assert_eq!(
        after.locate(a.source(), &saved, Side::After),
        Position::Moved(2..3)
    );
    let other = repo();
    assert_eq!(
        local(other.path(), 0, GitLocalView::Working).locate(a.source(), &saved, Side::After),
        Position::Unavailable
    );
    let Anchor::GitV1(anchor) = saved else {
        panic!()
    };
    assert_eq!(anchor.after.unwrap().path, b"a");
    assert_eq!(anchor.excerpt.quote, "end");
}

#[test]
fn a_unique_survivor_of_two_original_blocks_is_ambiguous_unless_only_the_name_changed() {
    let temp = repo();
    let dir = temp.path();
    let block = "one\ntwo\nthree\nselected\nfive\nsix\nseven\n";
    let both = format!("alpha\n{block}beta\n{block}");
    fs::write(dir.join("a"), &both).unwrap();
    let initial = local(dir, 0, GitLocalView::Working);
    let note = initial
        .capture(&initial.presentation(), Side::After, 4..5)
        .unwrap();
    fs::write(dir.join("a"), format!("beta\n{block}")).unwrap();
    let after = local(dir, 0, GitLocalView::Working);
    assert_eq!(
        after.locate(initial.source(), &note, Side::After),
        Position::Ambiguous
    );

    fs::write(dir.join("a"), both).unwrap();
    git(dir, &["commit", "-qam", "reviewed"], b"");
    git(dir, &["mv", "a", "b"], b"");
    git(dir, &["commit", "-qm", "rename"], b"");
    let renamed = commit(dir);
    assert_eq!(
        renamed.locate(initial.source(), &note, Side::After),
        Position::Moved(4..5)
    );
}

#[test]
fn a_deleted_line_remains_readable_and_a_second_context_match_is_ambiguous() {
    let temp = repo();
    let dir = temp.path();
    let a = local(dir, 0, GitLocalView::Working);
    let deleted = a.capture(&a.presentation(), Side::Before, 0..1).unwrap();
    assert_eq!(
        a.locate(a.source(), &deleted, Side::After),
        Position::Missing
    );
    let saved = a.capture(&a.presentation(), Side::After, 1..2).unwrap();
    fs::write(dir.join("a"), format!("top\n{BODY}")).unwrap();
    assert_eq!(
        local(dir, 0, GitLocalView::Working).locate(a.source(), &saved, Side::After),
        Position::Moved(2..3)
    );
    fs::write(dir.join("a"), format!("{BODY}\n{BODY}")).unwrap();
    assert_eq!(
        local(dir, 0, GitLocalView::Working).locate(a.source(), &saved, Side::After),
        Position::Ambiguous
    );
    fs::remove_file(dir.join("a")).unwrap();
    let gone = local(dir, 0, GitLocalView::Working);
    assert_eq!(
        gone.locate(a.source(), &saved, Side::After),
        Position::Unavailable
    );
    assert_eq!(
        gone.locate(a.source(), &deleted, Side::Before),
        Position::Exact(0..1)
    );
}

#[test]
fn range_identity_uses_the_actual_worktree_and_the_selected_base() {
    let temp = repo();
    let dir = temp.path();
    let left = git(dir, &["rev-parse", "HEAD"], b"");
    let working = || {
        let snap = state(dir);
        read(
            dir,
            Selection::Range {
                graph: snap.graph_version.unwrap(),
                choice: GitRangeChoice::Working {
                    left: left.clone(),
                    version: snap.version,
                    untracked: false,
                },
                index: Some(0),
            },
        )
    };
    let wip = working();
    let head_branch = git(dir, &["rev-parse", "--abbrev-ref", "HEAD"], b"");
    assert_eq!(
        wip.provenance().branch.as_deref(),
        Some(head_branch.as_bytes())
    );
    let saved = wip.capture(&wip.presentation(), Side::After, 0..2).unwrap();
    fs::write(dir.join("a"), "changed\n").unwrap();
    assert_ne!(wip.presentation(), working().presentation());
    git(dir, &["branch", "review-base"], b"");
    git(dir, &["branch", "alternate-base"], b"");
    fs::write(dir.join("b"), "second file\n").unwrap();
    git(dir, &["add", "b"], b"");
    git(dir, &["commit", "-qam", "next"], b"");
    let right = git(dir, &["rev-parse", "HEAD"], b"");
    let range = |choice, index| {
        read(
            dir,
            Selection::Range {
                graph: state(dir).graph_version.unwrap(),
                choice,
                index: Some(index),
            },
        )
    };
    let direct = range(
        GitRangeChoice::Direct {
            left: left.clone(),
            right: right.clone(),
        },
        0,
    );
    let base = range(
        GitRangeChoice::MergeBase {
            left: left.clone(),
            right: right.clone(),
        },
        0,
    );
    assert_ne!(direct.presentation(), base.presentation());
    assert_eq!(
        direct.locate(wip.source(), &saved, Side::After),
        Position::Missing
    );

    let branch = |name: &str| GitRangeChoice::Branch {
        left: left.clone(),
        right: right.clone(),
        base: GitHistoryBase::Ref {
            name: GitName::Text(name.into()),
            oid: left.clone(),
        },
    };
    let name = "refs/heads/review-base";
    let first = range(branch(name), 0);
    let second = range(branch(name), 1);
    let whole = |choice| {
        // The page sends the issued branch comparison with no file index.
        let selection = serde_json::from_value(serde_json::json!({
            "kind": "range", "choice": choice, "graph": state(dir).graph_version.unwrap(),
        }))
        .unwrap();
        ReviewFile::open(
            Checkout::open(dir).unwrap(),
            selection,
            &AtomicBool::new(false),
        )
    };
    assert_eq!(first.presentation(), second.presentation());
    assert_eq!(
        first.presentation(),
        whole(branch(name)).unwrap().presentation()
    );
    assert_eq!(first.provenance(), second.provenance());
    assert_eq!(first.provenance().before.as_deref(), Some(left.as_str()));
    assert_eq!(first.provenance().after.as_deref(), Some(right.as_str()));
    assert_eq!(
        first
            .provenance()
            .base
            .as_ref()
            .unwrap()
            .reference
            .as_deref(),
        Some(name.as_bytes())
    );
    assert_ne!(first.presentation(), direct.presentation());
    let alternate = range(branch("refs/heads/alternate-base"), 0);
    assert_ne!(first.presentation(), alternate.presentation());
    fs::write(dir.join("a"), "uncommitted edit\n").unwrap();
    assert_eq!(first.presentation(), range(branch(name), 0).presentation());
    let Presentation::Git { snapshot } = first.presentation() else {
        panic!()
    };
    assert_eq!(
        alternate.request(
            Some(&snapshot),
            Action::ConfirmRound {
                current: keepdeck_discussions_api::ReviewRound {
                    review_uid: "r".into(),
                    number: 1
                },
                key: "next".into(),
            }
            .prepare()
        ),
        Err(Failure::Conflict)
    );

    let tree = git(dir, &["rev-parse", "HEAD^{tree}"], b"");
    let rewritten = git(
        dir,
        &["commit-tree", &tree, "-p", &left, "-m", "rewrite"],
        b"",
    );
    let checkout = Checkout::open(dir).unwrap();
    let cancelled = AtomicBool::new(false);
    let descends =
        |older, newer| keepdeck_git::compare::range::descends(&checkout, older, newer, &cancelled);
    assert_eq!(descends(&left, &right), Some(true));
    assert_eq!(descends(&right, &rewritten), Some(false));

    git(dir, &["branch", "--force", "review-base", &right], b"");
    assert!(matches!(
        ReviewFile::open(
            Checkout::open(dir).unwrap(),
            Selection::Range {
                graph: state(dir).graph_version.unwrap(),
                choice: branch(name),
                index: Some(0)
            },
            &AtomicBool::new(false),
        ),
        Err(GitFailure::Stale)
    ));
    assert!(matches!(whole(branch(name)), Err(GitFailure::Stale)));

    git(dir, &["branch", "--force", "review-base", &left], b"");
    git(dir, &["restore", "--", "a"], b"");
    git(dir, &["revert", "--no-edit", "HEAD"], b"");
    let reverted = git(dir, &["rev-parse", "HEAD"], b"");
    assert!(git(dir, &["diff", "--name-only", &left, &reverted], b"").is_empty());
    let empty = whole(GitRangeChoice::Branch {
        left: left.clone(),
        right: reverted,
        base: GitHistoryBase::Ref {
            name: GitName::Text(name.into()),
            oid: left,
        },
    })
    .unwrap();
    let Presentation::Git { snapshot } = empty.presentation() else {
        panic!()
    };
    let reply = || Action::ReplyDraft {
        current: keepdeck_discussions_api::ReviewRound {
            review_uid: "r".into(),
            number: 2,
        },
        thread_id: "old-thread".into(),
        body: "Still relevant".into(),
        key: "reply".into(),
    };
    assert!(matches!(
        empty.request(Some(&snapshot), reply().prepare()),
        Ok(Request::ReplyDraft { thread_id, .. }) if thread_id == "old-thread"
    ));
    assert_eq!(empty.request(None, reply().prepare()), Err(Failure::Conflict));
    assert_eq!(
        empty.request(
            Some(&snapshot),
            Action::Create {
                review: None,
                side: Pane::After,
                first: 0,
                end: 1,
                body: "note".into(),
                key: "new".into(),
            }
            .prepare()
        ),
        Err(Failure::Invalid)
    );
}

#[test]
fn an_opened_comparison_stands_only_while_head_its_base_and_history_do() {
    let temp = repo();
    let dir = temp.path();
    let run = |args: &[&str]| git(dir, args, b"");
    let left = run(&["rev-parse", "HEAD"]);
    run(&["branch", "review-base"]);
    run(&["commit", "-qam", "next"]);
    run(&["branch", "other"]);
    let right = run(&["rev-parse", "HEAD"]);
    let branch = run(&["rev-parse", "--abbrev-ref", "HEAD"]);
    let cancel = AtomicBool::new(false);
    let ends = || (left.clone(), right.clone());
    let forms = [
        ChangeSource::Range({
            let (left, right) = ends();
            let base = GitHistoryBase::Ref {
                name: GitName::Text("refs/heads/review-base".into()),
                oid: left.clone(),
            };
            GitRangeChoice::Branch { left, right, base }
        }),
        ChangeSource::Range({
            let (left, right) = ends();
            GitRangeChoice::Direct { left, right }
        }),
        ChangeSource::Range({
            let (left, right) = ends();
            GitRangeChoice::MergeBase { left, right }
        }),
        ChangeSource::Parent(GitCommitRange {
            commit: right.clone(),
            parent: Some(left.clone()),
        }),
    ];

    // Three ways for HEAD to be at the same commit.
    let heads = [
        vec!["switch", "-q", &branch],
        vec!["switch", "-q", "--detach", &right],
        vec!["switch", "-q", "other"],
    ];
    for (form, start) in forms.iter().flat_map(|form| [(form, &heads[0]), (form, &heads[1])]) {
        run(start);
        let graph = state(dir).graph_version.unwrap();
        let selection = match form.clone() {
            ChangeSource::Parent(range) => Selection::Commit {
                graph,
                range,
                index: 0,
            },
            ChangeSource::Range(choice) => Selection::Range {
                graph,
                choice,
                index: Some(0),
            },
        };
        let (pin, _) = pinned(Checkout::open(dir).unwrap()).unwrap();
        let tips = pin.prepared.lock().unwrap().clone().unwrap();
        let table = revision::Table::default();
        table
            .page(&pin, String::new(), &tips, form.clone(), &cancel)
            .unwrap();
        let checkout = pin.checkout.get().unwrap();
        let listed = || ReviewFile::listed(checkout, &table, &selection, &cancel);

        // Drafts saved through either way belong to one comparison.
        let file = listed().unwrap();
        let full = read(dir, selection.clone());
        assert_eq!(file.source(), full.source());
        assert_eq!(file.provenance(), full.provenance());
        assert_eq!(
            file.capture(&full.presentation(), Side::After, 0..2)
                .unwrap(),
            full.capture(&file.presentation(), Side::After, 0..2)
                .unwrap()
        );

        let holds = || {
            let stands = file.stands(checkout, &cancel).unwrap();
            assert_eq!(full.stands(checkout, &cancel), Ok(stands));
            assert_eq!(listed().is_some(), stands);
            stands
        };
        run(&["branch", "-f", "unrelated", &right]);
        assert!(holds());
        for head in heads.iter().filter(|head| *head != start) {
            run(head);
            assert!(!holds(), "{form:?} {start:?} {head:?}");
            run(start);
            assert!(holds());
        }
        run(&["commit", "--allow-empty", "-qm", "more"]);
        assert!(!holds(), "{form:?} {start:?}");
        run(&["reset", "-q", "--hard", &right]);
        assert!(holds());
        // Only a branch comparison names its base.
        run(&["branch", "-f", "review-base", &right]);
        let named = matches!(form, ChangeSource::Range(GitRangeChoice::Branch { .. }));
        assert_eq!(holds(), !named, "{form:?}");
        run(&["branch", "-f", "review-base", &left]);
        let shallow = dir.join(".git/shallow");
        fs::write(&shallow, format!("{left}\n")).unwrap();
        assert!(!holds());
        fs::remove_file(shallow).unwrap();
        assert!(holds());
    }
}

#[test]
fn a_listed_file_opens_without_its_list_and_only_in_its_own_pair() {
    use keepdeck_git::compare::shelf::Shelf;

    let temp = repo();
    let dir = temp.path();
    let first = git(dir, &["rev-parse", "HEAD"], b"");
    git(dir, &["commit", "-qam", "edit"], b"");
    let second = git(dir, &["rev-parse", "HEAD"], b"");
    fs::write(dir.join("a"), "later\n").unwrap();
    git(dir, &["commit", "-qam", "later"], b"");
    let third = git(dir, &["rev-parse", "HEAD"], b"");

    let active = AtomicBool::new(false);
    let checkout = Checkout::open(dir).unwrap();
    let source = |before: &str, after: &str| {
        Arc::new(GitProvenance {
            kind: GitComparisonKind::Direct,
            before: Some(before.to_owned()),
            after: Some(after.to_owned()),
            base: None,
            branch: None,
        })
    };
    let own = source(&first, &second);
    let pair = Pair::new(own.clone()).unwrap();
    let shelf = Shelf::new(Arc::default());
    let open = || Ok(Checkout::open(dir).unwrap());
    let files = pair.files(&shelf, &|| false, &active, open).unwrap();
    let file = Arc::new(files.get(0).unwrap().unwrap());
    assert!(files.get(1).unwrap().is_none());
    shelf.close();

    let select = |source| Selection::Recorded {
        source,
        file: Some(file.clone()),
        latest: false,
    };
    let opened = Rc::new(read(dir, select(own.clone())));
    let lines = opened.capture(&pair.presentation(), Side::After, 0..1);
    let Anchor::GitV1(anchor) = lines.unwrap() else {
        panic!("not of Git")
    };
    assert_eq!(anchor.excerpt.quote, "🦀\r\n");
    let renewed = opened.clone().renew(&checkout, &select(own), &active);
    assert!(Rc::ptr_eq(&renewed.ok().unwrap(), &opened));

    let other = select(source(&second, &third));
    assert!(opened.renew(&checkout, &other, &active).is_err());
    let wrong = ReviewFile::open(checkout, other, &active);
    assert_eq!(wrong.err(), Some(GitFailure::Stale));
}
