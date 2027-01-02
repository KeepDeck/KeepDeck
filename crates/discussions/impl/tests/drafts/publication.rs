use super::*;
use keepdeck_discussions_api::{Author, Publication, Revision};

pub(super) fn publish(uid: &str, key: &str, items: &[&Draft]) -> Request {
    Request::Publish {
        review_uid: uid.into(),
        round: items.first().map_or(1, |d| d.round),
        key: key.into(),
        message: None,
        recipients: vec![],
        selected: items
            .iter()
            .map(|d| Revision {
                message_id: d.message.message_id.clone(),
                version: d.version,
            })
            .collect(),
    }
}

pub(super) fn published(uid: &str) -> Request {
    Request::Published {
        review_uid: uid.into(),
    }
}

pub(super) fn receipt(result: Result<Reply, Failure>) -> Publication {
    let Reply::Publication { receipt, .. } = result.unwrap() else {
        panic!()
    };
    receipt
}

#[test]
fn one_stale_or_foreign_revision_preserves_the_whole_selection_and_only_exact_public_text_is_shared(
) {
    let home = tempdir().unwrap();
    let owner = Owner::default();
    let mut store = Store::open(&home.path().join("db"), owner.clone()).unwrap();
    let mut run = |who, req| owner.run(&mut store, who, on(&target(), req));
    let one = draft(run(
        Subject::User,
        create(None, "1", "private first wording"),
    ));
    let uid = &one.message.review_uid;
    let two = draft(run(Subject::User, create(Some(uid), "2", "second")));
    let three = draft(run(Subject::User, create(Some(uid), "3", "not selected")));
    let revised = draft(run(Subject::User, edit(&one.message, 1, "edit", "public")));
    assert_eq!(run(agent(FIRST), published(uid)), Err(Failure::Missing));
    assert_eq!(
        run(agent(FIRST), create(Some(uid), "foreign", "private")),
        Err(Failure::Missing)
    );
    assert_eq!(
        run(Subject::User, publish(uid, "p", &[&two, &one])),
        Err(Failure::Conflict)
    );
    assert_eq!(
        run(Subject::User, publish(uid, "p", &[&two, &two])),
        Err(Failure::Invalid)
    );
    assert_eq!(run(agent(FIRST), published(uid)), Err(Failure::Missing));
    let a = receipt(run(Subject::User, publish(uid, "p", &[&two, &revised])));
    assert_eq!(a.number, 1);
    assert_eq!(
        run(Subject::User, Request::List { before: None }),
        Ok(Reply::Drafts {
            items: vec![three.clone()],
            before: None
        })
    );
    assert_eq!(
        run(Subject::User, edit(&two.message, 1, "again", "rewrite")),
        Err(Failure::Conflict)
    );
    assert_eq!(
        run(Subject::User, publish(uid, "other", &[&two])),
        Err(Failure::Conflict)
    );
    assert_eq!(
        run(Subject::User, publish(uid, "p", &[&three])),
        Err(Failure::Conflict)
    );
    assert_eq!(
        receipt(run(Subject::User, publish(uid, "p", &[&revised, &two]))),
        a
    );
    let agent_draft = draft(run(agent(FIRST), create(Some(uid), "agent", "one more")));
    assert_eq!(
        run(agent(FIRST), publish(uid, "p", &[&agent_draft, &three])),
        Err(Failure::Missing)
    );
    assert_eq!(
        run(agent(FIRST), Request::List { before: None }),
        Ok(Reply::Drafts {
            items: vec![agent_draft.clone()],
            before: None
        })
    );
    let b = receipt(run(agent(FIRST), publish(uid, "p", &[&agent_draft])));
    assert_ne!(a.id, b.id);
    assert_eq!(a.number, b.number);
    let Reply::Published { number, messages } = run(agent(SECOND), published(uid)).unwrap() else {
        panic!()
    };
    assert_eq!(number, 1);
    assert_eq!(messages.len(), 3);
    assert_eq!(messages[0].revision, two);
    assert_eq!(messages[1].revision, revised);
    assert_eq!(messages[1].author, Author::User);
    assert_eq!(messages[2].revision, agent_draft);
    assert_eq!(
        messages[2].author,
        Author::Agent {
            assignment_uuid: FIRST.into()
        }
    );
    assert_eq!(messages[2].publication_id, b.id);
    assert_eq!(
        run(agent(SECOND), read(&one.message, Some(1))),
        Err(Failure::Missing)
    );
    let other = draft(run(Subject::User, create(None, "other", "parallel")));
    assert_eq!(
        run(
            Subject::User,
            publish(&other.message.review_uid, "p", &[&other])
        ),
        Err(Failure::Conflict)
    );
    assert_eq!(
        receipt(run(
            Subject::User,
            publish(&other.message.review_uid, "next", &[&other])
        ))
        .number,
        2
    );
}

#[test]
fn a_retry_matches_the_exact_legacy_batch_without_a_copy_of_the_input() {
    let home = tempdir().unwrap();
    let owner = Owner::default();
    let mut store = Store::open(&home.path().join("db"), owner.clone()).unwrap();
    let mut run = |req| owner.run(&mut store, Subject::User, on(&target(), req));
    let one = draft(run(create(None, "one", "first")));
    let uid = &one.message.review_uid;
    let two = draft(run(create(Some(uid), "two", "second")));
    let recipient = Author::Agent {
        assignment_uuid: FIRST.into(),
    };
    let batch = |drafts: &[&Draft], recipients| {
        let mut request = publish(uid, "batch", drafts);
        if let Request::Publish { recipients: to, .. } = &mut request {
            *to = recipients;
        }
        request
    };
    let first = receipt(run(batch(
        &[&one, &two],
        vec![Author::User, recipient.clone()],
    )));
    let mut repeated = vec![recipient; 4096];
    assert_eq!(
        run(batch(&[&one, &two], repeated.clone())),
        Err(Failure::Conflict)
    );
    repeated.push(Author::User);
    assert_eq!(
        run(batch(&[&two, &two], repeated.clone())),
        Err(Failure::Conflict)
    );
    assert_eq!(receipt(run(batch(&[&two, &one], repeated))), first);
}

