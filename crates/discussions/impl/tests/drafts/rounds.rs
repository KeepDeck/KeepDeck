use super::anchors::{anchored, git, selection};
use super::publication::{publish, published, receipt};
use super::*;
use keepdeck_discussions_api::ReviewRound;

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
