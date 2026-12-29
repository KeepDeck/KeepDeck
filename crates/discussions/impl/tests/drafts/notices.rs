use super::*;
use keepdeck_discussions::{Ack, Presence};
use keepdeck_discussions_api::{Author, Delivery, DeliveryStatus, Notice, Revision};
use std::collections::BTreeSet;

#[derive(Default)]
pub(super) struct Receiver {
    refuse: bool,
    attempts: Mutex<Vec<String>>,
    accepted: Mutex<BTreeSet<String>>,
}

impl Receiver {
    pub(super) fn presence(&self, recipient: &Author) -> Option<Presence> {
        match recipient {
            Author::User => Some(Presence::Ready),
            Author::Agent { assignment_uuid } if assignment_uuid == FIRST => {
                Some(Presence::Stopped)
            }
            _ => None,
        }
    }

    pub(super) fn receive(&self, notice: &Notice) -> Ack {
        self.attempts.lock().unwrap().push(notice.id.clone());
        if self.refuse {
            return Ack::Refused;
        }
        self.accepted.lock().unwrap().insert(notice.id.clone());
        Ack::Accepted {
            notice_id: notice.id.clone(),
        }
    }
}

fn member(id: &str) -> Author {
    Author::Agent {
        assignment_uuid: id.into(),
    }
}

pub(super) fn send(draft: &Draft, to: Vec<Author>) -> Request {
    Request::Publish {
        review_uid: draft.message.review_uid.clone(),
        round: draft.round,
        selected: vec![Revision {
            message_id: draft.message.message_id.clone(),
            version: draft.version,
        }],
        key: "batch".into(),
        recipients: to,
    }
}

fn inbox(answer: Result<Reply, Failure>) -> Vec<Delivery> {
    let Reply::Deliveries(items) = answer.unwrap() else {
        panic!()
    };
    items
}

#[test]
fn the_recipient_set_commits_with_the_publication_and_reopens_only_its_original_messages() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("db");
    let owner = Owner::default();
    let mut store = Store::open(&path, owner.clone()).unwrap();
    let mut run = |who, req| owner.run(&mut store, who, on(&target(), req));
    let first = draft(run(Subject::User, create(None, "draft", "visible")));
    let uid = &first.message.review_uid;
    draft(run(Subject::User, create(Some(uid), "private", "hidden")));
    assert_eq!(
        run(
            Subject::User,
            send(&first, vec![Author::User, member(SECOND)])
        ),
        Err(Failure::Denied)
    );
    assert!(inbox(run(Subject::User, Request::Inbox)).is_empty());
    assert_eq!(
        run(
            agent(FIRST),
            Request::Published {
                review_uid: uid.clone()
            }
        ),
        Err(Failure::Missing)
    );
    let batch = run(
        Subject::User,
        send(&first, vec![member(FIRST), Author::User, member(FIRST)]),
    )
    .unwrap();
    assert_eq!(
        run(
            Subject::User,
            send(&first, vec![Author::User, member(FIRST)])
        ),
        Ok(batch)
    );
    assert_eq!(
        run(Subject::User, send(&first, vec![Author::User])),
        Err(Failure::Conflict)
    );
    let user = inbox(run(Subject::User, Request::Inbox));
    assert_eq!(user.len(), 1);
    assert_eq!(user[0].status, DeliveryStatus::Pending);
    let status = Request::Deliveries {
        publication_id: user[0].notice.link.publication_id.clone(),
    };
    let items = inbox(run(Subject::User, status.clone()));
    assert_eq!(items.len(), 2);
    assert_ne!(items[0].notice.id, items[1].notice.id);
    assert_eq!(run(agent(FIRST), status), Err(Failure::Missing));
    assert!(owner
        .0
        .lock()
        .unwrap()
        .receiver
        .attempts
        .lock()
        .unwrap()
        .is_empty());
    drop(store);
    let mut store = Store::open(&path, owner.clone()).unwrap();
    let mut new = target();
    new.resource.instance = "reloaded".into();
    new.presentation = Presentation::Git {
        snapshot: "new WIP".into(),
    };
    let items = inbox(owner.run(&mut store, agent(FIRST), on(&new, Request::Inbox)));
    assert_eq!(items.len(), 1);
    assert!(items[0].changed);
    assert_eq!(items[0].status, DeliveryStatus::Stopped);
    assert_eq!(items[0].notice.number, 1);
    let link = items[0].notice.link.clone();
    assert_eq!(link.review_uid, *uid);
    let open = Request::Open { link };
    let Reply::Linked { changed, messages } = owner
        .run(&mut store, agent(FIRST), on(&new, open.clone()))
        .unwrap()
    else {
        panic!()
    };
    assert!(changed);
    assert_eq!(messages.len(), 1);
    assert_eq!(messages[0].revision, first);
    assert!(inbox(owner.run(&mut store, agent(SECOND), on(&new, Request::Inbox))).is_empty());
    assert_eq!(
        owner.run(&mut store, agent(SECOND), on(&new, open.clone())),
        Err(Failure::Missing)
    );
    new.resource.source = Source::Git {
        repository: "other".into(),
        worktree: "checkout".into(),
    };
    assert_eq!(
        owner.run(&mut store, agent(FIRST), on(&new, open)),
        Err(Failure::Missing)
    );
    owner
        .run(
            &mut store,
            Subject::Lifecycle,
            Operation::ForgetWorkspace {
                workspace: new.resource.workspace,
            },
        )
        .unwrap();
    assert_eq!(
        Connection::open(path)
            .unwrap()
            .query_row("SELECT count(*) FROM notices", [], |row| row
                .get::<_, i64>(0))
            .unwrap(),
        0
    );
}