#[test]
fn a_failed_commit_does_not_consume_a_number_and_a_lost_reply_replays_after_restart() {
    let home = tempdir().unwrap();
    let path = home.path().join("db");
    let owner = Owner::default();
    let open = || Store::open(&path, owner.clone()).unwrap();
    let mut store = open();
    let first = draft(owner.run(
        &mut store,
        agent(FIRST),
        on(&target(), create(None, "d", "one")),
    ));
    let uid = &first.message.review_uid;
    let batch = on(&target(), publish(uid, "send", &[&first]));
    owner.change(2, None);
    assert_eq!(
        owner.run(&mut store, agent(FIRST), batch.clone()),
        Err(Failure::Denied)
    );
    assert_eq!(
        owner.run(&mut store, agent(SECOND), on(&target(), published(uid))),
        Err(Failure::Missing)
    );
    owner.change(3, None);
    assert_eq!(
        owner.run(&mut store, agent(FIRST), batch.clone()),
        Err(Failure::Denied)
    );
    drop(store);
    let mut store = open();
    let Reply::Published { number, messages } = owner
        .run(&mut store, agent(SECOND), on(&target(), published(uid)))
        .unwrap()
    else {
        panic!()
    };
    assert_eq!(number, 1);
    assert_eq!(messages.len(), 1);
    owner.change(1, None);
    assert_eq!(
        owner.run(&mut store, agent(FIRST), batch.clone()),
        Err(Failure::Denied)
    );
    let saved = receipt(owner.run(&mut store, agent(FIRST), batch));
    assert_eq!(saved.id, messages[0].publication_id);
    assert_eq!(saved.number, number);
    let mut elsewhere = target();
    elsewhere.presentation = Presentation::Git {
        snapshot: "changed".into(),
    };
    assert_eq!(
        owner.run(&mut store, agent(SECOND), on(&elsewhere, published(uid))),
        Err(Failure::Missing)
    );
    assert_eq!(
        owner.run(
            &mut store,
            agent(FIRST),
            on(&elsewhere, publish(uid, "send", &[&first]))
        ),
        Err(Failure::Conflict)
    );
    owner
        .run(
            &mut store,
            Subject::Lifecycle,
            Operation::ForgetWorkspace {
                workspace: target().resource.workspace,
            },
        )
        .unwrap();
    drop(store);
    let db = Connection::open(&path).unwrap();
    for table in ["public_reviews", "publications", "published_versions"] {
        assert_eq!(
            db.query_row(&format!("SELECT count(*) FROM {table}"), [], |row| row
                .get::<_, i64>(0))
                .unwrap(),
            0
        );
    }
    drop(db);
    let mut store = open();
    let other = draft(owner.run(
        &mut store,
        Subject::User,
        on(&target(), create(None, "d", "new")),
    ));
    assert_eq!(
        receipt(owner.run(
            &mut store,
            Subject::User,
            on(
                &target(),
                publish(&other.message.review_uid, "next", &[&other])
            )
        ))
        .number,
        2
    );
}

#[test]
fn a_draft_on_a_superseded_round_cannot_be_submitted_even_if_the_snapshot_matches_again() {
    let home = tempdir().unwrap();
    let path = home.path().join("db");
    let owner = Owner::default();
    let mut store = Store::open(&path, owner.clone()).unwrap();
    let first = draft(owner.run(
        &mut store,
        Subject::User,
        on(&target(), create(None, "d", "one")),
    ));
    let change = edit(&first.message, 1, "early", "saved at round one");
    let first = draft(owner.run(&mut store, Subject::User, on(&target(), change.clone())));
    let uid = &first.message.review_uid;
    let db = Connection::open(&path).unwrap();
    db.execute(
        "INSERT INTO rounds(review,number,presentation) VALUES(?1,2,?2)",
        rusqlite::params![
            uid,
            serde_json::to_string(&Presentation::Git {
                snapshot: "s2".into()
            })
            .unwrap()
        ],
    )
    .unwrap();
    db.execute("INSERT INTO rounds(review,number,presentation) SELECT review,3,presentation FROM rounds WHERE review=?1 AND number=1", [uid]).unwrap();
    assert_eq!(
        owner.run(&mut store, Subject::User, on(&target(), change)),
        Ok(Reply::Draft(first.clone()))
    );
    assert_eq!(
        owner.run(
            &mut store,
            Subject::User,
            on(
                &target(),
                edit(&first.message, 2, "late-edit", "wrong round")
            )
        ),
        Err(Failure::Conflict)
    );
    assert_eq!(
        owner
            .run(
                &mut store,
                Subject::User,
                on(&target(), read(&first.message, Some(1)))
            )
            .unwrap(),
        Reply::Draft(Draft {
            body: "one".into(),
            version: 1,
            ..first.clone()
        })
    );
    assert_eq!(
        owner.run(
            &mut store,
            Subject::User,
            on(&target(), publish(uid, "late", &[&first]))
        ),
        Err(Failure::Conflict)
    );
    assert_eq!(
        owner.run(
            &mut store,
            Subject::User,
            on(&target(), Request::List { before: None })
        ),
        Ok(Reply::Drafts {
            items: vec![first],
            before: None
        })
    );
}
