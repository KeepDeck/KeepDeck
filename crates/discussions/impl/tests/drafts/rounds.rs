use super::anchors::{anchored, git, selection};
use super::publication::{publish, published, receipt};
use super::*;
use keepdeck_discussions_api::{
    Closure, GitComparisonKind, GitReviewBase, Review, ReviewItems, ReviewPage, ReviewRound,
    RoundChange, RoundPreview, ThreadAction, ThreadStatus,
};

#[test]
fn parallel_reviews_have_distinct_numbers_and_discovery_stops_at_the_work_boundary() {
    let dir = tempdir().unwrap();
    let owner = Owner::working_rounds();
    let mut store = Store::open(&dir.path().join("db"), owner.clone()).unwrap();
    let mut run = |who, t: &Target, r| owner.run(&mut store, who, on(t, r));
    let mut other = git();
    other.resource.source = Source::Git {
        repository: "repo".into(),
        worktree: "other".into(),
    };
    for i in 1..=18 {
        let t = if i == 8 { &other } else { &git() };
        let key = i.to_string();
        let root = draft(run(agent(FIRST), t, create(None, &key, "review")));
        let uid = &root.message.review_uid;
        receipt(run(agent(FIRST), t, publish(uid, &key, &[&root])));
        if i == 18 {
            let epoch = assigned(run(Subject::User, t, assign(&root)));
            run(agent(SECOND), &revised(), present(&root, 1, "r2", &epoch)).unwrap();
        }
    }
    draft(run(agent(FIRST), &git(), create(None, "private", "other")));
    let Ok(Reply::Reviews { items, before }) =
        run(Subject::User, &git(), Request::Reviews { before: None })
    else {
        panic!()
    };
    assert_eq!(items.len(), 16);
    assert_eq!(items[0].number, 18);
    assert_eq!(items[0].current.number, 2);
    assert_eq!(items[0].presentation, revised().presentation);
    assert!(items.iter().all(|i| i.number != 8));
    let Ok(Reply::Reviews {
        items,
        before: None,
    }) = run(Subject::User, &git(), Request::Reviews { before })
    else {
        panic!()
    };
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].number, 1);
}

pub(super) fn history(root: &Draft, page: ReviewPage) -> Request {
    Request::Review {
        review_uid: root.message.review_uid.clone(),
        page,
    }
}

#[test]
fn history_is_paged_by_publication_and_excludes_private_or_foreign_content() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("db");
    let owner = Owner::working_rounds();
    let mut store = Store::open(&path, owner.clone()).unwrap();
    let mut run = |who, t: &Target, r| owner.run(&mut store, who, on(t, r));
    let root = draft(run(
        agent(FIRST),
        &git(),
        anchored(None, "root", selection(b"old.rs", 7)),
    ));
    let uid = &root.message.review_uid;
    let threads = history(&root, ReviewPage::Threads { after: 0 });
    assert_eq!(
        run(Subject::User, &git(), threads.clone()),
        Err(Failure::Missing)
    );
    let mut batch = vec![root.clone()];
    for j in 0..16 {
        batch.push(draft(run(
            agent(FIRST),
            &git(),
            create(Some(uid), &j.to_string(), "note"),
        )));
    }
    let hidden = draft(run(
        agent(FIRST),
        &git(),
        create(Some(uid), "private", "secret"),
    ));
    let number = receipt(run(
        agent(FIRST),
        &git(),
        publish(uid, "p", &batch.iter().rev().collect::<Vec<_>>()),
    ))
    .number;
    let epoch = assigned(run(Subject::User, &git(), assign(&root)));
    run(agent(SECOND), &revised(), present(&root, 1, "r2", &epoch)).unwrap();
    run(
        agent(SECOND),
        &revised(),
        transition(&root, 2, 0, "ready", ThreadAction::Ready, &epoch),
    )
    .unwrap();
    let a = draft(run(agent(SECOND), &revised(), reply(&root, 2, "a")));
    draft(run(agent(SECOND), &revised(), reply(&root, 2, "b")));
    receipt(run(
        agent(SECOND),
        &revised(),
        publish(uid, "answer", &[&a]),
    ));
    let mut foreign = revised();
    foreign.resource.workspace = "other".into();
    assert_eq!(
        run(agent(FIRST), &foreign, threads.clone()),
        Err(Failure::Missing)
    );
    let Ok(Reply::Review(Review {
        items: ReviewItems::Threads(first),
        next: Some(page),
        ..
    })) = run(Subject::User, &revised(), threads.clone())
    else {
        panic!()
    };
    assert_eq!(first.len(), 16);
    assert_eq!(first[0].root.revision, batch[16]);
    assert!(first.iter().all(|i| i.root.revision != hidden));
    drop(store);
    Connection::open(&path)
        .unwrap()
        .execute_batch("VACUUM")
        .unwrap();
    let mut store = Store::open(&path, owner.clone()).unwrap();
    let mut run = |who, t: &Target, r| owner.run(&mut store, who, on(t, r));
    let tail = history(&root, page);
    let Ok(Reply::Review(review)) = run(agent(FIRST), &revised(), tail.clone()) else {
        panic!()
    };
    assert_eq!(review.number, number);
    assert_eq!(review.current, round(&root, 2));
    assert_eq!(review.presentation, revised().presentation);
    assert_eq!(review.next, None);
    let ReviewItems::Threads(last) = review.items else {
        panic!()
    };
    assert_eq!(last.len(), 1);
    assert_eq!(last[0].root.revision, root);
    assert_eq!(last[0].status, ThreadStatus::Ready);
    assert!(last[0].can_decide);
    let missing = Target {
        presentation: Presentation::Unavailable,
        ..git()
    };
    let Ok(Reply::Review(Review {
        items: ReviewItems::Threads(last),
        ..
    })) = run(agent(FIRST), &missing, tail)
    else {
        panic!()
    };
    assert!(!last[0].can_decide);
    let page = ReviewPage::Replies {
        thread_id: root.thread_id.clone(),
        after: 0,
    };
    let Ok(Reply::Review(Review {
        items: ReviewItems::Replies(rows),
        ..
    })) = run(Subject::User, &missing, history(&root, page))
    else {
        panic!()
    };
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].revision, a);
    let page = ReviewPage::Decisions {
        thread_id: root.thread_id.clone(),
        after: 0,
    };
    let Ok(Reply::Review(Review {
        items: ReviewItems::Decisions(rows),
        ..
    })) = run(Subject::User, &missing, history(&root, page))
    else {
        panic!()
    };
    assert_eq!(rows[0].action, ThreadAction::Ready);
    let page = ReviewPage::Rounds { after: 0 };
    let Ok(Reply::Review(Review {
        items: ReviewItems::Rounds(rows),
        ..
    })) = run(Subject::User, &missing, history(&root, page))
    else {
        panic!()
    };
    assert_eq!(rows, [(1, git().presentation), (2, revised().presentation)]);
    owner.change(2, None);
    assert_eq!(run(Subject::User, &missing, threads), Err(Failure::Denied));
}

