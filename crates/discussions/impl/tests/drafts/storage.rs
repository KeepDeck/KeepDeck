use super::*;
use keepdeck_discussions_api::{
    anchor::{Anchor, Excerpt},
    Author, DeliveryStatus,
};
use rusqlite::types::ValueRef;

const RESTORE_V4: &str = "
    DROP VIEW anchored_drafts;
    CREATE VIEW anchored_drafts AS SELECT d.*, p.git_source, a.payload
        FROM drafts d JOIN rounds p ON p.review=d.review AND p.number=d.round
        LEFT JOIN anchors a ON a.review=d.review AND a.thread=d.thread;
    DROP INDEX private_positions; ALTER TABLE messages DROP COLUMN draft_scope; DROP INDEX author_position; ALTER TABLE messages DROP COLUMN draft_position;
    DROP INDEX review_position;
    DROP INDEX review_roots;
    DROP INDEX thread_history;
    ALTER TABLE messages DROP COLUMN visible_at;
    DROP INDEX thread_root;
    ALTER TABLE messages DROP COLUMN is_reply;
    DROP TABLE thread_tasks;
    DROP TABLE review_assignments;
    DROP TABLE decisions;
    DROP TABLE presentations;
    DROP TABLE workspace_usage;
    DROP TABLE storage_policy;
    DROP TABLE review_inputs;
    ALTER TABLE rounds DROP COLUMN provenance;
    PRAGMA user_version=4;";

fn restore_v4(db: &Connection) {
    restore_v14(db);
    db.execute_batch(RESTORE_V4).unwrap();
}

