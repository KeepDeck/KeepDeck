use super::anchors::{anchored, git, selection};
use super::publication::{publish, published, receipt};
use super::*;
use keepdeck_discussions_api::{
    Review, ReviewItems, ReviewPage, ReviewRound, ThreadAction, ThreadStatus,
};

#[test]
fn parallel_reviews_have_distinct_numbers_and_discovery_stops_at_the_work_boundary() {
    let dir = tempdir().unwrap();
    let owner = Owner::default();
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
            run(agent(SECOND), &revised(), present(&root, 1, "r2")).unwrap();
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

fn history(root: &Draft, page: ReviewPage) -> Request {
    Request::Review {
        review_uid: root.message.review_uid.clone(),
        page,
    }
}

#[test]
fn history_is_paged_by_publication_and_excludes_private_or_foreign_content() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("db");
    let owner = Owner::default();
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
    run(agent(SECOND), &revised(), present(&root, 1, "r2")).unwrap();
    run(
        agent(SECOND),
        &revised(),
        transition(&root, 2, 0, "ready", ThreadAction::Ready),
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
    owner.change(3, None);
    assert_eq!(run(Subject::User, &missing, threads), Err(Failure::Denied));
}

fn transition(root: &Draft, number: u32, version: u32, key: &str, action: ThreadAction) -> Request {
    Request::Transition {
        current: round(root, number),
        thread_id: root.thread_id.clone(),
        expected_version: version,
        key: key.into(),
        action,
    }
}

#[test]
fn only_the_author_decides_on_the_ready_round_and_racing_replies_do_not_change_it() {
    use ThreadAction::*;
    let dir = tempdir().unwrap();
    let path = dir.path().join("db");
    let owner = Owner::default();
    let mut store = Store::open(&path, owner.clone()).unwrap();
    let mut run = |who, t: &Target, r| owner.run(&mut store, who, on(t, r));
    let root = draft(run(agent(FIRST), &git(), create(None, "root", "issue")));
    let uid = &root.message.review_uid;
    let step = |n, v, k: &str, a| transition(&root, n, v, k, a);
    assert_eq!(
        run(agent(SECOND), &git(), step(1, 0, "ready", Ready)),
        Err(Failure::Missing)
    );
    receipt(run(agent(FIRST), &git(), publish(uid, "publish", &[&root])));
    assert_eq!(
        run(agent(FIRST), &git(), step(1, 0, "ready", Ready)),
        Err(Failure::Denied)
    );
    assert_eq!(
        run(agent(FIRST), &git(), step(1, 0, "accept", Accept)),
        Err(Failure::Conflict)
    );
    run(agent(SECOND), &git(), step(1, 0, "ready", Ready)).unwrap();
    run(agent(SECOND), &revised(), present(&root, 1, "r2")).unwrap();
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
    assert_eq!(
        run(Subject::User, &revised(), step(2, 2, "accept", Accept)),
        Err(Failure::Denied)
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
    owner.change(3, None);
    assert_eq!(
        run(agent(FIRST), &revised(), back.clone()),
        Err(Failure::Denied)
    );
    drop(store);
    let mut store = Store::open(&path, owner.clone()).unwrap();
    let mut run = |who, r| owner.run(&mut store, who, on(&revised(), r));
    let Ok(Reply::Decision(d)) = run(agent(FIRST), back) else {
        panic!()
    };
    assert_eq!(d.version, 3);
    assert_eq!(d.current, round(&root, 2));
    assert_eq!(
        run(agent(FIRST), step(2, 2, "return", Accept)),
        Err(Failure::Conflict)
    );
    assert_eq!(
        run(agent(FIRST), step(2, 2, "accept", Accept)),
        Err(Failure::Conflict)
    );
    assert_eq!(run(agent(SECOND), step(2, 1, "ready2", Ready)), Ok(ready));
    run(agent(SECOND), step(2, 3, "ready3", Ready)).unwrap();
    run(agent(FIRST), step(2, 4, "accept", Accept)).unwrap();
    assert_eq!(
        run(agent(SECOND), step(2, 5, "ready4", Ready)),
        Err(Failure::Conflict)
    );
    assert_eq!(
        run(Subject::User, step(2, 5, "reopen", Reopen)),
        Err(Failure::Denied)
    );
    run(agent(FIRST), step(2, 5, "reopen", Reopen)).unwrap();
    super::storage::checked(&Connection::open(path).unwrap());
}

fn round(root: &Draft, number: u32) -> ReviewRound {
    ReviewRound {
        review_uid: root.message.review_uid.clone(),
        number,
    }
}

fn present(root: &Draft, number: u32, key: &str) -> Request {
    Request::Present {
        current: round(root, number),
        key: key.into(),
    }
}

fn reply(root: &Draft, number: u32, key: &str) -> Request {
    Request::ReplyDraft {
        current: round(root, number),
        thread_id: root.thread_id.clone(),
        key: key.into(),
        body: "question".into(),
    }
}

fn revised() -> Target {
    Target {
        presentation: Presentation::Git {
            snapshot: "cd".repeat(32),
        },
        ..git()
    }
}

#[test]
fn two_authors_reply_across_rounds_without_replacing_the_original_selection() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("db");
    let owner = Owner::default();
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
        run(agent(SECOND), &revised(), present(&root, 1, "r2")),
        Err(Failure::Missing)
    );
    let first = receipt(run(agent(FIRST), &git(), publish(uid, "publish", &[&root])));
    assert_eq!(
        run(agent(FIRST), &revised(), present(&root, 1, "r2")),
        Err(Failure::Denied)
    );
    assert_eq!(
        run(agent(SECOND), &git(), present(&root, 1, "r2")),
        Err(Failure::Conflict)
    );
    owner.change(2, None);
    assert_eq!(
        run(agent(SECOND), &revised(), present(&root, 1, "r2")),
        Err(Failure::Denied)
    );
    owner.change(3, None);
    assert_eq!(
        run(agent(SECOND), &revised(), present(&root, 1, "r2")),
        Err(Failure::Denied)
    );
    drop(store);
    let mut store = Store::open(&path, owner.clone()).unwrap();
    let mut run = |who, t: &Target, r| owner.run(&mut store, who, on(t, r));
    assert_eq!(
        run(agent(SECOND), &revised(), present(&root, 1, "new")),
        Err(Failure::Conflict)
    );
    assert_eq!(
        run(agent(SECOND), &revised(), present(&root, 1, "r2")),
        Ok(Reply::Round(round(&root, 2)))
    );
    let a = draft(run(agent(SECOND), &revised(), reply(&root, 2, "reply")));
    let b = draft(run(Subject::User, &revised(), reply(&root, 2, "reply")));
    assert_ne!(a.message, b.message);
    for msg in [&a, &b] {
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
        run(agent(SECOND), &git(), present(&root, 2, "r2")),
        Err(Failure::Conflict)
    );
    assert_eq!(
        run(agent(SECOND), &git(), present(&root, 2, "r3")),
        Ok(Reply::Round(round(&root, 3)))
    );
    assert_eq!(
        run(agent(SECOND), &revised(), present(&root, 1, "r2")),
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