pub(super) fn assign(root: &Draft) -> Request {
    Request::Assign {
        current: round(root, 1),
        expected_epoch: None,
        assignment_uuid: Some(SECOND.into()),
    }
}

pub(super) fn assigned(result: Result<Reply, Failure>) -> String {
    let Ok(Reply::Assignment(assignment)) = result else {
        panic!("{result:?}")
    };
    assert_eq!(assignment.assignment_uuid.as_deref(), Some(SECOND));
    assignment.epoch
}

pub(super) fn transition(
    root: &Draft,
    number: u32,
    version: u32,
    key: &str,
    action: ThreadAction,
    epoch: &str,
) -> Request {
    Request::Transition {
        assignment_epoch: matches!(action, ThreadAction::Ready).then(|| epoch.into()),
        current: round(root, number),
        thread_id: root.thread_id.clone(),
        expected_version: version,
        key: key.into(),
        action,
    }
}

#[test]
fn the_user_and_author_decide_on_the_same_ready_version() {
    use ThreadAction::*;
    let dir = tempdir().unwrap();
    let path = dir.path().join("db");
    let owner = Owner::working_rounds();
    let mut store = Store::open(&path, owner.clone()).unwrap();
    let mut run = |who, t: &Target, r| owner.run(&mut store, who, on(t, r));
    let root = draft(run(agent(FIRST), &git(), create(None, "root", "issue")));
    let uid = &root.message.review_uid;
    assert_eq!(
        run(
            agent(SECOND),
            &git(),
            transition(&root, 1, 0, "ready", Ready, "")
        ),
        Err(Failure::Denied)
    );
    receipt(run(agent(FIRST), &git(), publish(uid, "publish", &[&root])));
    let epoch = assigned(run(Subject::User, &git(), assign(&root)));
    let step = |n, v, k: &str, a| transition(&root, n, v, k, a, &epoch);
    assert_eq!(
        run(agent(FIRST), &git(), step(1, 0, "ready", Ready)),
        Err(Failure::Denied)
    );
    assert_eq!(
        run(agent(FIRST), &git(), step(1, 0, "accept", Accept)),
        Err(Failure::Conflict)
    );
    run(agent(SECOND), &git(), step(1, 0, "ready", Ready)).unwrap();
    run(agent(SECOND), &revised(), present(&root, 1, "r2", &epoch)).unwrap();
    assert_eq!(
        run(agent(FIRST), &revised(), step(2, 1, "accept", Accept)),
        Err(Failure::Conflict)
    );
    assert_eq!(
        run(agent(FIRST), &git(), step(1, 1, "accept", Accept)),
        Err(Failure::Missing)
    );
    let ready = run(agent(SECOND), &revised(), step(2, 1, "ready2", Ready)).unwrap();
    let response = draft(run(Subject::User, &revised(), reply(&root, 2, "q")));
    receipt(run(
        Subject::User,
        &revised(),
        publish(uid, "answer", &[&response]),
    ));
    let threads = history(&root, ReviewPage::Threads { after: 0 });
    let Ok(Reply::Review(Review {
        items: ReviewItems::Threads(rows),
        ..
    })) = run(Subject::User, &revised(), threads.clone())
    else {
        panic!()
    };
    assert_eq!(
        rows[0].root.author,
        Author::Agent {
            assignment_uuid: FIRST.into()
        }
    );
    assert!(rows[0].can_decide);
    assert_eq!(rows[0].version, 2);
    let mut other = revised();
    other.resource.source = Source::Git {
        repository: "repo".into(),
        worktree: "other".into(),
    };
    assert_eq!(
        run(Subject::User, &other, step(2, 2, "accept", Accept)),
        Err(Failure::Missing)
    );
    assert_eq!(
        run(agent(SECOND), &revised(), step(2, 2, "accept", Accept)),
        Err(Failure::Denied)
    );
    assert_eq!(
        run(
            agent(FIRST),
            &revised(),
            step(
                2,
                2,
                "return",
                Return {
                    explanation: "  ".into()
                }
            )
        ),
        Err(Failure::Invalid)
    );
    let back = step(
        2,
        2,
        "return",
        Return {
            explanation: "still fails".into(),
        },
    );
    owner.change(2, None);
    let revoked = step(
        2,
        2,
        "revoked",
        Return {
            explanation: "access was revoked".into(),
        },
    );
    assert_eq!(
        run(Subject::User, &revised(), revoked),
        Err(Failure::Denied)
    );
    drop(store);
    let mut store = Store::open(&path, owner.clone()).unwrap();
    let mut run = |who, r| owner.run(&mut store, who, on(&revised(), r));
    let Ok(Reply::Decision(d)) = run(Subject::User, back.clone()) else {
        panic!()
    };
    assert_eq!(d.author, Author::User);
    assert_eq!(d.version, 3);
    assert_eq!(d.current, round(&root, 2));
    assert_eq!(run(Subject::User, back), Ok(Reply::Decision(d)));
    assert_eq!(
        run(Subject::User, step(2, 2, "return", Accept)),
        Err(Failure::Conflict)
    );
    assert_eq!(
        run(agent(FIRST), step(2, 2, "accept", Accept)),
        Err(Failure::Conflict)
    );
    assert_eq!(run(agent(SECOND), step(2, 1, "ready2", Ready)), Ok(ready));
    run(agent(SECOND), step(2, 3, "ready3", Ready)).unwrap();
    run(
        Subject::User,
        Request::Assign {
            current: round(&root, 2),
            expected_epoch: Some(epoch.clone()),
            assignment_uuid: Some(FIRST.into()),
        },
    )
    .unwrap();
    let accepted = run(Subject::User, step(2, 4, "accept", Accept)).unwrap();
    assert!(matches!(accepted, Reply::Decision(d) if d.author == Author::User && d.version == 5));
    assert_eq!(
        run(agent(SECOND), step(2, 5, "ready4", Ready)),
        Err(Failure::Denied)
    );
    assert_eq!(
        run(agent(SECOND), step(2, 5, "reopen", Reopen)),
        Err(Failure::Denied)
    );
    let Ok(Reply::Review(Review {
        items: ReviewItems::Threads(rows),
        ..
    })) = run(Subject::User, threads)
    else {
        panic!()
    };
    assert_eq!(rows[0].closure, Some(Closure::Accepted));
    assert!(rows[0].can_reopen);
    run(agent(FIRST), step(2, 5, "reopen", Reopen)).unwrap();
    assert_eq!(
        run(Subject::User, step(2, 5, "reopen", Reopen)),
        Err(Failure::Conflict)
    );
    super::storage::checked(&Connection::open(path).unwrap());
}