// Independent oracle. Walk the stored values, not SQL expressions or views.
fn recount(db: &Connection) -> i64 {
    let mut total = 0;
    for table in [
        "reviews",
        "decisions",
        "presentations",
        "rounds",
        "messages",
        "revisions",
        "anchors",
        "review_counters",
        "thread_tasks",
        "review_assignments",
        "public_reviews",
        "publications",
        "published_versions",
        "notice_batches",
        "notices",
        "review_inputs",
    ] {
        let mut query = db.prepare(&format!("SELECT * FROM {table}")).unwrap();
        let columns = query.column_count();
        let mut rows = query.query([]).unwrap();
        while let Some(row) = rows.next().unwrap() {
            if table == "notice_batches" && row.get_ref("publication").unwrap() != ValueRef::Null {
                if let ValueRef::Text(bytes) = row.get_ref("message").unwrap() {
                    total += bytes.len() as i64;
                }
                continue;
            }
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

pub(super) fn checked(db: &Connection) -> i64 {
    let actual = recount(db);
    for sql in [
        "SELECT used FROM storage_policy",
        "SELECT coalesce(sum(used),0) FROM project_usage",
    ] {
        assert_eq!(
            db.query_row(sql, [], |row| row.get::<_, i64>(0)).unwrap(),
            actual
        );
    }
    actual
}

fn forget(project: &str) -> Operation {
    Operation::ForgetProject {
        project: project.into(),
    }
}

#[test]
fn old_artifact_history_and_undelivered_links_survive_migration_and_other_project_cleanup() {
    let home = tempdir().unwrap();
    let path = home.path().join("db");
    let owner = Owner::default();
    let mut store = Store::open(&path, owner.clone()).unwrap();
    let mut artifact = target();
    artifact.resource.project = "original".into();
    artifact.resource.source = Source::Artifact {
        slug: "plan".into(),
        generation: "g1".into(),
    };
    artifact.presentation = Presentation::Artifact { version: 1 };
    let quote = "Решение";
    let request = Request::Create {
        review: None,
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
    restore_v4(&db);
    // What the first start moved, the second reads as it is.
    drop(Store::open(&path, owner.clone()).unwrap());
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
fn a_store_of_schema_21_keeps_each_projects_texts_links_and_quota_over_two_starts() {
    use keepdeck_discussions_api::StorageRequest;

    let home = tempdir().unwrap();
    let path = home.path().join("db");
    let owner = Owner::default();
    let mut store = Store::open(&path, owner.clone()).unwrap();
    let mut other = target();
    other.resource.project = "other".into();
    let projects = [target(), other];
    for (n, project) in projects.iter().enumerate() {
        let mut run = |req| owner.run(&mut store, Subject::User, on(project, req));
        let shared = draft(run(create(None, &format!("shared-{n}"), &format!("public {n}"))));
        let uid = &shared.message.review_uid;
        draft(run(create(Some(uid), &format!("kept-{n}"), "not published")));
        // One author's publication keys are one space across projects.
        let mut publish = notices::send(&shared, vec![Author::User]);
        if let Request::Publish { key, .. } = &mut publish {
            *key = format!("batch-{n}");
        }
        run(publish).unwrap();
    }
    let seen = |store: &mut Store<Owner>| {
        let mut seen = vec![owner.run(store, Subject::User, Operation::Storage(StorageRequest::Read))];
        for project in &projects {
            let mut run = |req| owner.run(store, Subject::User, on(project, req));
            let inbox = run(Request::Inbox).unwrap();
            let Reply::Deliveries(items) = &inbox else { panic!() };
            let link = items[0].notice.link.clone();
            seen.push(run(Request::Open { link }));
            seen.push(run(Request::List { before: None }));
            seen.push(Ok(inbox));
        }
        seen
    };
    let before = seen(&mut store);
    assert!(before.iter().all(Result::is_ok), "{before:?}");
    drop(store);
    let db = Connection::open(&path).unwrap();
    let used = checked(&db);
    restore_v21(&db);
    for _ in 0..2 {
        let mut store = Store::open(&path, owner.clone()).unwrap();
        assert_eq!(seen(&mut store), before);
        assert_eq!(checked(&db), used);
    }
}

#[test]
fn draft_reserve_stops_growth_but_publication_and_receipts_still_fit() {
    let home = tempdir().unwrap();
    let path = home.path().join("db");
    let owner = Owner::default();
    let mut store = Store::open(&path, owner.clone()).unwrap();
    let db = Connection::open(&path).unwrap();
    db.execute("UPDATE storage_policy SET project_mib=1", [])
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
    other.resource.project = "other".into();
    draft(run(&other, create(None, "new", &body)));
    draft(run(&other, create(None, "more", &body)));
    let publish = notices::send(&latest, vec![Author::User]);
    let batch = run(&work, publish.clone()).unwrap();
    let before = checked(&db);
    assert!(before > 1024 * 1024);
    let used = db
        .query_row(
            "SELECT used FROM project_usage WHERE project='workspace'",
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
            notice_id: items[0].notice.id.clone(),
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
    restore_v4(&db);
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
    let Reply::Drafts {
        items: list,
        before: None,
    } = run(Request::List { before: None }).unwrap()
    else {
        panic!()
    };
    assert_eq!(list.len(), 2);
    let Reply::Publication { receipt: batch, .. } = run(notices::send(&saved, vec![])).unwrap()
    else {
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

#[test]
fn only_a_current_user_can_change_limits_and_lowering_them_never_erases_data() {
    use keepdeck_discussions_api::{StorageLevel, StorageLimits, StorageRequest};
    let home = tempdir().unwrap();
    let path = home.path().join("db");
    let owner = Owner::default();
    let mut store = Store::open(&path, owner.clone()).unwrap();
    let read_settings = Operation::Storage(StorageRequest::Read);
    let set = |version, project_mib, profile_mib| {
        Operation::Storage(StorageRequest::Set {
            version,
            limits: StorageLimits {
                project_mib,
                profile_mib,
            },
        })
    };
    let mut run = |who, op| owner.run(&mut store, who, op);
    for subject in [agent(FIRST), Subject::Lifecycle] {
        assert_eq!(
            run(subject.clone(), read_settings.clone()),
            Err(Failure::Denied)
        );
        assert_eq!(run(subject, set(1, 1, 1)), Err(Failure::Denied));
    }
    assert_eq!(run(Subject::User, set(1, 0, 1)), Err(Failure::Invalid));
    owner.change(2, None);
    assert_eq!(run(Subject::User, set(1, 1, 1)), Err(Failure::Denied));
    let Reply::Storage(initial) = run(Subject::User, read_settings.clone()).unwrap() else {
        panic!()
    };
    assert_eq!(initial.version, 1);
    assert_eq!(initial.limits.project_mib, 128);
    assert_eq!(initial.limits.profile_mib, 512);
    assert_eq!(initial.profile.used, 0);
    assert!(initial.projects.is_empty());
    assert_eq!(initial.warning_percent, 80);
    assert_eq!(initial.reserve_percent, 10);
    let mut t = target();
    for i in 0..15 {
        if i >= 13 {
            t.resource.project = "other".into();
        }
        draft(run(
            Subject::User,
            on(&t, create(None, &i.to_string(), &"a".repeat(65536))),
        ));
    }
    let Reply::Storage(warn) = run(Subject::User, set(1, 1, 1)).unwrap() else {
        panic!()
    };
    assert_eq!(warn.profile.level, StorageLevel::Reserved);
    assert_eq!(warn.projects[0].budget.level, StorageLevel::Warning);
    assert_eq!(warn.projects[1].budget.level, StorageLevel::Normal);
    assert_eq!(run(Subject::User, set(1, 10, 10)), Err(Failure::Conflict));
    assert_eq!(
        run(Subject::User, on(&t, create(None, "next", "body"))),
        Err(Failure::QuotaExceeded)
    );
    run(Subject::User, set(2, 1, 2)).unwrap();
    draft(run(
        Subject::User,
        on(&t, create(None, "next", &"b".repeat(65536))),
    ));
    let Reply::Storage(full) = run(Subject::User, set(3, 1, 1)).unwrap() else {
        panic!()
    };
    assert_eq!(full.profile.level, StorageLevel::Full);
    assert!(full.profile.used > warn.profile.used);
    let Reply::Drafts {
        items: list,
        before: None,
    } = run(Subject::User, on(&t, Request::List { before: None })).unwrap()
    else {
        panic!()
    };
    assert_eq!(list.len(), 3);
    drop(store);
    let mut store = Store::open(&path, owner.clone()).unwrap();
    let Reply::Storage(saved) = owner.run(&mut store, Subject::User, read_settings).unwrap() else {
        panic!()
    };
    assert_eq!(saved.version, 4);
    assert_eq!(saved.limits, full.limits);
    assert_eq!(saved.profile, full.profile);
    assert_eq!(saved.database_bytes, std::fs::metadata(path).unwrap().len());
    assert!(saved.free_pages * saved.page_bytes <= saved.database_bytes);
}
