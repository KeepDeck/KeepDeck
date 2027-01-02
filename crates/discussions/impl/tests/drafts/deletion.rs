use super::anchors::{anchored, git, selection};
use super::input::{input, list, remember, write};
use super::notices::send;
use super::publication::{publish, published, receipt};
use super::rounds::{assign, assigned, history, reply, transition};
use super::*;
use keepdeck_discussions_api::{
    DiscussionAt, DiscussionPage, DiscussionScope, Discussions, Given, InputEdit, InputSide, PublishedMessage,
    Review, ReviewInput, ReviewItems, ReviewLink, ReviewPage, ReviewRound, Slice, Talk, Thread,
    ThreadAction, ThreadStatus,
};

fn delete(comment: &Draft) -> Request {
    Request::DeleteComment {
        message: comment.message.clone(),
    }
}

fn stored() -> Target {
    Target {
        presentation: Presentation::Unavailable,
        ..git()
    }
}

fn threads(answer: Result<Reply, Failure>) -> Vec<Thread> {
    let Ok(Reply::Review(Review {
        items: ReviewItems::Threads(rows),
        ..
    })) = answer
    else {
        panic!("{answer:?}")
    };
    rows
}

fn replies(answer: Result<Reply, Failure>) -> Vec<PublishedMessage> {
    let Ok(Reply::Review(Review {
        items: ReviewItems::Replies(rows),
        ..
    })) = answer
    else {
        panic!("{answer:?}")
    };
    rows
}