#[test]
fn the_author_resolves_an_open_thread_and_the_user_can_reopen_it_without_code() {
    use ThreadAction::*;
    let dir = tempdir().unwrap();
    let owner = Owner::working_rounds();
    let mut store = Store::open(&dir.path().join("db"), owner.clone()).unwrap();
    let mut run = |who, t: &Target, r| owner.run(&mut store, who, on(t, r));
    let root = draft(run(agent(FIRST), &git(), create(None, "root", "issue")));
    let uid = &root.message.review_uid;
    let other = draft(run(agent(FIRST), &git(), create(Some(uid), "other", "b")));
    receipt(run(
        agent(FIRST),
        &git(),
        publish(uid, "p", &[&root, &other]),
    ));
    let answer = draft(run(agent(SECOND), &git(), reply(&root, 1, "answer")));
    receipt(run(agent(SECOND), &git(), publish(uid, "a", &[&answer])));
    let stored = Target {
        presentation: Presentation::Unavailable,
        ..git()
    };
    let step = |n, v, k: &str, a| transition(&root, n, v, k, a, "");

    // Nobody implements this review, and nobody but the author may close it.
    for who in [agent(SECOND), Subject::User] {
        assert_eq!(
            run(who, &git(), step(1, 0, "close", Resolve)),
            Err(Failure::Denied)
        );
    }
    let closed = run(agent(FIRST), &git(), step(1, 0, "close", Resolve)).unwrap();
    assert!(
        matches!(&closed, Reply::Decision(d) if d.version == 1 && d.action == Resolve && d.author
        == keepdeck_discussions_api::Author::Agent { assignment_uuid: FIRST.into() })
    );
    // A lost answer is given again. Another window has an old version.
    assert_eq!(
        run(agent(FIRST), &git(), step(1, 0, "close", Resolve)),
        Ok(closed)
    );
    assert_eq!(
        run(agent(FIRST), &git(), step(1, 0, "window", Resolve)),
        Err(Failure::Conflict)
    );
    let threads = history(&root, ReviewPage::Threads { after: 0 });
    let Ok(Reply::Review(Review {
        items: ReviewItems::Threads(rows),
        ..
    })) = run(agent(FIRST), &git(), threads)
    else {
        panic!()
    };
    assert_eq!(
        rows.iter()
            .map(|t| (
                t.status,
                t.closure,
                t.can_resolve,
                t.can_decide,
                t.can_reopen
            ))
            .collect::<Vec<_>>(),
        [
            (
                ThreadStatus::Closed,
                Some(Closure::Resolved),
                false,
                false,
                true
            ),
            (ThreadStatus::Open, None, true, false, false)
        ]
    );

    // Reopening judges no code and requires only the authorized checkout.
    let reopened = run(Subject::User, &stored, step(1, 1, "reopen", Reopen)).unwrap();
    assert!(matches!(&reopened, Reply::Decision(d) if d.author == Author::User && d.version == 2));
    assert_eq!(
        run(agent(FIRST), &stored, step(1, 2, "accept", Accept)),
        Err(Failure::Invalid)
    );
    // A fix marked ready in the meantime is for the author to check.
    let epoch = assigned(run(Subject::User, &git(), assign(&root)));
    let ready = transition(&root, 1, 2, "ready", Ready, &epoch);
    run(agent(SECOND), &git(), ready).unwrap();
    assert_eq!(
        run(agent(FIRST), &git(), step(1, 3, "late", Resolve)),
        Err(Failure::Conflict)
    );
    run(agent(SECOND), &revised(), present(&root, 1, "r2", &epoch)).unwrap();
    assert_eq!(
        run(agent(FIRST), &stored, step(1, 3, "late", Resolve)),
        Err(Failure::Conflict)
    );
    assert_eq!(
        run(Subject::User, &stored, step(1, 1, "reopen", Reopen)),
        Ok(reopened)
    );
    run(agent(FIRST), &stored, step(2, 3, "late", Resolve)).unwrap();
    // The other way round: the thread was closed before the fix was ready.
    let ready = transition(&root, 2, 3, "ready2", Ready, &epoch);
    assert_eq!(
        run(agent(SECOND), &revised(), ready),
        Err(Failure::Conflict)
    );
    assert_eq!(
        decided(run(agent(SECOND), &stored, decisions(&root))),
        [Resolve, Reopen, Ready, Resolve]
    );
}

#[test]
fn an_old_acceptance_is_still_one_beside_a_closing_without_a_check() {
    use ThreadAction::*;
    let dir = tempdir().unwrap();
    let path = dir.path().join("db");
    let owner = Owner::working_rounds();
    let mut store = Store::open(&path, owner.clone()).unwrap();
    let mut run = |who, r| owner.run(&mut store, who, on(&git(), r));
    let root = draft(run(agent(FIRST), create(None, "a", "a")));
    receipt(run(
        agent(FIRST),
        publish(&root.message.review_uid, "p", &[&root]),
    ));
    let epoch = assigned(run(Subject::User, assign(&root)));
    let step = |v, k: &str, a| transition(&root, 1, v, k, a, &epoch);
    run(agent(SECOND), step(0, "1", Ready)).unwrap();
    run(agent(FIRST), step(1, "2", Accept)).unwrap();
    drop(store);
    let db = Connection::open(&path).unwrap();
    restore_v17(&db);

    let mut store = Store::open(&path, owner.clone()).unwrap();
    let mut run = |who, r| owner.run(&mut store, who, on(&git(), r));
    run(agent(FIRST), step(2, "3", Reopen)).unwrap();
    run(agent(FIRST), step(3, "4", Resolve)).unwrap();
    assert_eq!(
        decided(run(agent(SECOND), decisions(&root))),
        [Ready, Accept, Reopen, Resolve]
    );
    super::storage::checked(&db);
}

fn decisions(root: &Draft) -> Request {
    let thread_id = root.thread_id.clone();
    history(
        root,
        ReviewPage::Decisions {
            thread_id,
            after: 0,
        },
    )
}

fn decided(answer: Result<Reply, Failure>) -> Vec<ThreadAction> {
    let Ok(Reply::Review(Review {
        items: ReviewItems::Decisions(rows),
        ..
    })) = answer
    else {
        panic!()
    };
    rows.into_iter().map(|d| d.action).collect()
}

