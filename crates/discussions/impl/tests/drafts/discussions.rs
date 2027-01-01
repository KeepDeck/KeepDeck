use super::anchors::{anchored, git, selection};
use super::publication::{publish, receipt};
use super::rounds::{assign, assigned, present, reply, revised, transition};
use super::*;
use keepdeck_discussions_api::{DiscussionPlace, Discussions, ThreadAction, ThreadStatus};

#[test]
fn threads_of_every_public_review_are_read_in_order_and_only_by_their_own_checkout() {
    let dir = tempdir().unwrap();
    let owner = Owner::working_rounds();
    let mut store = Store::open(&dir.path().join("db"), owner.clone()).unwrap();
    let mut run = |who, t: &Target, r| owner.run(&mut store, who, on(t, r));
    let stored = Target {
        presentation: Presentation::Unavailable,
        ..git()
    };
    let mut foreign = git();
    foreign.resource.source = Source::Git {
        repository: "repo".into(),
        worktree: "other".into(),
    };

    // Seventeen threads on the first snapshot. The review then moves on.
    let root = draft(run(
        agent(FIRST),
        &git(),
        anchored(None, "root", selection(b"old.rs", 7)),
    ));
    let uid = &root.message.review_uid;
    let mut batch = vec![root.clone()];
    for i in 0..16 {
        batch.push(draft(run(
            agent(FIRST),
            &git(),
            create(Some(uid), &format!("note {i}"), "note"),
        )));
    }
    draft(run(
        agent(FIRST),
        &git(),
        create(Some(uid), "private", "secret"),
    ));
    receipt(run(
        agent(FIRST),
        &git(),
        publish(uid, "first", &batch.iter().collect::<Vec<_>>()),
    ));
    let epoch = assigned(run(Subject::User, &git(), assign(&root)));
    run(agent(SECOND), &revised(), present(&root, 1, "r2", &epoch)).unwrap();
    run(
        agent(SECOND),
        &revised(),
        transition(&root, 2, 0, "ready", ThreadAction::Ready, &epoch),
    )
    .unwrap();
    let answer = draft(run(agent(SECOND), &revised(), reply(&root, 2, "answer")));
    draft(run(agent(SECOND), &revised(), reply(&root, 2, "unsent")));
    receipt(run(
        agent(SECOND),
        &revised(),
        publish(uid, "answer", &[&answer]),
    ));

    let other = draft(run(agent(FIRST), &foreign, create(None, "other", "other")));
    receipt(run(
        agent(FIRST),
        &foreign,
        publish(&other.message.review_uid, "other", &[&other]),
    ));

    let newest = draft(run(Subject::User, &git(), create(None, "newest", "newest")));
    receipt(run(
        Subject::User,
        &git(),
        publish(&newest.message.review_uid, "newest", &[&newest]),
    ));
    let epoch = assigned(run(Subject::User, &git(), assign(&newest)));
    for (who, version, action) in [
        (agent(SECOND), 0, ThreadAction::Ready),
        (Subject::User, 1, ThreadAction::Accept),
    ] {
        let key = format!("newest {version}");
        let step = transition(&newest, 1, version, &key, action, &epoch);
        run(who, &git(), step).unwrap();
    }

    let all = |after| Request::Discussions { after };
    let Ok(Reply::Discussions(Discussions {
        reviews,
        threads,
        next: Some(next),
    })) = run(Subject::User, &stored, all(None))
    else {
        panic!()
    };
    let numbers = |reviews: &[keepdeck_discussions_api::DiscussedReview]| {
        reviews
            .iter()
            .map(|r| (r.review.number, r.review.current.number))
            .collect::<Vec<_>>()
    };
    // The review in the other checkout took number 2.
    assert_eq!(numbers(&reviews), [(3, 1), (1, 2)]);
    assert_eq!(reviews[1].review.presentation, revised().presentation);
    assert_eq!(
        reviews[1].provenance.as_ref().unwrap().branch.as_deref(),
        Some(&b"feature"[..])
    );
    assert_eq!(threads.len(), 16);
    assert_eq!(threads[0].thread.root.revision, newest);
    assert_eq!(threads[0].thread.status, ThreadStatus::Closed);
    let first = &threads[1];
    assert_eq!(first.thread.root.revision, root);
    assert_eq!(first.thread.status, ThreadStatus::Ready);
    assert_eq!(first.replies, 1);
    assert_eq!(first.presentation, git().presentation);
    assert!(threads.iter().all(|t| !(t.thread.can_mark_ready
        || t.thread.can_decide
        || t.thread.can_resolve
        || t.thread.can_reopen)));

    let Ok(Reply::Discussions(rest)) = run(Subject::User, &stored, all(Some(next))) else {
        panic!()
    };
    // A page names its reviews again: the reader may have dropped the last.
    assert_eq!(numbers(&rest.reviews), [(1, 2)]);
    let read: Vec<_> = threads[1..]
        .iter()
        .chain(&rest.threads)
        .map(|t| &t.thread.root.revision)
        .collect();
    assert_eq!(read, batch.iter().collect::<Vec<_>>());
    assert_eq!(rest.next, None);

    let count = |after| Request::OpenDiscussions { after };
    let open = |open| Ok(Reply::OpenDiscussions { open, next: None });
    assert_eq!(run(Subject::User, &stored, count(None)), open(17));
    assert_eq!(run(Subject::User, &stored, count(Some(next))), open(2));

    for request in [all(None), count(None)] {
        assert_eq!(
            run(agent(FIRST), &stored, request.clone()),
            Err(Failure::Denied)
        );
        assert_eq!(run(Subject::User, &git(), request), Err(Failure::Invalid));
    }
    let nowhere = DiscussionPlace {
        review: 0,
        message: 0,
    };
    assert_eq!(
        run(Subject::User, &stored, all(Some(nowhere))),
        Err(Failure::Invalid)
    );
}
