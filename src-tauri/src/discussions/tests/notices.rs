use super::*;
use keepdeck_discussions_api::{DeliveryStatus, PublicationLookup, Revision as Selected};

fn run(
    host: &Host,
    repo: &Path,
    (ticket, _held): (Ticket, Revocation),
    receiver: Option<Receiver>,
) -> Result<Reply, Failure> {
    let mut reply = None;
    host.db
        .execute_stored(ticket, Checkout::open(repo).unwrap(), receiver, |answer| {
            reply = Some(answer)
        })?;
    reply.unwrap()
}

fn agent(host: &Host, target: &Target, req: Request) -> (Ticket, Revocation) {
    let grant = ResourceGrant {
        session: 42,
        ..grant()
    };
    host.db
        .agent(
            grant.clone(),
            Arc::new(Mutex::new(Some(grant))),
            target.clone(),
            req,
            deadline(),
        )
        .unwrap()
}

fn unexpected() -> Receiver {
    Box::new(|_, _| panic!("unexpected delivery"))
}

#[test]
fn a_restarted_agent_collects_the_original_link_without_a_diff_and_only_a_receiving_ack_counts() {
    let dir = tempfile::tempdir().unwrap();
    let repo = working_repo(dir.path());
    let second = "33333333-3333-4333-8333-333333333333";
    let host = Host::with_members(
        dir.path(),
        Forget::default().gate(),
        "/repo",
        &[(1, 7, FIRST), (2, 8, second)],
    );
    let file = opened(&repo);
    let mut work = target();
    work.resource.source = file.source().clone();
    work.presentation = file.presentation();
    let original = file.capture(&work.presentation, Side::After, 0..1).unwrap();
    let save = |req| -> Result<Reply, Failure> {
        let (ticket, _held) = host.db.user(host.page(), work.clone(), req, deadline())?;
        let (checkout, selection) = working(&repo);
        let mut reply = None;
        host.db
            .execute_git(ticket, checkout, selection, None, |answer| {
                reply = Some(answer)
            })?;
        reply.unwrap()
    };
    let Reply::Draft(saved) = save(Request::Create {
        review: None,
        anchor: Some(original.clone()),
        key: "draft".into(),
        body: "one".into(),
    })
    .unwrap() else {
        panic!()
    };
    let member = |uuid: &str| Author::Agent {
        assignment_uuid: uuid.into(),
    };
    let publish = |recipients| Request::Publish {
        review_uid: saved.message.review_uid.clone(),
        round: 1,
        key: "publish".into(),
        message: None,
        selected: vec![Selected {
            message_id: saved.message.message_id.clone(),
            version: 1,
        }],
        recipients,
    };
    let replace_second = |uuid: &str| {
        host.lifecycle.send_modify(|at| {
            let facts = at.value.starts.facts.as_mut().unwrap();
            facts.panes.get_mut(&PaneId(2)).unwrap().assignment_uuid = Some(uuid.into());
        });
    };
    replace_second(FIRST);
    assert_eq!(
        save(publish(vec![Author::User, member(FIRST)])),
        Err(Failure::Denied)
    );
    replace_second(second);
    host.sessions.send_modify(|rows| {
        rows.value.rows.remove(&7);
    });
    let request = publish(vec![
        member(second),
        Author::User,
        member(FIRST),
        member(second),
    ]);
    let published = save(request.clone());
    let Ok(Reply::Publication { receipt: batch, .. }) = &published else {
        panic!()
    };
    assert_eq!(save(request), published);
    let report = Request::Deliveries {
        publication_id: batch.id.clone(),
    };
    work.presentation = Presentation::Unavailable;
    let user = |host: &Host, req| {
        host.db
            .user(host.page(), work.clone(), req, deadline())
            .unwrap()
    };
    let Reply::Deliveries(rows) = run(&host, &repo, user(&host, report.clone()), None).unwrap()
    else {
        panic!()
    };
    assert_eq!(
        rows.iter()
            .map(|row| (&row.recipient, &row.status))
            .collect::<Vec<_>>(),
        vec![
            (&Author::User, &DeliveryStatus::Pending),
            (&member(FIRST), &DeliveryStatus::Stopped),
            (&member(second), &DeliveryStatus::Pending),
        ]
    );
    let deliver = Request::Deliver {
        publication_id: batch.id.clone(),
        notice_id: rows
            .iter()
            .find(|row| row.recipient == Author::User)
            .unwrap()
            .notice
            .id
            .clone(),
    };
    assert!(host
        .db
        .agent(
            grant(),
            current(),
            work.clone(),
            deliver.clone(),
            deadline()
        )
        .is_err());
    // Showing or dismissing a bell entry does not commit its receipt.
    // Reopening the store must offer the same notice until then.
    let pending_user = |host: &Host| {
        let reply = run(host, &repo, user(host, Request::Inbox), None).unwrap();
        serde_json::to_value(bridge::page_answer(reply).unwrap()).unwrap()
    };
    let pending = pending_user(&host);
    assert_eq!(pending.as_array().unwrap().len(), 1);
    assert_eq!(pending[0]["publication"], batch.id);
    drop(host);
    let host = Host::open(dir.path(), FIRST, Forget::default().gate());
    assert_eq!(pending_user(&host), pending);
    let page = host.page();
    let Reply::Delivery(person) = run(
        &host,
        &repo,
        user(&host, deliver.clone()),
        Some(Box::new(move |to, item| {
            assert!(matches!(to,Destination::InApp{page:at} if at==page));
            Ack::Accepted {
                notice_id: item.id.clone(),
            }
        })),
    )
    .unwrap() else {
        panic!()
    };
    assert_eq!(person.status, DeliveryStatus::Delivered);
    assert_eq!(pending[0]["id"], person.notice.id);
    drop(host);

    // All changes disappeared. A different assignment in the same seat
    // receives nothing; the original returns in another live session.
    fs::write(repo.join("a"), "before\n").unwrap();
    let restart = |uuid| Host::with_session(dir.path(), uuid, Forget::default().gate(), 42);
    let other = restart(OTHER);
    assert_eq!(
        run(&other, &repo, agent(&other, &work, Request::Inbox), None),
        Ok(Reply::Deliveries(vec![]))
    );
    assert_eq!(
        run(
            &other,
            &repo,
            agent(&other, &work, deliver.clone()),
            Some(unexpected())
        ),
        Err(Failure::Missing)
    );
    drop(other);

    let host = restart(FIRST);
    assert_eq!(pending_user(&host), serde_json::json!([]));
    let open = |request| {
        let ticket = host
            .db
            .user(host.page(), work.clone(), request, deadline())
            .unwrap();
        let reply = run(&host, &repo, ticket, None).unwrap();
        serde_json::to_value(bridge::page_answer(reply).unwrap()).unwrap()
    };
    let choices = open(Request::Open {
        link: person.notice.link.clone(),
    });
    assert_eq!(
        choices[0]["location"],
        serde_json::json!({
            "path": "a", "side": "After", "lines": {"start": 0, "end": 1}
        })
    );
    let page = Request::NoticeThread {
        link: person.notice.link.clone(),
        thread_id: choices[0]["thread"].as_str().unwrap().into(),
        after: 0,
    };
    let history = open(page.clone());
    assert_eq!(history["root"]["body"], "one");
    assert_eq!(history["quote"], "after\n");
    assert_eq!(history, open(page));
    let collect = |req, receiver| run(&host, &repo, agent(&host, &work, req), receiver);
    let Reply::Deliveries(inbox) = collect(Request::Inbox, None).unwrap() else {
        panic!()
    };
    assert_eq!(inbox.len(), 1);
    let notice = &inbox[0].notice;
    assert_ne!(notice.id, person.notice.id);
    assert_eq!(collect(deliver, Some(unexpected())), Err(Failure::Missing));
    let deliver = Request::Deliver {
        publication_id: batch.id.clone(),
        notice_id: notice.id.clone(),
    };
    assert_eq!(notice.link.publication_id, batch.id);
    let Reply::Linked { messages, changed } = collect(
        Request::Open {
            link: notice.link.clone(),
        },
        None,
    )
    .unwrap() else {
        panic!()
    };
    assert!(changed);
    assert_eq!(messages.len(), 1);
    assert_eq!(messages[0].revision.anchor, Some(original));

    let Reply::Delivery(refused) = collect(
        deliver.clone(),
        Some(Box::new(|_, _| Ack::Accepted {
            notice_id: "wrong".into(),
        })),
    )
    .unwrap() else {
        panic!()
    };
    assert_eq!(refused.status, DeliveryStatus::Refused);
    let lookup = Request::PublicationReceipt {
        review_uid: batch.review_uid.clone(),
        lookup: PublicationLookup::Id {
            id: batch.id.clone(),
            after: None,
        },
    };
    let Reply::Publication { receipt, notices } =
        run(&host, &repo, user(&host, lookup), None).unwrap()
    else {
        panic!()
    };
    assert_eq!(&receipt, batch);
    let counts = notices.counts.unwrap();
    assert_eq!(
        (
            counts.pending,
            counts.stopped,
            counts.refused,
            counts.delivered
        ),
        (1, 0, 1, 1)
    );

    // The main page can neither mint a route nor switch it to the next
    // grant. The owner approves inbox and receipt independently.
    use mail::{Action, Response};
    let read = |action| mail::collect(&host.db, action, deadline());
    assert!(matches!(read(Action::Routes), Ok(Response::Routes(ids)) if ids.is_empty()));
    let registered = ResourceGrant {
        session: 42,
        ..grant()
    };
    let cell = Arc::new(Mutex::new(Some(registered.clone())));
    let allow_ack = Arc::new(AtomicBool::new(false));
    let accept = allow_ack.clone();
    let expected = work.clone();
    let registration = host
        .db
        .register_mail(
            registered.clone(),
            cell.clone(),
            Checkout::open(&repo).unwrap(),
            move |_, target, request| {
                target == &expected
                    && (matches!(request, Request::MailInbox | Request::DeliveredNoticeIds)
                        || accept.load(Ordering::Acquire))
            },
        )
        .unwrap();
    let Response::Routes(keys) = read(Action::Routes).unwrap() else {
        panic!()
    };
    let key = keys[0].clone();
    let pending = || read(Action::Inbox { route: key.clone() });
    let receipt = || {
        read(Action::Receipt {
            route: key.clone(),
            id: notice.id.clone(),
            publication: batch.id.clone(),
            accepted: true,
        })
    };
    let packet = serde_json::to_value(pending().unwrap()).unwrap();
    assert_eq!(packet["assignmentUuid"], FIRST);
    assert_eq!(packet["session"], 42);
    assert_eq!(packet["items"][0]["id"], notice.id);
    assert!(packet["items"][0].get("body").is_none());
    let check = || read(Action::Check { route: key.clone() });
    assert!(receipt().is_err());
    assert!(matches!(check(), Ok(Response::Delivered(ids)) if ids.is_empty()));
    allow_ack.store(true, Ordering::Release);
    assert!(read(Action::Receipt {
        route: key.clone(),
        id: person.notice.id.clone(),
        publication: batch.id.clone(),
        accepted: false,
    })
    .is_err());
    assert!(matches!(receipt(), Ok(Response::Receipt)));
    assert!(matches!(check(), Ok(Response::Delivered(ids)) if ids == [notice.id.clone()]));
    assert!(matches!(pending(), Ok(Response::Inbox { items, .. }) if items.is_empty()));
    *cell.lock().unwrap() = Some(ResourceGrant {
        generation: 2,
        ..registered
    });
    assert!(pending().is_err());
    assert!(check().is_err());
    drop(registration);
    assert!(matches!(read(Action::Routes), Ok(Response::Routes(ids)) if ids.is_empty()));
    let Reply::Delivery(accepted) = collect(deliver.clone(), Some(unexpected())).unwrap() else {
        panic!()
    };
    assert_eq!(accepted.status, DeliveryStatus::Delivered);
    assert_eq!(accepted.notice.id, notice.id);
    assert_eq!(
        collect(deliver, Some(unexpected())),
        Ok(Reply::Delivery(accepted))
    );
    let (ticket, held) = agent(&host, &work, Request::Inbox);
    host.sessions.send_modify(|rows| rows.value.rows.clear());
    assert_eq!(
        run(&host, &repo, (ticket, held), None),
        Err(Failure::Denied)
    );
    drop(host);

    // Re-register after the session is gone. Delivered is historical, not
    // pending. The same seat with a new assignment gets none of its links.
    for uuid in [OTHER, FIRST] {
        let fresh = Host::with_session(dir.path(), uuid, Forget::default().gate(), 43);
        let grant = ResourceGrant {
            session: 43,
            ..grant()
        };
        let expected = work.clone();
        let _registration = fresh
            .db
            .register_mail(
                grant.clone(),
                Arc::new(Mutex::new(Some(grant))),
                Checkout::open(&repo).unwrap(),
                move |_, target, request| {
                    target == &expected && matches!(request, Request::MailInbox)
                },
            )
            .unwrap();
        let read = |action| mail::collect(&fresh.db, action, deadline());
        let Response::Routes(keys) = read(Action::Routes).unwrap() else {
            panic!()
        };
        assert!(read(Action::Inbox { route: key.clone() }).is_err());
        let action = || Action::Inbox {
            route: keys[0].clone(),
        };
        let packet = serde_json::to_value(read(action()).unwrap()).unwrap();
        assert_eq!(packet["session"], 43);
        assert!(packet["items"].as_array().unwrap().is_empty());
        if uuid == FIRST {
            assert_eq!(packet["recent"][0]["id"], notice.id);
            assert_eq!(packet["recent"][0]["publication"], batch.id);
            assert!(packet["recent"][0].get("body").is_none());
        } else {
            assert!(packet["recent"].as_array().unwrap().is_empty());
        }
        fresh.sessions.send_modify(|rows| rows.value.rows.clear());
        assert!(read(action()).is_err());
    }
}