fn round(root: &Draft, number: u32) -> ReviewRound {
    ReviewRound {
        review_uid: root.message.review_uid.clone(),
        number,
    }
}

pub(super) fn present(root: &Draft, number: u32, key: &str, epoch: &str) -> Request {
    Request::Present {
        assignment_epoch: Some(epoch.into()),
        current: round(root, number),
        confirmed: false,
        key: key.into(),
    }
}

pub(super) fn reply(root: &Draft, number: u32, key: &str) -> Request {
    Request::ReplyDraft {
        current: round(root, number),
        thread_id: root.thread_id.clone(),
        key: key.into(),
        body: "question".into(),
    }
}

pub(super) fn revised() -> Target {
    Target {
        presentation: Presentation::Git {
            snapshot: "cd".repeat(32),
        },
        ..git()
    }
}

#[test]
fn the_round_preview_and_write_share_the_persisted_comparison_origin() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("db");
    let owner = Owner::default();
    let before = "a".repeat(40);
    let original = GitProvenance {
        kind: GitComparisonKind::Branch,
        before: Some(before.clone()),
        after: Some("b".repeat(40)),
        base: Some(GitReviewBase {
            oid: before.clone(),
            reference: Some(b"refs/heads/main".to_vec()),
        }),
        branch: Some(b"feature".to_vec()),
    };
    owner.round_source(Some(original.clone()), None);
    let mut store = Store::open(&path, owner.clone()).unwrap();
    let mut run = |who, t: &Target, r| owner.run(&mut store, who, on(t, r));
    let root = draft(run(Subject::User, &git(), create(None, "root", "issue")));
    let uid = &root.message.review_uid;
    let closed = draft(run(
        Subject::User,
        &git(),
        create(Some(uid), "closed", "fixed"),
    ));
    receipt(run(
        Subject::User,
        &git(),
        publish(uid, "p", &[&root, &closed]),
    ));
    let epoch = assigned(run(Subject::User, &git(), assign(&root)));
    for (thread, key) in [(&root, "ready"), (&closed, "fixed")] {
        run(
            agent(SECOND),
            &git(),
            transition(thread, 1, 0, key, ThreadAction::Ready, &epoch),
        )
        .unwrap();
    }
    run(
        Subject::User,
        &git(),
        transition(&closed, 1, 1, "accept", ThreadAction::Accept, &epoch),
    )
    .unwrap();
    let preview = || Request::PreviewRound {
        current: round(&root, 1),
        assignment_epoch: None,
    };
    let write = |confirmed, key: &str| Request::Present {
        current: round(&root, 1),
        assignment_epoch: Some(epoch.clone()),
        confirmed,
        key: key.into(),
    };
    let verify = |reply, proposed, change| {
        assert_eq!(
            reply,
            Ok(Reply::RoundPreview(Box::new(RoundPreview {
                previous: Some(original.clone()),
                proposed: Some(proposed),
                change,
            })))
        )
    };

    let mut candidate = original.clone();
    candidate.after = Some("c".repeat(40));
    owner.round_source(Some(candidate.clone()), Some(true));
    verify(
        run(Subject::User, &revised(), preview()),
        candidate.clone(),
        RoundChange::Continue,
    );

    let working = GitProvenance {
        kind: GitComparisonKind::Working,
        after: None,
        base: None,
        ..candidate.clone()
    };
    let other_branch = GitProvenance {
        branch: Some(b"another-branch".to_vec()),
        ..candidate.clone()
    };
    for unrelated in [working, other_branch] {
        owner.round_source(Some(unrelated.clone()), Some(true));
        verify(
            run(Subject::User, &revised(), preview()),
            unrelated,
            RoundChange::Separate,
        );
        assert_eq!(
            run(Subject::User, &revised(), write(true, "other")),
            Err(Failure::Conflict)
        );
    }

    let mut other = revised();
    other.resource.source = Source::Git {
        repository: "repo".into(),
        worktree: "another".into(),
    };
    assert_eq!(run(Subject::User, &other, preview()), Err(Failure::Missing));

    let mut changed_base = candidate.clone();
    changed_base.base.as_mut().unwrap().reference = Some(b"refs/heads/stable".to_vec());
    owner.round_source(Some(changed_base.clone()), Some(true));
    verify(
        run(Subject::User, &revised(), preview()),
        changed_base,
        RoundChange::BaseChanged,
    );
    assert_eq!(
        run(agent(SECOND), &revised(), write(false, "base")),
        Err(Failure::Conflict)
    );

    owner.round_source(Some(candidate.clone()), Some(false));
    verify(
        run(Subject::User, &revised(), preview()),
        candidate.clone(),
        RoundChange::HistoryChanged,
    );
    assert_eq!(
        run(agent(SECOND), &revised(), write(true, "force")),
        Err(Failure::Denied)
    );
    assert_eq!(
        run(Subject::User, &revised(), write(false, "force")),
        Err(Failure::Conflict)
    );
    assert_eq!(
        run(Subject::User, &revised(), write(true, "force")),
        Ok(Reply::Round(round(&root, 2)))
    );
    assert_eq!(
        run(Subject::User, &revised(), write(true, "stale")),
        Err(Failure::Conflict)
    );
    let Ok(Reply::Review(Review {
        current,
        items: ReviewItems::Threads(threads),
        ..
    })) = run(
        Subject::User,
        &revised(),
        history(&root, ReviewPage::Threads { after: 0 }),
    )
    else {
        panic!()
    };
    assert_eq!(current, round(&root, 2));
    assert_eq!(threads.len(), 2);
    for (draft, status) in [(&root, ThreadStatus::Open), (&closed, ThreadStatus::Closed)] {
        let thread = threads
            .iter()
            .find(|thread| thread.root.revision == *draft)
            .unwrap();
        assert_eq!(thread.status, status);
    }

    drop(store);
    let mut store = Store::open(&path, owner.clone()).unwrap();
    for (number, source) in [(1, original), (2, candidate)] {
        assert_eq!(
            owner.run(
                &mut store,
                Subject::User,
                on(
                    &git(),
                    Request::RoundSource {
                        current: round(&root, number)
                    }
                )
            ),
            Ok(Reply::RoundSource(Some(source)))
        );
    }
    storage::checked(&Connection::open(path).unwrap());
}

