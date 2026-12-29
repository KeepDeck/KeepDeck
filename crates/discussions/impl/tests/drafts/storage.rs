use super::*;
use keepdeck_discussions_api::{
    anchor::{Anchor, Excerpt},
    Author, DeliveryStatus,
};
use rusqlite::types::ValueRef;

// Independent oracle. Walk the stored values, not SQL expressions or views.
fn recount(db: &Connection) -> i64 {
    let mut total = 0;
    for table in [
        "reviews",
        "rounds",
        "messages",
        "revisions",
        "anchors",
        "review_counters",
        "public_reviews",
        "publications",
        "published_versions",
        "notices",
    ] {
        let mut query = db.prepare(&format!("SELECT * FROM {table}")).unwrap();
        let columns = query.column_count();
        let mut rows = query.query([]).unwrap();
        while let Some(row) = rows.next().unwrap() {
            total += 128;
            for i in 0..columns {
                if let ValueRef::Text(bytes) = row.get_ref(i).unwrap() {
                    total += if table == "notices" && i == 3 {
                        9
                    } else {
                        bytes.len() as i64
                    };
                }
            }
        }
    }
    total
}

fn checked(db: &Connection) -> i64 {
    let actual = recount(db);
    for sql in [
        "SELECT used FROM storage_policy",
        "SELECT coalesce(sum(used),0) FROM workspace_usage",
    ] {
        assert_eq!(
            db.query_row(sql, [], |row| row.get::<_, i64>(0)).unwrap(),
            actual
        );
    }
    actual
}

fn forget(workspace: &str) -> Operation {
    Operation::ForgetWorkspace {
        workspace: workspace.into(),
    }
}

#[test]
fn old_artifact_history_and_undelivered_links_survive_migration_and_other_workspace_cleanup() {
    let home = tempdir().unwrap();
    let path = home.path().join("db");
    let owner = Owner::default();
    let mut store = Store::open(&path, owner.clone()).unwrap();
    let mut artifact = target();
    artifact.resource.workspace = "original".into();
    artifact.resource.source = Source::Artifact {
        slug: "plan".into(),
        generation: "g1".into(),
    };
    artifact.presentation = Presentation::Artifact { version: 1 };
    let quote = "Решение";
    let request = Request::Create {
        review_uid: None,
        anchor: Some(Anchor::ArtifactV1(
            Excerpt::capture(quote, 0..quote.len(), 0..quote.len()).unwrap(),
        )),
        key: "key".into(),
        body: "old\0🚀".into(),
    };
    let first = draft(owner.run(&mut store, Subject::User, on(&artifact, request)));
    let latest = draft(owner.run(
        &mut store,
        Subject::User,
        on(&artifact, edit(&first.message, 1, "edit", "new")),
    ));
    let publish = notices::send(
        &latest,
        vec![
            Author::User,
            Author::Agent {
                assignment_uuid: FIRST.into(),
            },
        ],
    );
    let batch = owner
        .run(&mut store, Subject::User, on(&artifact, publish.clone()))
        .unwrap();
    let db = Connection::open(&path).unwrap();
    let original = checked(&db);
    draft(owner.run(
        &mut store,
        Subject::User,
        on(&target(), create(None, "second", "keep")),
    ));
    drop(store);
    db.execute_batch(
        "DROP TABLE workspace_usage; DROP TABLE storage_policy; PRAGMA user_version=4;",
    )
    .unwrap();
    let mut store = Store::open(&path, owner.clone()).unwrap();
    assert!(checked(&db) > original);
    assert_eq!(
        owner.run(&mut store, Subject::Lifecycle, forget("workspace")),
        Ok(Reply::Forgotten)
    );
    assert_eq!(checked(&db), original);
    assert_eq!(
        owner.run(&mut store, Subject::User, on(&artifact, publish)),
        Ok(batch)
    );
    let Reply::Deliveries(items) = owner
        .run(&mut store, Subject::User, on(&artifact, Request::Inbox))
        .unwrap()
    else {
        panic!()
    };
    let link = items[0].notice.link.clone();
    let Reply::Linked { messages, .. } = owner
        .run(
            &mut store,
            Subject::User,
            on(&artifact, Request::Open { link: link.clone() }),
        )
        .unwrap()
    else {
        panic!()
    };
    assert_eq!(messages[0].revision, latest);
    let mut replacement = artifact.clone();
    replacement.presentation = Presentation::Artifact { version: 2 };
    assert_eq!(
        owner.run(
            &mut store,
            Subject::User,
            on(
                &replacement,
                Request::Published {
                    review_uid: link.review_uid
                }
            )
        ),
        Err(Failure::Missing)
    );
    assert_eq!(
        owner.run(&mut store, Subject::Lifecycle, forget("original")),
        Ok(Reply::Forgotten)
    );
    assert_eq!(checked(&db), 128 + "original".len() as i64);
}