#[test]
fn checkout_identity_never_authorizes_a_file_or_another_worktree() {
    let dir = tempfile::tempdir().unwrap();
    let repo = working_repo(dir.path());
    let host = Host::open(dir.path(), FIRST, Forget::default().gate());
    let mut work = target();
    work.presentation = Presentation::Unavailable;
    let issue = |target: &Target, req| {
        host.db
            .user(host.page(), target.clone(), req, deadline())
            .unwrap()
    };
    assert_eq!(
        run(&host, &repo, issue(&work, Request::Inbox), None),
        Err(Failure::Denied)
    );
    work.resource.source = identify(&Checkout::open(&repo).unwrap()).unwrap();
    assert_eq!(
        run(&host, &repo, issue(&work, create()), None),
        Err(Failure::Denied)
    );
    let child = repo.join("child");
    fs::create_dir(&child).unwrap();
    assert_eq!(
        run(&host, &child, issue(&work, Request::Inbox), None),
        Err(Failure::Denied)
    );
    let pinned = Checkout::open(&repo).unwrap();
    fs::rename(&repo, dir.path().join("moved")).unwrap();
    let (ticket, _held) = issue(&work, Request::Inbox);
    assert_eq!(
        host.db.execute_stored(ticket, pinned, None, |_| panic!()),
        Err(Failure::Denied)
    );
}