#[test]
fn two_authors_reply_across_rounds_without_replacing_the_original_selection() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("db");
    let owner = Owner::working_rounds();
    let mut store = Store::open(&path, owner.clone()).unwrap();
    let mut run = |who, t: &Target, r| owner.run(&mut store, who, on(t, r));
    let root = draft(run(
        agent(FIRST),
        &git(),
        anchored(None, "root", selection(b"source", 7)),
    ));
    let uid = &root.message.review_uid;
    assert_eq!(
        run(agent(SECOND), &git(), reply(&root, 1, "reply")),
        Err(Failure::Missing)
    );
    assert_eq!(
        run(agent(SECOND), &revised(), present(&root, 1, "r2", "")),
        Err(Failure::Denied)
    );
    let first = receipt(run(agent(FIRST), &git(), publish(uid, "publish", &[&root])));
    let earlier = draft(run(
        agent(SECOND),
        &git(),
        anchored(Some(uid), "older", selection(b"later-removed.txt", 4)),
    ));
    let epoch = assigned(run(Subject::User, &git(), assign(&root)));
    assert_eq!(
        run(agent(FIRST), &revised(), present(&root, 1, "r2", &epoch)),
        Err(Failure::Denied)
    );
    assert_eq!(
        run(agent(SECOND), &git(), present(&root, 1, "r2", &epoch)),
        Err(Failure::Conflict)
    );
    owner.change(2, None);
    assert_eq!(
        run(agent(SECOND), &revised(), present(&root, 1, "r2", &epoch)),
        Err(Failure::Denied)
    );
    owner.change(3, None);
    assert_eq!(
        run(agent(SECOND), &revised(), present(&root, 1, "r2", &epoch)),
        Err(Failure::Denied)
    );
    drop(store);
    let mut store = Store::open(&path, owner.clone()).unwrap();
    let mut run = |who, t: &Target, r| owner.run(&mut store, who, on(t, r));
    assert_eq!(
        run(agent(SECOND), &revised(), present(&root, 1, "new", &epoch)),
        Err(Failure::Conflict)
    );
    assert_eq!(
        run(agent(SECOND), &revised(), present(&root, 1, "r2", &epoch)),
        Ok(Reply::Round(round(&root, 2)))
    );
    let a = draft(run(agent(SECOND), &revised(), reply(&root, 2, "reply")));
    let b = draft(run(Subject::User, &revised(), reply(&root, 2, "reply")));
    assert!(!root.is_reply);
    assert_ne!(a.message, b.message);
    for msg in [&a, &b] {
        assert!(msg.is_reply);
        assert_eq!(msg.thread_id, root.thread_id);
        assert_eq!(msg.anchor, root.anchor);
        assert_eq!(msg.round, 2);
    }
    assert_eq!(
        run(agent(FIRST), &revised(), published(uid)),
        Err(Failure::Missing)
    );
    let second = receipt(run(
        agent(SECOND),
        &revised(),
        publish(uid, "publish", &[&a]),
    ));
    assert_eq!(second.number, first.number);
    let Ok(Reply::Published { messages, .. }) = run(agent(FIRST), &revised(), published(uid))
    else {
        panic!()
    };
    assert_eq!(messages.len(), 1);
    assert_eq!(messages[0].revision, a);
    assert_eq!(
        run(agent(SECOND), &git(), present(&root, 2, "r2", &epoch)),
        Err(Failure::Conflict)
    );
    assert_eq!(
        run(agent(SECOND), &git(), present(&root, 2, "r3", &epoch)),
        Ok(Reply::Round(round(&root, 3)))
    );
    assert_eq!(
        run(agent(SECOND), &revised(), present(&root, 1, "r2", &epoch)),
        Ok(Reply::Round(round(&root, 2)))
    );
    assert_eq!(
        run(agent(SECOND), &revised(), reply(&root, 2, "reply")),
        Ok(Reply::Draft(a))
    );
    assert_eq!(
        run(Subject::User, &revised(), publish(uid, "late", &[&b])),
        Err(Failure::Conflict)
    );
    drop(store);
    restore_v14(&Connection::open(&path).unwrap());
    let mut store = Store::open(&path, owner.clone()).unwrap();
    let mut run = |who, t: &Target, r| owner.run(&mut store, who, on(t, r));
    let mut stored = git();
    stored.presentation = Presentation::Unavailable;
    let past = Request::PastDrafts {
        review_uid: uid.clone(),
        before: None,
    };
    assert_eq!(
        run(Subject::User, &stored, past.clone()),
        Ok(Reply::Drafts {
            items: vec![b.clone()],
            before: None
        }),
    );
    assert_eq!(
        run(agent(SECOND), &stored, past.clone()),
        Ok(Reply::Drafts {
            items: vec![earlier.clone()],
            before: None
        }),
    );
    let mut other = stored.clone();
    other.resource.source = Source::Git {
        repository: "repo".into(),
        worktree: "other".into(),
    };
    assert_eq!(
        run(Subject::User, &other, past.clone()),
        Ok(Reply::Drafts {
            items: vec![],
            before: None
        }),
    );
    let remove = Request::DiscardDraft {
        message: b.message.clone(),
        expected_version: b.version,
    };
    assert_eq!(
        run(agent(SECOND), &stored, remove.clone()),
        Err(Failure::Missing)
    );
    assert_eq!(
        run(Subject::User, &other, remove.clone()),
        Err(Failure::Missing)
    );
    assert_eq!(
        run(Subject::User, &stored, remove.clone()),
        Ok(Reply::DraftDiscarded)
    );
    assert_eq!(
        run(Subject::User, &stored, remove),
        Ok(Reply::DraftDiscarded)
    );
    assert_eq!(
        run(Subject::User, &revised(), reply(&root, 2, "reply")),
        Err(Failure::Missing)
    );
    assert_eq!(
        run(Subject::User, &stored, past),
        Ok(Reply::Drafts {
            items: vec![],
            before: None
        })
    );
    assert_eq!(
        run(agent(FIRST), &git(), create(Some(uid), "stale", "issue")),
        Err(Failure::Conflict)
    );
    assert_eq!(
        run(agent(FIRST), &git(), reply(&root, 1, "stale")),
        Err(Failure::Conflict)
    );
    let issue = draft(run(
        agent(FIRST),
        &git(),
        Request::Create {
            review: Some(round(&root, 3)),
            anchor: None,
            key: "new".into(),
            body: "issue".into(),
        },
    ));
    assert_ne!(issue.thread_id, root.thread_id);
    assert_eq!(
        receipt(run(agent(FIRST), &git(), publish(uid, "new", &[&issue]))).number,
        first.number
    );
    super::storage::checked(&Connection::open(path).unwrap());
}