#[test]
fn draft_reserve_stops_growth_but_publication_and_receipts_still_fit() {
    let home = tempdir().unwrap();
    let path = home.path().join("db");
    let owner = Owner::default();
    let mut store = Store::open(&path, owner.clone()).unwrap();
    let db = Connection::open(&path).unwrap();
    db.execute("UPDATE storage_policy SET workspace_mib=1", [])
        .unwrap();
    let mut run = |t: &Target, req| owner.run(&mut store, Subject::User, on(t, req));
    let work = target();
    let body = "x".repeat(65536);
    let first = draft(run(&work, create(None, "0", &body)));
    let mut version = 1;
    for i in 1..100 {
        let result = run(&work, edit(&first.message, version, &i.to_string(), &body));
        if result == Err(Failure::QuotaExceeded) {
            break;
        }
        version = draft(result).version;
    }
    assert_eq!(version, 14);
    let draft_limit = 1024 * 1024 * 9 / 10;
    let padding = "x".repeat((draft_limit - checked(&db) - 500) as usize);
    let latest = draft(run(&work, edit(&first.message, version, "fill", &padding)));
    assert_eq!(
        run(
            &work,
            edit(&first.message, latest.version, "extra", &"x".repeat(512))
        ),
        Err(Failure::QuotaExceeded)
    );
    assert_eq!(draft(run(&work, read(&first.message, None))), latest);
    assert!(checked(&db) < draft_limit);
    assert_eq!(
        run(&work, create(None, "0", &body)),
        Ok(Reply::Draft(first))
    );
    let mut other = target();
    other.resource.workspace = "other".into();
    draft(run(&other, create(None, "new", &body)));
    draft(run(&other, create(None, "more", &body)));
    let publish = notices::send(&latest, vec![Author::User]);
    let batch = run(&work, publish.clone()).unwrap();
    let before = checked(&db);
    assert!(before > 1024 * 1024);
    let used = db
        .query_row(
            "SELECT used FROM workspace_usage WHERE workspace='workspace'",
            [],
            |row| row.get::<_, i64>(0),
        )
        .unwrap();
    assert!(used > draft_limit);
    db.execute("UPDATE storage_policy SET profile_mib=1", [])
        .unwrap();
    assert_eq!(
        run(&other, create(None, "denied", "one")),
        Err(Failure::QuotaExceeded)
    );
    assert_eq!(run(&work, publish), Ok(batch));
    let Reply::Deliveries(items) = run(&work, Request::Inbox).unwrap() else {
        panic!()
    };
    let Reply::Delivery(item) = run(
        &work,
        Request::Deliver {
            publication_id: items[0].notice.link.publication_id.clone(),
        },
    )
    .unwrap() else {
        panic!()
    };
    assert_eq!(item.status, DeliveryStatus::Delivered);
    assert_eq!(checked(&db), before);
}

#[test]
fn the_notice_that_crosses_the_limit_rolls_back_the_whole_publication() {
    let home = tempdir().unwrap();
    let path = home.path().join("db");
    let owner = Owner::default();
    let mut store = Store::open(&path, owner.clone()).unwrap();
    let db = Connection::open(&path).unwrap();
    let mut run = |req| owner.run(&mut store, Subject::User, on(&target(), req));
    let saved = draft(run(create(None, "first", "publish")));
    let padding = draft(run(create(None, "padding", "")));
    drop(store);
    // An older database can carry arbitrarily long drafts. Leave room for
    // the counter, number, publication and membership, but not the notice.
    let bytes = 1024 * 1024 - checked(&db) - 850;
    let legacy = "x".repeat(bytes as usize);
    db.execute(
        "UPDATE revisions SET body=?1 WHERE message=?2",
        rusqlite::params![legacy, padding.message.message_id],
    )
    .unwrap();
    db.execute_batch(
        "DROP TABLE workspace_usage; DROP TABLE storage_policy; PRAGMA user_version=4;",
    )
    .unwrap();
    let mut store = Store::open(&path, owner.clone()).unwrap();
    db.execute("UPDATE storage_policy SET profile_mib=1", [])
        .unwrap();
    let before = checked(&db);
    let mut run = |req| owner.run(&mut store, Subject::User, on(&target(), req));
    assert_eq!(draft(run(create(None, "padding", &legacy))).body, legacy);
    assert_eq!(
        run(notices::send(&saved, vec![Author::User])),
        Err(Failure::QuotaExceeded)
    );
    assert_eq!(checked(&db), before);
    assert_eq!(run(Request::Inbox), Ok(Reply::Deliveries(vec![])));
    let Reply::Drafts(list) = run(Request::List).unwrap() else {
        panic!()
    };
    assert_eq!(list.len(), 2);
    let Reply::Publication(batch) = run(notices::send(&saved, vec![])).unwrap() else {
        panic!()
    };
    assert_eq!(batch.number, 1);
    checked(&db);
}

#[test]
fn oversized_inputs_do_not_leave_partial_rows() {
    let home = tempdir().unwrap();
    let path = home.path().join("db");
    let owner = Owner::default();
    let mut store = Store::open(&path, owner.clone()).unwrap();
    let db = Connection::open(&path).unwrap();
    let mut run = |req| owner.run(&mut store, Subject::User, on(&target(), req));
    assert_eq!(
        run(create(None, "body", &"é".repeat(32769))),
        Err(Failure::Invalid)
    );
    assert_eq!(
        run(create(None, &"k".repeat(1025), "body")),
        Err(Failure::Invalid)
    );
    let saved = draft(run(create(None, "ok", "a")));
    let before = checked(&db);
    assert_eq!(
        run(notices::send(&saved, vec![Author::User; 257])),
        Err(Failure::Invalid)
    );
    let mut many = notices::send(&saved, vec![]);
    if let Request::Publish { selected, .. } = &mut many {
        for i in 0..1024 {
            selected.push(keepdeck_discussions_api::Revision {
                message_id: i.to_string(),
                version: 1,
            });
        }
    }
    assert_eq!(run(many), Err(Failure::Invalid));
    let mut huge = target();
    huge.presentation = Presentation::Git {
        snapshot: "s".repeat(256 * 1024),
    };
    assert_eq!(
        owner.run(
            &mut store,
            Subject::User,
            on(&huge, create(None, "huge", "a"))
        ),
        Err(Failure::Invalid)
    );
    assert_eq!(checked(&db), before);
}