#[test]
fn only_the_author_deletes_a_comment_and_its_thread_goes_on_without_the_text() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("db");
    let owner = Owner::working_rounds();
    let mut store = Store::open(&path, owner.clone()).unwrap();
    let mut run = |who, t: &Target, r| owner.run(&mut store, who, on(t, r));

    let create_root = anchored(None, "root", selection(b"old.rs", 7));
    let root = draft(run(agent(FIRST), &git(), create_root.clone()));
    let uid = &root.message.review_uid;
    let edit_root = edit(&root.message, 1, "edit", "second wording");
    let root = draft(run(agent(FIRST), &git(), edit_root.clone()));
    let batch = receipt(run(agent(FIRST), &git(), send(&root, vec![Author::User])));
    let epoch = assigned(run(Subject::User, &git(), assign(&root)));
    let theirs = draft(run(agent(SECOND), &git(), reply(&root, 1, "theirs")));
    receipt(run(
        agent(SECOND),
        &git(),
        publish(uid, "theirs", &[&theirs]),
    ));
    let mine = draft(run(Subject::User, &git(), reply(&root, 1, "mine")));
    receipt(run(Subject::User, &git(), publish(uid, "mine", &[&mine])));
    run(
        agent(SECOND),
        &git(),
        transition(&root, 1, 0, "ready", ThreadAction::Ready, &epoch),
    )
    .unwrap();
    let unpublished = draft(run(
        agent(FIRST),
        &git(),
        create(Some(uid), "draft", "private"),
    ));

    // The user may decide on this thread, and still not delete its root.
    for other in [Subject::User, agent(SECOND)] {
        assert_eq!(run(other, &stored(), delete(&root)), Err(Failure::Denied));
    }
    let mut elsewhere = stored();
    elsewhere.resource.source = Source::Git {
        repository: "repo".into(),
        worktree: "other".into(),
    };
    for (place, comment) in [(elsewhere, &root), (stored(), &unpublished)] {
        assert_eq!(
            run(agent(FIRST), &place, delete(comment)),
            Err(Failure::Missing)
        );
    }
    // Access lost before the commit leaves the comment as it was.
    owner.change(2, None);
    assert_eq!(
        run(agent(FIRST), &stored(), delete(&root)),
        Err(Failure::Denied)
    );
    let list_threads = history(&root, ReviewPage::Threads { after: 0 });
    let before = threads(run(Subject::User, &git(), list_threads.clone()));
    assert!(!before[0].root.deleted);
    assert_eq!(before[0].root.revision.body, "second wording");

    // The answer is lost after the commit. A retry finds it done.
    owner.change(3, None);
    assert_eq!(
        run(agent(FIRST), &stored(), delete(&root)),
        Err(Failure::Denied)
    );
    assert_eq!(
        run(agent(FIRST), &stored(), delete(&root)),
        Ok(Reply::CommentDeleted)
    );
    drop(store);
    let mut store = Store::open(&path, owner.clone()).unwrap();
    let mut run = |who, t: &Target, r| owner.run(&mut store, who, on(t, r));

    let after = threads(run(Subject::User, &git(), list_threads));
    let mut expected = before;
    expected[0].root.deleted = true;
    expected[0].root.revision.body.clear();
    assert_eq!(after, expected);
    assert_eq!(after[0].status, ThreadStatus::Ready);
    let whole_list = Request::Discussions {
        of: DiscussionScope::Review(uid.clone()),
        open_only: true,
        page: DiscussionPage::First,
    };
    let Ok(Reply::Discussions(found)) = run(Subject::User, &stored(), whole_list) else {
        panic!()
    };
    let listed = &found.threads[0];
    assert_eq!((listed.deleted, listed.preview.as_str()), (true, ""));
    assert_eq!((listed.replies, listed.status), (2, ThreadStatus::Ready));
    let page = ReviewPage::Replies {
        thread_id: root.thread_id.clone(),
        after: 0,
    };
    let rest = replies(run(Subject::User, &stored(), history(&root, page)));
    assert!(rest.iter().all(|post| !post.deleted));
    assert_eq!(
        rest.into_iter().map(|p| p.revision).collect::<Vec<_>>(),
        [theirs, mine.clone()]
    );

    // A link from before and both of its readings.
    let link = ReviewLink {
        workspace: "workspace".into(),
        review_uid: uid.clone(),
        publication_id: batch.id.clone(),
    };
    let Ok(Reply::Linked { messages, .. }) = run(Subject::User, &git(), Request::Open { link })
    else {
        panic!()
    };
    let talk = Request::Talk {
        review_uid: uid.clone(),
        slice: Slice::Publication {
            publication_id: batch.id,
        },
        after: Given::default(),
        until: None,
        room: 1000,
    };
    let Ok(Reply::Talk(talk)) = run(Subject::User, &stored(), talk) else {
        panic!()
    };
    let Ok(Reply::Published { messages: all, .. }) = run(Subject::User, &git(), published(uid))
    else {
        panic!()
    };
    for post in [&messages[0], &talk.messages[0].message, &all[0]] {
        assert_eq!(post, &after[0].root);
    }
    // Nor do the requests that once wrote it.
    for old in [create_root, edit_root] {
        assert_eq!(run(agent(FIRST), &git(), old), Err(Failure::Missing));
    }
    run(
        Subject::User,
        &git(),
        transition(&root, 1, 1, "accept", ThreadAction::Accept, ""),
    )
    .unwrap();

    // An editor that another window left open on a published comment.
    let round = ReviewRound {
        review_uid: uid.clone(),
        number: 1,
    };
    let mut editor = input(SECOND, "mine again", "old.rs", InputSide::After, &round);
    editor.edit = Some(InputEdit {
        message: mine.message.clone(),
        version: 1,
    });
    let (revision, _) = list(&owner, &mut store, &git());
    let before = write(&owner, &mut store, remember(&git(), &revision, &editor));
    assert_eq!(
        owner.run(&mut store, Subject::User, on(&stored(), delete(&mine))),
        Ok(Reply::CommentDeleted)
    );
    let (revision, editors) = list(&owner, &mut store, &git());
    assert!(editors.is_empty());
    // That window was moving it to another place, where it edits nothing.
    let moved = ReviewInput {
        edit: None,
        ..editor.clone()
    };
    for late in [
        remember(&git(), &before, &moved),
        remember(&git(), &revision, &editor),
    ] {
        assert_eq!(
            owner.run(&mut store, Subject::User, late),
            Err(Failure::Conflict)
        );
    }
    // Asked again, the deletion leaves what has been written since alone.
    let other = input(FIRST, "a new comment", "old.rs", InputSide::After, &round);
    let written = write(&owner, &mut store, remember(&git(), &revision, &other));
    assert_eq!(
        owner.run(&mut store, Subject::User, on(&stored(), delete(&mine))),
        Ok(Reply::CommentDeleted)
    );
    assert_eq!(list(&owner, &mut store, &git()), (written, vec![other]));

    drop(store);
    let db = Connection::open(&path).unwrap();
    let kept: i64 = db
        .query_row(
            "SELECT count(*) FROM revisions WHERE body<>'' AND message IN (?1,?2)",
            [&root.message.message_id, &mine.message.message_id],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(kept, 0);
    storage::checked(&db);
}