#[test]
fn only_the_user_assigns_one_public_review_and_notices_do_not_grant_rights() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("db");
    let owner = Owner::default();
    let mut store = Store::open(&path, owner.clone()).unwrap();
    let mut run = |who, t: &Target, r| owner.run(&mut store, who, on(t, r));
    let root = draft(run(Subject::User, &git(), create(None, "root", "issue")));
    assert_eq!(
        run(Subject::User, &git(), assign(&root)),
        Err(Failure::Missing)
    );
    receipt(run(
        Subject::User,
        &git(),
        notices::send(
            &root,
            vec![keepdeck_discussions_api::Author::Agent {
                assignment_uuid: FIRST.into(),
            }],
        ),
    ));
    // A public review migrated from v8 has recipients but no implementer.
    drop(store);
    restore_v14(&Connection::open(&path).unwrap());
    Connection::open(&path)
        .unwrap()
        .execute_batch(
            "DROP INDEX private_positions; ALTER TABLE messages DROP COLUMN draft_scope; DROP INDEX author_position; ALTER TABLE messages DROP COLUMN draft_position;
             DROP TABLE thread_tasks; DROP TABLE review_assignments; ALTER TABLE rounds DROP COLUMN provenance;
             DROP TABLE review_inputs;
             PRAGMA user_version=8;",
        )
        .unwrap();
    let owner = Owner::working_rounds();
    let mut store = Store::open(&path, owner.clone()).unwrap();
    let mut run = |who, t: &Target, r| owner.run(&mut store, who, on(t, r));
    let threads = || history(&root, ReviewPage::Threads { after: 0 });
    let flags = |result| {
        let Ok(Reply::Review(Review {
            assignment,
            items: ReviewItems::Threads(rows),
            ..
        })) = result
        else {
            panic!()
        };
        (assignment, rows[0].can_mark_ready)
    };
    assert_eq!(flags(run(agent(FIRST), &git(), threads())), (None, false));
    assert_eq!(
        run(
            Subject::User,
            &git(),
            Request::RoundSource {
                current: round(&root, 1)
            }
        ),
        Ok(Reply::RoundSource(None))
    );
    let Ok(Reply::RoundPreview(preview)) = run(
        Subject::User,
        &revised(),
        Request::PreviewRound {
            current: round(&root, 1),
            assignment_epoch: None,
        },
    ) else {
        panic!("the migrated round can still be inspected")
    };
    assert_eq!(preview.change, RoundChange::Separate);
    assert_eq!(
        run(agent(SECOND), &git(), assign(&root)),
        Err(Failure::Denied)
    );
    let mut other = git();
    other.resource.workspace.push('x');
    assert_eq!(
        run(Subject::User, &other, assign(&root)),
        Err(Failure::Missing)
    );
    other = git();
    other.resource.source = Source::Git {
        repository: "repo".into(),
        worktree: "another".into(),
    };
    assert_eq!(
        run(Subject::User, &other, assign(&root)),
        Err(Failure::Missing)
    );
    owner.change(2, None);
    assert_eq!(
        run(Subject::User, &git(), assign(&root)),
        Err(Failure::Denied)
    );
    let epoch = assigned(run(Subject::User, &git(), assign(&root)));
    assert_eq!(
        run(Subject::User, &git(), assign(&root)),
        Err(Failure::Conflict)
    );
    let (active, ready) = flags(run(agent(SECOND), &git(), threads()));
    assert!(ready);
    assert_eq!(active.unwrap().epoch, epoch);
    assert!(!flags(run(agent(FIRST), &git(), threads())).1);
    assert_eq!(
        run(agent(FIRST), &revised(), present(&root, 1, "other", &epoch)),
        Err(Failure::Denied)
    );
    assert_eq!(
        run(agent(SECOND), &other, present(&root, 1, "other", &epoch)),
        Err(Failure::Denied)
    );
    let next = draft(run(Subject::User, &git(), create(None, "next", "other")));
    receipt(run(
        Subject::User,
        &git(),
        publish(&next.message.review_uid, "new", &[&next]),
    ));
    assert_eq!(
        run(
            agent(SECOND),
            &revised(),
            present(&next, 1, "other", &epoch)
        ),
        Err(Failure::Denied)
    );
    storage::checked(&Connection::open(&path).unwrap());
    owner
        .run(
            &mut store,
            Subject::Lifecycle,
            Operation::ForgetWorkspace {
                workspace: git().resource.workspace,
            },
        )
        .unwrap();
    storage::checked(&Connection::open(&path).unwrap());
}

#[test]
fn stored_public_reviews_allow_exact_revocation_without_a_live_file() {
    let dir = tempdir().unwrap();
    let owner = Owner::default();
    let mut store = Store::open(&dir.path().join("db"), owner.clone()).unwrap();
    let mut run = |who, t: &Target, r| owner.run(&mut store, who, on(t, r));
    let root = draft(run(Subject::User, &git(), create(None, "root", "issue")));
    let stored = Target {
        presentation: Presentation::Unavailable,
        ..git()
    };
    let catalog = || Request::Reviews { before: None };
    assert!(
        matches!(run(Subject::User, &stored, catalog()), Ok(Reply::Reviews { items, .. }) if items.is_empty())
    );
    receipt(run(
        Subject::User,
        &git(),
        publish(&root.message.review_uid, "p", &[&root]),
    ));
    assert!(
        matches!(run(Subject::User, &stored, catalog()), Ok(Reply::Reviews { items, .. }) if items.len() == 1)
    );
    assert_eq!(
        run(Subject::User, &stored, assign(&root)),
        Err(Failure::Invalid)
    );
    let epoch = assigned(run(Subject::User, &git(), assign(&root)));
    let revoke = |round_number| Request::Assign {
        current: round(&root, round_number),
        expected_epoch: Some(epoch.clone()),
        assignment_uuid: None,
    };
    let mut other = stored.clone();
    other.resource.workspace.push_str("-other");
    assert_eq!(run(Subject::User, &other, revoke(1)), Err(Failure::Missing));
    other = stored.clone();
    other.resource.source = Source::Git {
        repository: "repo".into(),
        worktree: "foreign".into(),
    };
    assert_eq!(run(Subject::User, &other, revoke(1)), Err(Failure::Missing));
    assert_eq!(run(agent(SECOND), &stored, revoke(1)), Err(Failure::Denied));
    assert_eq!(
        run(Subject::User, &stored, revoke(2)),
        Err(Failure::Conflict)
    );
    let Ok(Reply::Assignment(revoked)) = run(Subject::User, &stored, revoke(1)) else {
        panic!()
    };
    assert!(revoked.assignment_uuid.is_none());
    assert_ne!(revoked.epoch, epoch);
    assert_eq!(
        run(Subject::User, &stored, revoke(1)),
        Err(Failure::Conflict)
    );
    assert!(!store.with_current_assignment(
        &stored.resource,
        &root.message.review_uid,
        SECOND,
        &epoch,
        || panic!("old recipient")
    ));
}