#[test]
fn only_the_author_can_distinguish_an_empty_recipient_list_from_a_missing_publication() {
    let dir = tempdir().unwrap();
    let owner = Owner::default();
    let mut store = Store::open(&dir.path().join("db"), owner.clone()).unwrap();
    let mut run = |who, req| owner.run(&mut store, who, on(&target(), req));
    let first = draft(run(Subject::User, create(None, "draft", "visible")));
    let Reply::Publication(batch) = run(Subject::User, send(&first, vec![])).unwrap() else {
        panic!()
    };
    let report = Request::Deliveries {
        publication_id: batch.id,
    };
    assert_eq!(
        run(Subject::User, report.clone()),
        Ok(Reply::Deliveries(vec![]))
    );
    assert_eq!(run(agent(FIRST), report.clone()), Err(Failure::Missing));
    assert_eq!(
        run(
            Subject::User,
            Request::Deliveries {
                publication_id: "missing".into()
            }
        ),
        Err(Failure::Missing)
    );
    let mut other = target();
    other.resource.workspace = "other".into();
    assert_eq!(
        owner.run(&mut store, Subject::User, on(&other, report)),
        Err(Failure::Missing)
    );
}

#[test]
fn refusal_is_retryable_and_lost_acknowledgement_reuses_the_receiving_channels_key() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("db");
    let owner = Owner::default();
    let mut store = Store::open(&path, owner.clone()).unwrap();
    let first = draft(owner.run(
        &mut store,
        Subject::User,
        on(&target(), create(None, "draft", "visible")),
    ));
    let Reply::Publication(batch) = owner
        .run(
            &mut store,
            Subject::User,
            on(&target(), send(&first, vec![member(FIRST)])),
        )
        .unwrap()
    else {
        panic!()
    };
    let before = inbox(owner.run(&mut store, agent(FIRST), on(&target(), Request::Inbox)));
    let delivery = |notice_id| {
        on(
            &target(),
            Request::Deliver {
                publication_id: batch.id.clone(),
                notice_id,
            },
        )
    };
    let mismatched = delivery("other-notice".into());
    assert_eq!(
        owner.run(&mut store, agent(FIRST), mismatched.clone()),
        Err(Failure::Missing)
    );
    assert_eq!(
        inbox(owner.run(&mut store, agent(FIRST), on(&target(), Request::Inbox))),
        before
    );
    let deliver = delivery(before[0].notice.id.clone());
    let status = on(
        &target(),
        Request::Deliveries {
            publication_id: batch.id,
        },
    );
    let attempt = |store: &mut Store<Owner>| owner.run(store, agent(FIRST), deliver.clone());
    owner.change(2, None);
    assert_eq!(attempt(&mut store), Err(Failure::Denied));
    assert!(owner
        .0
        .lock()
        .unwrap()
        .receiver
        .attempts
        .lock()
        .unwrap()
        .is_empty());
    owner.0.lock().unwrap().receiver.refuse = true;
    let Reply::Delivery(refused) = attempt(&mut store).unwrap() else {
        panic!()
    };
    assert_eq!(refused.status, DeliveryStatus::Refused);
    assert_eq!(
        inbox(owner.run(&mut store, Subject::User, status.clone())),
        vec![refused.clone()]
    );
    owner.0.lock().unwrap().receiver.refuse = false;
    owner.change(3, None);
    assert_eq!(attempt(&mut store), Err(Failure::Denied));
    drop(store);
    let mut store = Store::open(&path, owner.clone()).unwrap();
    assert_eq!(
        inbox(owner.run(&mut store, Subject::User, status.clone())),
        vec![refused.clone()]
    );
    let Reply::Delivery(done) = attempt(&mut store).unwrap() else {
        panic!()
    };
    assert_eq!(done.status, DeliveryStatus::Delivered);
    assert_eq!(done.notice, refused.notice);
    assert_eq!(
        owner.run(&mut store, agent(FIRST), mismatched),
        Err(Failure::Missing)
    );
    assert_eq!(attempt(&mut store), Ok(Reply::Delivery(done.clone())));
    assert_eq!(
        inbox(owner.run(&mut store, Subject::User, status)),
        vec![done.clone()]
    );
    let guard = owner.0.lock().unwrap();
    assert_eq!(
        *guard.receiver.attempts.lock().unwrap(),
        vec![done.notice.id; 3]
    );
    assert_eq!(guard.receiver.accepted.lock().unwrap().len(), 1);
}