#[test]
fn deleted_replies_leave_the_count_and_keep_their_places_in_a_store_made_before() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("db");
    let owner = Owner::working_rounds();
    let mut store = Store::open(&path, owner.clone()).unwrap();
    let mut run = |t: &Target, r| owner.run(&mut store, Subject::User, on(t, r));
    let root = draft(run(&git(), create(None, "root", "root")));
    let uid = &root.message.review_uid;
    receipt(run(&git(), publish(uid, "root", &[&root])));
    let mut answers: Vec<_> = (0..3)
        .map(|n| draft(run(&git(), reply(&root, 1, &format!("answer {n}")))))
        .collect();
    receipt(run(
        &git(),
        publish(uid, "first", &answers.iter().collect::<Vec<_>>()),
    ));
    drop(store);
    restore_v19(&Connection::open(&path).unwrap());
    let mut store = Store::open(&path, owner.clone()).unwrap();
    let mut run = |t: &Target, r| owner.run(&mut store, Subject::User, on(t, r));

    let talk = |after, until, room| Request::Talk {
        review_uid: uid.clone(),
        slice: Slice::Thread {
            thread_id: root.thread_id.clone(),
        },
        after,
        until,
        room,
    };
    let said = |answer: Result<Reply, Failure>| -> Talk {
        let Ok(Reply::Talk(talk)) = answer else {
            panic!("{answer:?}")
        };
        talk
    };
    let listed = Request::Discussions {
        of: DiscussionScope::Review(uid.clone()),
        open_only: false,
        page: DiscussionPage::First,
    };
    let discussions = |answer: Result<Reply, Failure>| -> Discussions {
        let Ok(Reply::Discussions(page)) = answer else {
            panic!("{answer:?}")
        };
        page
    };

    // A reading that began with three replies.
    let first = said(run(&stored(), talk(Given::default(), None, 1)));
    assert_eq!(first.messages[0].replies, 3);
    let began = first.messages[0].at;
    let more: Vec<_> = (3..40)
        .map(|n| draft(run(&git(), reply(&root, 1, &format!("answer {n}")))))
        .collect();
    receipt(run(
        &git(),
        publish(uid, "later", &more.iter().collect::<Vec<_>>()),
    ));
    answers.extend(more);
    let before = discussions(run(&stored(), listed.clone())).totals;
    run(&stored(), delete(&answers[1])).unwrap();
    let now = discussions(run(&stored(), listed.clone())).totals;
    assert_eq!(now.open, before.open);
    assert!(now.revision > before.revision);

    // Numbers on both sides of the blocks of sixteen, and then all of them.
    let mut gone = vec![2];
    let edges = [4, 15, 16, 17, 18, 31, 32, 33, 40];
    for number in edges.into_iter().chain(1..=40) {
        if gone.contains(&number) {
            continue;
        }
        run(&stored(), delete(&answers[number - 1])).unwrap();
        gone.push(number);
        let thread = &discussions(run(&stored(), listed.clone())).threads[0];
        assert_eq!(thread.replies as usize, 40 - gone.len());
        assert_eq!(thread.last_reply, 40);
        let now = said(run(&stored(), talk(Given::default(), None, 1)));
        assert_eq!(now.messages[0].replies as usize, 40 - gone.len());
        let live = 3 - gone.iter().filter(|&&number| number <= 3).count();
        let mut rest = said(run(&stored(), talk(began, Some(first.mark), 1000)));
        assert!(rest.messages.iter().all(|m| m.replies as usize == live));
        // Nothing changed since, and the count is the same.
        rest = said(run(&stored(), talk(began, Some(first.mark), 1000)));
        assert!(rest.messages.iter().all(|m| m.replies as usize == live));
        let places: Vec<_> = rest
            .messages
            .iter()
            .map(|m| (&m.message.revision.message, m.message.deleted))
            .collect();
        let expected: Vec<_> = (1..=3)
            .map(|number| (&answers[number - 1].message, gone.contains(&number)))
            .collect();
        assert_eq!(places, expected);
    }

    let listed = discussions(run(&stored(), listed.clone())).threads.remove(0);
    assert_eq!((listed.deleted, listed.preview.as_str()), (false, "root"));
    // The root goes last, and the thread is still there to open.
    run(&stored(), delete(&root)).unwrap();
    let at = DiscussionAt {
        review_uid: uid.clone(),
        at: listed.at,
    };
    let Ok(Reply::DiscussionsAt(found)) =
        run(&stored(), Request::DiscussionsAt { threads: vec![at] })
    else {
        panic!()
    };
    let whole = &found.threads[0];
    assert!(whole.thread.root.deleted && whole.thread.root.revision.body.is_empty());
    assert_eq!((whole.replies, whole.last_reply), (0, 40));
}