#[test]
fn revocation_and_reassignment_invalidate_queued_writes_replays_and_delayed_delivery() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("db");
    let owner = Owner::working_rounds();
    let mut store = Store::open(&path, owner.clone()).unwrap();
    let mut run = |who, r| owner.run(&mut store, who, on(&git(), r));
    let root = draft(run(Subject::User, create(None, "root", "issue")));
    let uid = &root.message.review_uid;
    receipt(run(Subject::User, publish(uid, "p", &[&root])));
    let epoch = assigned(run(Subject::User, assign(&root)));
    let ready = transition(&root, 1, 0, "ready", ThreadAction::Ready, &epoch);
    run(agent(SECOND), ready.clone()).unwrap();
    let queued = on(&revised(), present(&root, 1, "next", &epoch));
    let grant = owner.issue(agent(SECOND), &queued);
    let change = |expected: &str, who: Option<&str>| {
        on(
            &git(),
            Request::Assign {
                current: round(&root, 1),
                expected_epoch: Some(expected.into()),
                assignment_uuid: who.map(str::to_owned),
            },
        )
    };
    let revoke = change(&epoch, None);
    let Reply::Assignment(revoked) = owner
        .run(&mut store, Subject::User, revoke.clone())
        .unwrap()
    else {
        panic!()
    };
    assert!(revoked.assignment_uuid.is_none());
    assert_ne!(revoked.epoch, epoch);
    drop(store);
    let mut store = Store::open(&path, owner.clone()).unwrap();
    // Even if an old deck could supply the same UUID after a restart,
    // a fresh connection cannot use the revoked grant or replay its receipt.
    assert!(
        !store.with_current_assignment(&git().resource, uid, SECOND, &epoch, || panic!(
            "old recipient"
        ))
    );
    assert_eq!(
        owner.run(&mut store, agent(SECOND), on(&git(), ready.clone())),
        Err(Failure::Denied)
    );
    assert_eq!(
        owner.run(&mut store, Subject::User, on(&git(), assign(&root))),
        Err(Failure::Conflict)
    );
    let fresh = assigned(owner.run(
        &mut store,
        Subject::User,
        change(&revoked.epoch, Some(SECOND)),
    ));
    assert_ne!(fresh, epoch);
    assert_eq!(
        owner.run(&mut store, Subject::User, revoke),
        Err(Failure::Conflict)
    );
    assert_eq!(
        store.execute(&grant, &queued, |_| panic!("old request delivered")),
        Err(Failure::Denied)
    );
    assert_eq!(
        owner.run(&mut store, agent(SECOND), on(&git(), ready)),
        Err(Failure::Denied)
    );
    assert!(!store
        .with_current_assignment(&git().resource, uid, SECOND, &epoch, || panic!("late send")));
    assert!(store.with_current_assignment(&git().resource, uid, SECOND, &fresh, || true));
    owner
        .run(
            &mut store,
            agent(SECOND),
            on(&revised(), present(&root, 1, "next", &fresh)),
        )
        .unwrap();
    assert_eq!(
        owner.run(&mut store, Subject::User, change(&fresh, None)),
        Err(Failure::Conflict)
    );
    storage::checked(&Connection::open(&path).unwrap());
}

#[test]
fn a_reply_notice_follows_its_published_root_and_only_that_thread_across_rounds() {
    use keepdeck_discussions_api::{Author, ReviewLink};
    let dir = tempdir().unwrap();
    let owner = Owner::working_rounds();
    let mut store = Store::open(&dir.path().join("db"), owner.clone()).unwrap();
    let mut run = |who, t: &Target, r| owner.run(&mut store, who, on(t, r));
    let root = draft(run(
        agent(FIRST),
        &git(),
        anchored(None, "root", selection(b"old.rs", 7)),
    ));
    let uid = &root.message.review_uid;
    let other = draft(run(
        agent(FIRST),
        &git(),
        create(Some(uid), "other", "other"),
    ));
    receipt(run(
        agent(FIRST),
        &git(),
        publish(uid, "start", &[&root, &other]),
    ));
    let epoch = assigned(run(Subject::User, &git(), assign(&root)));
    run(agent(SECOND), &revised(), present(&root, 1, "next", &epoch)).unwrap();
    let answer = draft(run(agent(SECOND), &revised(), reply(&root, 2, "reply")));
    draft(run(agent(SECOND), &revised(), reply(&root, 2, "private")));
    let batch = receipt(run(
        agent(SECOND),
        &revised(),
        notices::send(&answer, vec![Author::User]),
    ));
    let link = ReviewLink {
        workspace: git().resource.workspace,
        review_uid: uid.clone(),
        publication_id: batch.id,
    };
    let read = |issue: &Draft| Request::NoticeThread {
        link: link.clone(),
        thread_id: issue.thread_id.clone(),
        after: 0,
    };
    let mut current = Target {
        presentation: Presentation::Unavailable,
        ..git()
    };
    assert_eq!(
        run(Subject::User, &current, read(&other)),
        Err(Failure::Missing)
    );
    assert_eq!(
        run(agent(FIRST), &current, read(&root)),
        Err(Failure::Denied)
    );
    let bind = |issue: &Draft| Request::LinkTask {
        link: link.clone(),
        thread_id: issue.thread_id.clone(),
        task_uid: "task-uid-1".into(),
    };
    assert_eq!(
        run(Subject::User, &current, bind(&other)),
        Err(Failure::Missing)
    );
    assert_eq!(
        run(agent(SECOND), &current, bind(&root)),
        Err(Failure::Denied)
    );
    owner.change(2, None);
    assert_eq!(
        run(Subject::User, &current, bind(&root)),
        Err(Failure::Denied)
    );
    let Ok(Reply::NoticeThread { task_uids, .. }) = run(Subject::User, &current, read(&root))
    else {
        panic!()
    };
    assert!(task_uids.is_empty());
    for _ in 0..2 {
        assert_eq!(
            run(Subject::User, &current, bind(&root)),
            Ok(Reply::TaskLinked)
        );
    }
    drop(store);
    let path = dir.path().join("db");
    let mut store = Store::open(&path, owner.clone()).unwrap();
    let mut run = |who, t: &Target, r| owner.run(&mut store, who, on(t, r));
    let Ok(Reply::NoticeThread {
        task_uids,
        root: saved,
        replies,
        next: None,
    }) = run(Subject::User, &current, read(&root))
    else {
        panic!()
    };
    assert_eq!(task_uids, ["task-uid-1"]);
    storage::checked(&Connection::open(&path).unwrap());
    assert_eq!(saved.revision, root);
    assert_eq!(replies.len(), 1);
    assert_eq!(replies[0].revision, answer);
    current.resource.source = Source::Git {
        repository: "repo".into(),
        worktree: "foreign".into(),
    };
    assert_eq!(
        run(Subject::User, &current, bind(&root)),
        Err(Failure::Missing)
    );
    assert_eq!(
        run(Subject::User, &current, read(&root)),
        Err(Failure::Missing)
    );
}

