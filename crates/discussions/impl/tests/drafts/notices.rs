use super::*;
use keepdeck_discussions::{Ack, Presence};
use keepdeck_discussions_api::{
    Author, Delivery, DeliveryStatus, Notice, PublicationLookup, Revision,
};
use std::collections::BTreeSet;

#[derive(Default)]
pub(super) struct Receiver {
    refuse: bool,
    second: Option<Presence>,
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
            Author::Agent { assignment_uuid } if assignment_uuid == SECOND => self.second,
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
        message: None,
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
            send(&first, vec![Author::User, member(SECOND), member(FIRST)])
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
    let message = "  Please check the café migration.\n";
    let with_message = |recipients, text: &str| {
        let mut request = send(&first, recipients);
        let Request::Publish { message, .. } = &mut request else {
            unreachable!()
        };
        *message = Some(text.into());
        request
    };
    assert_eq!(
        run(Subject::User, with_message(vec![], message)),
        Err(Failure::Invalid)
    );
    let batch = run(
        Subject::User,
        with_message(vec![member(FIRST), Author::User, member(FIRST)], message),
    )
    .unwrap();
    let replay = with_message(vec![Author::User, member(FIRST)], message);
    assert_eq!(run(Subject::User, replay.clone()).unwrap(), batch);
    assert_eq!(
        run(Subject::User, with_message(vec![Author::User], message)),
        Err(Failure::Conflict)
    );
    assert_eq!(
        run(
            Subject::User,
            with_message(vec![Author::User, member(FIRST)], message.trim()),
        ),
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
    assert!(items.iter().all(|row| row.notice.message.is_none()));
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
    assert_eq!(
        owner.run(&mut store, Subject::User, on(&target(), replay)),
        Ok(batch)
    );
    super::storage::checked(&Connection::open(&path).unwrap());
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
    assert_eq!(items[0].notice.message.as_deref(), Some(message));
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
    let Reply::Publication { receipt: batch, .. } =
        run(Subject::User, send(&first, vec![])).unwrap()
    else {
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
fn the_author_pages_original_recipients_without_repeating_the_summary() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("db");
    let owner = Owner::default();
    let mut store = Store::open(&path, owner.clone()).unwrap();
    let first = draft(owner.run(
        &mut store,
        Subject::User,
        on(&target(), create(None, "draft", "visible")),
    ));
    let Reply::Publication { receipt, .. } = owner
        .run(
            &mut store,
            Subject::User,
            on(&target(), send(&first, vec![Author::User])),
        )
        .unwrap()
    else {
        panic!()
    };
    // Persist an existing batch with more agents than fit on two pages.
    let db = Connection::open(path).unwrap();
    let ids: Vec<_> = (1..=16)
        .map(|i| format!("00000000-0000-4000-8000-{i:012x}"))
        .collect();
    for assignment in ids.iter().rev() {
        db.execute(
            "INSERT INTO notices(id, publication, recipient, status) VALUES (?1, ?2, ?3, 'pending')",
            rusqlite::params![assignment, receipt.id, format!("agent:{assignment}")],
        ).unwrap();
    }

    let mut run = |who, request| owner.run(&mut store, who, on(&target(), request));
    let lookup = |after| Request::PublicationReceipt {
        review_uid: receipt.review_uid.clone(),
        lookup: PublicationLookup::Id {
            id: receipt.id.clone(),
            after,
        },
    };
    let mut after = None;
    let mut seen = Vec::new();
    for size in [8, 8, 1] {
        let start = after.is_none();
        let Reply::Publication { notices, .. } = run(Subject::User, lookup(after.take())).unwrap()
        else {
            panic!()
        };
        assert_eq!(
            notices.counts.map(|counts| counts.pending),
            start.then_some(17)
        );
        assert_eq!(notices.items.len(), size);
        seen.extend(notices.items.into_iter().map(|row| row.recipient));
        after = notices.next;
    }
    assert_eq!(after, None);
    assert_eq!(
        seen,
        ids.iter()
            .map(|id| member(id))
            .chain([Author::User])
            .collect::<Vec<_>>()
    );
    assert_eq!(
        run(Subject::User, lookup(Some(format!("other/{}", ids[7])))),
        Err(Failure::Invalid)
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
    let Reply::Publication { receipt: batch, .. } = owner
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

#[test]
fn notify_reopens_its_round_and_retries_only_the_addressed_failed_delivery() {
    use keepdeck_discussions_api::{Given, ReviewRound, Slice};

    let dir = tempdir().unwrap();
    let path = dir.path().join("db");
    let owner = Owner::working_rounds();
    let mut store = Store::open(&path, owner.clone()).unwrap();
    let open = super::anchors::git();
    let stored = Target {
        presentation: Presentation::Unavailable,
        ..open.clone()
    };
    let root = draft(owner.run(
        &mut store,
        Subject::User,
        on(&open, create(None, "draft", "published")),
    ));
    let current = ReviewRound {
        review_uid: root.message.review_uid.clone(),
        number: 1,
    };
    let mut request = Request::Notify {
        current: current.clone(),
        thread_id: None,
        key: "send-link".into(),
        recipients: vec![member(FIRST), member(SECOND)],
        message: Some("Please look at this change.".into()),
    };
    let user =
        |store: &mut Store<Owner>, request| owner.run(store, Subject::User, on(&stored, request));
    assert_eq!(user(&mut store, request.clone()), Err(Failure::Missing));

    let another = draft(owner.run(
        &mut store,
        Subject::User,
        on(
            &open,
            create(Some(&current.review_uid), "another", "also published"),
        ),
    ));
    let mut publish = send(&root, vec![]);
    let Request::Publish { selected, .. } = &mut publish else {
        panic!()
    };
    selected.push(Revision {
        message_id: another.message.message_id.clone(),
        version: another.version,
    });
    let publication = owner
        .run(&mut store, Subject::User, on(&open, publish))
        .unwrap();
    assert_eq!(user(&mut store, request.clone()), Err(Failure::Denied));

    owner.0.lock().unwrap().receiver.second = Some(Presence::Ready);
    owner.change(2, None);
    assert_eq!(user(&mut store, request.clone()), Err(Failure::Denied));
    let Reply::Notification { id } = user(&mut store, request.clone()).unwrap() else {
        panic!()
    };
    drop(store);
    // A notice saved before a link could name a thread still opens its round.
    restore_v20(&Connection::open(&path).unwrap());
    let mut store = Store::open(&path, owner.clone()).unwrap();
    assert_eq!(
        user(&mut store, request.clone()),
        Ok(Reply::Notification { id: id.clone() })
    );
    let Request::Notify { message, .. } = &mut request else {
        panic!()
    };
    *message = Some("Different text".into());
    assert_eq!(user(&mut store, request), Err(Failure::Conflict));

    let report = || Request::NotificationDeliveries {
        notification_id: id.clone(),
    };
    let rows = inbox(user(&mut store, report()));
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].status, DeliveryStatus::Stopped);
    assert_eq!(rows[1].status, DeliveryStatus::Pending);
    assert!(rows.iter().all(|row| row.notice.message.is_none()));
    let first_id = rows[0].notice.id.clone();
    let second_id = rows[1].notice.id.clone();
    assert_ne!(first_id, second_id);

    let deliver = |store: &mut Store<Owner>, recipient, notice_id: &str| {
        owner.run(
            store,
            agent(recipient),
            on(
                &stored,
                Request::Deliver {
                    publication_id: id.clone(),
                    notice_id: notice_id.into(),
                },
            ),
        )
    };
    let waiting = inbox(owner.run(&mut store, agent(FIRST), on(&stored, Request::MailInbox)));
    let first = &waiting[0].notice;
    assert_eq!(first.id, first_id);
    assert!(first.review_link_only);
    assert_eq!(first.round, 1);
    assert_eq!(
        first.message.as_deref(),
        Some("Please look at this change.")
    );
    assert_eq!(
        deliver(&mut store, SECOND, &first_id),
        Err(Failure::Missing)
    );
    deliver(&mut store, SECOND, &second_id).unwrap();
    assert_eq!(
        owner.run(
            &mut store,
            agent(SECOND),
            on(&stored, Request::DeliveredNoticeIds)
        ),
        Ok(Reply::DeliveredNoticeIds(vec![second_id.clone()]))
    );

    owner.0.lock().unwrap().receiver.refuse = true;
    deliver(&mut store, FIRST, &first_id).unwrap();
    owner.0.lock().unwrap().receiver.refuse = false;
    assert!(matches!(deliver(&mut store, FIRST, &first_id),
        Ok(Reply::Delivery(row)) if row.status == DeliveryStatus::Refused));
    let retry = |recipient| Request::RetryNotification {
        notification_id: id.clone(),
        recipient: member(recipient),
    };
    let receipt = |recipient, status| Ok(Reply::NotificationDelivery {
        id: id.clone(),
        recipient: member(recipient),
        status,
    });
    assert_eq!(
        user(&mut store, retry(SECOND)),
        receipt(SECOND, DeliveryStatus::Delivered)
    );
    assert_eq!(
        user(&mut store, retry(FIRST)),
        receipt(FIRST, DeliveryStatus::Stopped)
    );
    let rows = inbox(user(&mut store, report()));
    assert_eq!(rows[0].status, DeliveryStatus::Stopped);
    assert_eq!(rows[1].status, DeliveryStatus::Delivered);
    let delivered = deliver(&mut store, FIRST, &first_id).unwrap();
    assert_eq!(deliver(&mut store, FIRST, &first_id), Ok(delivered));
    {
        let state = owner.0.lock().unwrap();
        let receiver = &state.receiver;
        assert_eq!(
            *receiver.attempts.lock().unwrap(),
            vec![second_id, first_id.clone(), first_id]
        );
        assert_eq!(receiver.accepted.lock().unwrap().len(), 2);
    }

    let Reply::Assignment(assignment) = owner
        .run(
            &mut store,
            Subject::User,
            on(
                &open,
                Request::Assign {
                    current: current.clone(),
                    expected_epoch: None,
                    assignment_uuid: Some(SECOND.into()),
                },
            ),
        )
        .unwrap()
    else {
        panic!()
    };
    let revised = Target {
        presentation: Presentation::Git {
            snapshot: "cd".repeat(32),
        },
        ..open.clone()
    };
    owner
        .run(
            &mut store,
            agent(SECOND),
            on(
                &revised,
                Request::Present {
                    current: current.clone(),
                    assignment_epoch: Some(assignment.epoch),
                    confirmed: false,
                    key: "next".into(),
                },
            ),
        )
        .unwrap();
    let open_link = |after, until| Request::Talk {
        review_uid: current.review_uid.clone(),
        slice: Slice::Publication {
            publication_id: id.clone(),
        },
        after,
        until,
        room: 1,
    };
    let Reply::Talk(talk) = owner
        .run(
            &mut store,
            agent(FIRST),
            on(&stored, open_link(Given::default(), None)),
        )
        .unwrap()
    else {
        panic!()
    };
    assert_eq!(talk.round, 2);
    assert_eq!(talk.linked_round, Some(1));
    assert_eq!(talk.messages.len(), 1);
    assert_eq!(talk.messages[0].message.revision, root);
    assert!(talk.more);
    let next = open_link(talk.messages[0].at, Some(talk.mark));
    let Reply::Talk(rest) = owner
        .run(&mut store, agent(FIRST), on(&stored, next.clone()))
        .unwrap()
    else {
        panic!()
    };
    assert_eq!(rest.mark, talk.mark);
    assert_eq!(rest.linked_round, Some(1));
    assert!(!rest.more);
    assert_eq!(rest.messages[0].message.revision, another);
    assert_eq!(
        owner.run(&mut store, Subject::User, on(&stored, next)),
        Err(Failure::Missing)
    );
    let Reply::Publication {
        receipt: publication,
        ..
    } = publication
    else {
        panic!()
    };
    let receipts = inbox(user(
        &mut store,
        Request::Deliveries {
            publication_id: publication.id,
        },
    ));
    assert!(receipts.is_empty());
    let db = Connection::open(path).unwrap();
    assert_eq!(
        db.query_row("SELECT count(*) FROM publications", [], |row| row
            .get::<_, u32>(0))
            .unwrap(),
        1
    );
    super::storage::checked(&db);
}