#[test]
fn talk_reply_counts_survive_migration_and_stay_at_the_first_page_mark() {
    use keepdeck_discussions_api::{Author, Given, Mark, Slice, Talk};

    let dir = tempdir().unwrap();
    let path = dir.path().join("db");
    let owner = Owner::working_rounds();
    let mut store = Store::open(&path, owner.clone()).unwrap();
    let root = draft(owner.run(
        &mut store,
        agent(FIRST),
        on(&git(), create(None, "root", "note")),
    ));
    let uid = &root.message.review_uid;
    receipt(owner.run(
        &mut store,
        agent(FIRST),
        on(&git(), publish(uid, "root-public", &[&root])),
    ));
    let epoch = assigned(owner.run(&mut store, Subject::User, on(&git(), assign(&root))));
    owner
        .run(
            &mut store,
            agent(SECOND),
            on(
                &git(),
                transition(&root, 1, 0, "ready", ThreadAction::Ready, &epoch),
            ),
        )
        .unwrap();
    let mut expected = Vec::new();
    for i in 0..130 {
        expected.push(draft(owner.run(
            &mut store,
            agent(SECOND),
            on(&git(), reply(&root, 1, &format!("old-{i}"))),
        )));
    }
    let publish_old = publish(
        uid,
        "old-public",
        &expected.iter().rev().collect::<Vec<_>>(),
    );
    receipt(owner.run(&mut store, agent(SECOND), on(&git(), publish_old)));
    let late = draft(owner.run(
        &mut store,
        agent(SECOND),
        on(&git(), reply(&root, 1, "late")),
    ));
    let discarded = draft(owner.run(
        &mut store,
        agent(SECOND),
        on(&git(), reply(&root, 1, "discarded")),
    ));

    let other = draft(owner.run(
        &mut store,
        Subject::User,
        on(&git(), create(Some(uid), "notice", "other thread")),
    ));
    let notice = receipt(owner.run(
        &mut store,
        Subject::User,
        on(
            &git(),
            notices::send(
                &other,
                vec![Author::Agent {
                    assignment_uuid: FIRST.into(),
                }],
            ),
        ),
    ));
    let notice_replies: Vec<_> = (0..3)
        .map(|i| {
            draft(owner.run(
                &mut store,
                agent(SECOND),
                on(&git(), reply(&other, 1, &format!("notice-{i}"))),
            ))
        })
        .collect();
    receipt(owner.run(
        &mut store,
        agent(SECOND),
        on(
            &git(),
            publish(
                uid,
                "notice-replies",
                &notice_replies.iter().collect::<Vec<_>>(),
            ),
        ),
    ));

    drop(store);
    restore_v15(&Connection::open(&path).unwrap());
    let mut store = Store::open(&path, owner.clone()).unwrap();
    let read = |store: &mut Store<Owner>, slice, after, until, room| {
        let Reply::Talk(talk) = owner
            .run(
                store,
                agent(FIRST),
                on(
                    &git(),
                    Request::Talk {
                        review_uid: uid.clone(),
                        slice,
                        after,
                        until,
                        room,
                    },
                ),
            )
            .unwrap()
        else {
            panic!("expected published discussion");
        };
        talk
    };
    let opened = read(
        &mut store,
        Slice::Publication {
            publication_id: notice.id,
        },
        Given::default(),
        None,
        4096,
    );
    assert!(!opened.more);
    assert_eq!(opened.messages.len(), 1);
    let item = &opened.messages[0];
    assert_eq!(item.message.revision, other);
    assert_eq!(item.replies, 3);
    assert_eq!(opened.mark.message, item.at.message);

    let updates = |store: &mut Store<Owner>, seen: Mark| {
        read(
            store,
            Slice::Since(seen),
            Given {
                message: seen.message,
                decision: seen.decision,
            },
            None,
            4096,
        )
    };
    let received = updates(&mut store, opened.mark);
    assert!(!received.more);
    assert_eq!(
        received
            .messages
            .iter()
            .map(|said| &said.message.revision)
            .collect::<Vec<_>>(),
        notice_replies.iter().collect::<Vec<_>>(),
    );
    let next = updates(&mut store, received.mark);
    assert!(!next.more);
    assert!(next.messages.is_empty());

    let thread = || Slice::Thread {
        thread_id: root.thread_id.clone(),
    };
    let Talk {
        messages,
        mark,
        more: true,
        ..
    } = read(&mut store, thread(), Given::default(), None, 4096)
    else {
        panic!("expected a continuation");
    };
    assert_eq!(messages.len(), 128);
    assert_eq!(messages[0].message.revision, root);
    for (said, written) in messages[1..].iter().zip(expected.iter().rev()) {
        assert_eq!(&said.message.revision, written);
    }
    assert!(messages.iter().all(|said| said.replies == 130
        && said.status == ThreadStatus::Ready
        && said.version == 1));

    owner
        .run(
            &mut store,
            agent(SECOND),
            on(
                &git(),
                Request::DiscardDraft {
                    message: discarded.message,
                    expected_version: discarded.version,
                },
            ),
        )
        .unwrap();
    let before_publish = read(&mut store, thread(), Given::default(), None, 1);
    assert_eq!(before_publish.messages[0].replies, 130);
    let send = on(&git(), publish(uid, "late-public", &[&late]));
    let saved = receipt(owner.run(&mut store, agent(SECOND), send.clone()));
    assert_eq!(receipt(owner.run(&mut store, agent(SECOND), send)), saved);

    let after = messages.last().unwrap().at;
    let tail = read(&mut store, thread(), after, Some(mark), 4096);
    assert!(!tail.more);
    assert_eq!(tail.mark, mark);
    assert_eq!(tail.messages.len(), 3);
    for (said, written) in tail.messages.iter().zip(expected[..3].iter().rev()) {
        assert_eq!(&said.message.revision, written);
        assert_eq!(said.replies, 130);
    }

    drop(store);
    let mut store = Store::open(&path, owner.clone()).unwrap();
    let now = read(&mut store, thread(), after, None, 4096);
    assert!(!now.more);
    assert_eq!(now.messages.len(), 4);
    assert_eq!(now.messages.last().unwrap().message.revision, late);
    assert!(now.messages.iter().all(|said| said.replies == 131));
}
