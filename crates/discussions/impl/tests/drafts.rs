use keepdeck_discussions::{Authority, Presence, Store, Subject};
use keepdeck_discussions_api::{
    Author, Draft, Failure, GitProvenance, Message, Operation, Presentation, Reply, Request,
    Resource, Source, Target,
};
use rusqlite::Connection;
use std::sync::{Arc, Mutex, MutexGuard};
use tempfile::tempdir;

#[path = "drafts/anchors.rs"]
mod anchors;
#[path = "drafts/deletion.rs"]
mod deletion;
#[path = "drafts/discussions.rs"]
mod discussions;
#[path = "drafts/input.rs"]
mod input;
#[path = "drafts/notices.rs"]
mod notices;
#[path = "drafts/publication.rs"]
mod publication;
#[path = "drafts/queue.rs"]
mod queue;
#[path = "drafts/rounds.rs"]
mod rounds;
#[path = "drafts/storage.rs"]
mod storage;

const FIRST: &str = "1b7ac324-a0a5-4bdd-8780-68dd358f8e3f";
const SECOND: &str = "b58230e2-459b-4f4a-b8a0-c5e60738d451";

fn agent(uuid: &str) -> Subject {
    Subject::Agent {
        assignment_uuid: uuid.into(),
    }
}

#[derive(Default)]
struct Access {
    generation: u32,
    checks: usize,
    change_at: Option<usize>,
    replace_with: Option<Subject>,
    receiver: notices::Receiver,
    provenance: Option<GitProvenance>,
    descends: Option<bool>,
}

#[derive(Default, Clone)]
struct Owner(Arc<Mutex<Access>>);

struct Grant {
    subject: Subject,
    operation: Operation,
    generation: u32,
}

impl Authority for Owner {
    type Grant = Grant;
    type Guard<'a> = MutexGuard<'a, Access>;

    fn storage_project_visible(&self, _: &Self::Guard<'_>, _: &str) -> bool {
        true
    }

    fn can_present(&self, grant: &Grant, guard: &Self::Guard<'_>, _: &Target, _: &str) -> bool {
        guard.provenance.is_some() || matches!(grant.subject, Subject::Agent { .. })
    }

    fn git_provenance<'a>(&self, guard: &'a Self::Guard<'_>) -> Option<&'a GitProvenance> {
        guard.provenance.as_ref()
    }

    fn git_descends(&self, _: &Grant, _: &str, _: &str) -> Option<bool> {
        self.0
            .try_lock()
            .expect("Git I/O outside the guard")
            .descends
    }

    fn recipient_presence<'r>(
        &self,
        guard: &Self::Guard<'_>,
        _: &Target,
        recipients: &'r [Author],
    ) -> Vec<(&'r Author, Option<Presence>)> {
        recipients
            .iter()
            .map(|who| (who, guard.receiver.presence(who)))
            .collect()
    }

    fn notify(
        &self,
        _: &Grant,
        guard: &Self::Guard<'_>,
        notice: &keepdeck_discussions_api::Notice,
    ) -> Option<keepdeck_discussions::Ack> {
        Some(guard.receiver.receive(notice))
    }

    fn lock<'a>(
        &'a self,
        grant: &'a Grant,
        operation: &Operation,
    ) -> Option<(Subject, Self::Guard<'a>)> {
        let mut state = self.0.try_lock().expect("the previous guard was released");
        state.checks += 1;
        let mut subject = grant.subject.clone();
        if state.change_at == Some(state.checks) {
            if let Some(new) = state.replace_with.take() {
                subject = new;
            } else {
                // Both revoke and re-grant have happened since the last check.
                state.generation += 2;
            }
        }
        (grant.generation == state.generation && grant.operation == *operation)
            .then_some((subject, state))
    }
}

impl Owner {
    fn round_source(&self, provenance: Option<GitProvenance>, descends: Option<bool>) {
        let mut state = self.0.lock().unwrap();
        state.provenance = provenance;
        state.descends = descends;
    }

    fn working_rounds() -> Self {
        let owner = Self::default();
        owner.round_source(
            Some(GitProvenance {
                kind: keepdeck_discussions_api::GitComparisonKind::Working,
                before: Some("a".repeat(40)),
                after: None,
                base: None,
                branch: Some(b"feature".to_vec()),
            }),
            None,
        );
        owner
    }

    fn issue(&self, subject: Subject, operation: &Operation) -> Grant {
        Grant {
            subject,
            operation: operation.clone(),
            generation: self.0.lock().unwrap().generation,
        }
    }

    fn change(&self, at: usize, replace_with: Option<Subject>) {
        let mut state = self.0.lock().unwrap();
        state.change_at = Some(state.checks + at);
        state.replace_with = replace_with;
    }

    fn run(
        &self,
        store: &mut Store<Self>,
        subject: Subject,
        operation: Operation,
    ) -> Result<Reply, Failure> {
        let grant = self.issue(subject, &operation);
        let mut answer = None;
        store.execute(&grant, &operation, |reply| {
            assert!(self.0.try_lock().is_err(), "reply escaped the access guard");
            answer = Some(reply);
        })?;
        answer.expect("a reply under the guard")
    }
}

fn target() -> Target {
    Target {
        resource: Resource {
            project: "workspace".into(),
            instance: "instance-a".into(),
            source: Source::Git {
                repository: "repo".into(),
                worktree: "checkout".into(),
            },
        },
        presentation: Presentation::Git {
            snapshot: "s1".into(),
        },
    }
}

fn on(target: &Target, request: Request) -> Operation {
    Operation::Draft {
        target: Box::new(target.clone()),
        request,
    }
}

fn create(review: Option<&str>, key: &str, body: &str) -> Request {
    Request::Create {
        review: review.map(|uid| keepdeck_discussions_api::ReviewRound {
            review_uid: uid.into(),
            number: 1,
        }),
        anchor: None,
        key: key.into(),
        body: body.into(),
    }
}

fn edit(message: &Message, expected_version: u32, key: &str, body: &str) -> Request {
    Request::Edit {
        message: message.clone(),
        expected_version,
        key: key.into(),
        body: body.into(),
    }
}

fn read(message: &Message, version: Option<u32>) -> Request {
    Request::Read {
        message: message.clone(),
        version,
    }
}

fn draft(reply: Result<Reply, Failure>) -> Draft {
    let Reply::Draft(found) = reply.unwrap() else {
        panic!("expected one draft")
    };
    found
}

fn restore_v21(db: &Connection) {
    db.execute_batch(
        "ALTER TABLE reviews RENAME COLUMN project TO workspace;
         ALTER TABLE review_counters RENAME COLUMN project TO workspace;
         ALTER TABLE public_reviews RENAME COLUMN project TO workspace;
         ALTER TABLE review_inputs RENAME COLUMN project TO workspace;
         ALTER TABLE review_pairs RENAME COLUMN project TO workspace;
         ALTER TABLE discussion_reviews RENAME COLUMN project TO workspace;
         ALTER TABLE discussion_threads RENAME COLUMN project TO workspace;
         ALTER TABLE discussion_departures RENAME COLUMN project TO workspace;
         ALTER TABLE project_usage RENAME TO workspace_usage;
         ALTER TABLE workspace_usage RENAME COLUMN project TO workspace;
         ALTER TABLE storage_policy RENAME COLUMN project_mib TO workspace_mib;
         PRAGMA user_version=21;",
    )
    .unwrap();
}

fn restore_v20(db: &Connection) {
    restore_v21(db);
    db.execute_batch(
        "ALTER TABLE notice_batches DROP COLUMN thread;
         PRAGMA user_version=20;",
    )
    .unwrap();
}

fn restore_v19(db: &Connection) {
    restore_v20(db);
    db.execute_batch(
        "DROP TABLE deleted_replies;
         ALTER TABLE discussion_threads DROP COLUMN deleted;
         PRAGMA user_version=19;",
    )
        .unwrap();
}

fn restore_v18(db: &Connection) {
    restore_v19(db);
    db.execute_batch(
        "DROP TABLE discussion_departures;
         DROP TABLE discussion_threads;
         DROP TABLE discussion_reviews;
         DROP TABLE review_pairs;
         ALTER TABLE public_reviews DROP COLUMN pair;
         ALTER TABLE review_counters DROP COLUMN revision;
         PRAGMA user_version=18;",
    )
    .unwrap();
}

fn restore_v17(db: &Connection) {
    restore_v18(db);
    db.execute_batch(
        "ALTER TABLE decisions DROP COLUMN unchecked;
         PRAGMA user_version=17;",
    )
    .unwrap();
}

fn restore_v16(db: &Connection) {
    restore_v17(db);
    db.execute_batch(
        "ALTER TABLE notices RENAME TO new_notices;
         DROP INDEX notices_by_recipient;",
    )
    .unwrap();
    db.execute_batch(include_str!("../src/infrastructure/notices.sql"))
        .unwrap();
    db.execute_batch(
        "INSERT INTO notices(id,publication,recipient,status)
         SELECT id,publication,recipient,status FROM new_notices ORDER BY rowid;
         DROP TABLE new_notices;
         DROP TABLE notice_batches;
         PRAGMA user_version=16;",
    )
    .unwrap();
}

fn restore_v15(db: &Connection) {
    restore_v16(db);
    db.execute_batch(
        "DROP INDEX thread_positions;
         ALTER TABLE messages DROP COLUMN reply_number;
         PRAGMA user_version=15;",
    )
    .unwrap();
}

fn restore_v14(db: &Connection) {
    restore_v15(db);
    db.execute_batch(
        "DROP VIEW anchored_drafts;
         DROP INDEX private_positions;
         DROP INDEX private_review_positions;
         ALTER TABLE messages DROP COLUMN discarded;
         CREATE INDEX private_positions ON messages(author,draft_scope,draft_position,review,round,id)
             WHERE visible_at IS NULL;
         CREATE VIEW anchored_drafts AS
            SELECT d.*, p.git_source, a.payload, p.presentation AS original_presentation, m.is_reply
            FROM drafts d
            JOIN messages m ON m.id=d.message
            LEFT JOIN anchors a ON a.review=d.review AND a.thread=d.thread
            JOIN rounds p ON p.review=d.review AND p.number=coalesce(a.original_round,d.round);
         PRAGMA user_version=14;",
    ).unwrap();
}

#[test]
fn private_pages_survive_migration_and_publication_but_not_revocation() {
    let home = tempdir().unwrap();
    let path = home.path().join("discussions.sqlite");
    let owner = Owner::default();
    let mut store = Store::open(&path, owner.clone()).unwrap();
    let mut elsewhere = target();
    elsewhere.presentation = Presentation::Git {
        snapshot: "s2".into(),
    };
    let mut mine = Vec::new();
    for i in 0..18 {
        let request = create(None, &format!("note-{i}"), &format!("body {i}"));
        mine.push(draft(owner.run(
            &mut store,
            agent(FIRST),
            on(&target(), request.clone()),
        )));
        draft(owner.run(&mut store, agent(SECOND), on(&target(), request.clone())));
        draft(owner.run(&mut store, agent(FIRST), on(&elsewhere, request)));
    }
    mine[0] = draft(owner.run(
        &mut store,
        agent(FIRST),
        on(&target(), edit(&mine[0].message, 1, "again", "latest")),
    ));
    drop(store);
    restore_v14(&Connection::open(&path).unwrap());
    Connection::open(&path)
        .unwrap()
        .execute_batch(
            "DROP INDEX private_positions; ALTER TABLE messages DROP COLUMN draft_scope; DROP INDEX author_position;
         ALTER TABLE messages DROP COLUMN draft_position; ALTER TABLE rounds DROP COLUMN provenance;
         DROP TABLE review_inputs;
         PRAGMA user_version=10;",
        )
        .unwrap();
    let mut store = Store::open(&path, owner.clone()).unwrap();
    let list = |before| on(&target(), Request::List { before });
    let Reply::Drafts {
        items,
        before: Some(cursor),
    } = owner.run(&mut store, agent(FIRST), list(None)).unwrap()
    else {
        panic!()
    };
    assert_eq!(items, mine[2..].iter().rev().cloned().collect::<Vec<_>>());
    owner
        .run(
            &mut store,
            agent(FIRST),
            on(&target(), notices::send(&mine[2], vec![])),
        )
        .unwrap();
    drop(store);
    // A v11 database already has cursors. Rebuilding the target index must not
    // renumber them or bring published rows back into the private list.
    restore_v14(&Connection::open(&path).unwrap());
    Connection::open(&path)
        .unwrap()
        .execute_batch(
            "DROP INDEX private_positions;
             ALTER TABLE messages DROP COLUMN draft_scope;
             ALTER TABLE rounds DROP COLUMN provenance;
             DROP TABLE review_inputs;
             CREATE INDEX private_positions ON messages(author,draft_position,review,round,id)
                WHERE visible_at IS NULL;
             PRAGMA user_version=11;
             VACUUM",
        )
        .unwrap();
    let mut store = Store::open(&path, owner.clone()).unwrap();
    let conn = Connection::open(&path).unwrap();
    let counts = conn
        .query_row(
            "SELECT count(DISTINCT draft_scope),count(draft_scope),count(*) FROM messages",
            [],
            |row| {
                Ok((
                    row.get::<_, u32>(0)?,
                    row.get::<_, u32>(1)?,
                    row.get::<_, u32>(2)?,
                ))
            },
        )
        .unwrap();
    assert_eq!(counts, (2, 53, 54));
    let next = list(Some(cursor));
    let grant = owner.issue(agent(FIRST), &next);
    owner.0.lock().unwrap().generation += 1;
    assert_eq!(
        store.execute(&grant, &next, |_| panic!("leaked page")),
        Err(Failure::Denied)
    );
    assert_eq!(
        owner.run(&mut store, agent(FIRST), next),
        Ok(Reply::Drafts {
            items: vec![mine[1].clone(), mine[0].clone()],
            before: None
        })
    );
}

#[test]
fn old_revisions_and_retries_survive_a_new_project_instance() {
    let home = tempdir().unwrap();
    let path = home.path().join("discussions.sqlite");
    let owner = Owner::default();
    let mut store = Store::open(&path, owner.clone()).unwrap();
    let mut t = target();
    let first = create(None, "new", "one");
    let a = draft(owner.run(&mut store, Subject::User, on(&t, first.clone())));
    let change = edit(&a.message, 1, "edit", "two");
    let b = draft(owner.run(&mut store, Subject::User, on(&t, change.clone())));
    assert_eq!(
        b,
        Draft {
            body: "two".into(),
            version: 2,
            ..a.clone()
        }
    );
    drop(store);
    t.resource.instance = "instance-b".into();
    let mut store = Store::open(&path, owner.clone()).unwrap();
    let mut run = |request| owner.run(&mut store, Subject::User, on(&t, request));
    assert_eq!(draft(run(read(&a.message, Some(1)))), a);
    assert_eq!(draft(run(read(&a.message, None))), b);
    assert_eq!(draft(run(first)), a);
    assert_eq!(draft(run(change)), b);
    assert_eq!(run(create(None, "new", "changed")), Err(Failure::Conflict));
    assert_eq!(
        run(edit(&a.message, 1, "stale", "lost")),
        Err(Failure::Conflict)
    );
    assert_eq!(
        run(Request::List { before: None }),
        Ok(Reply::Drafts {
            items: vec![b],
            before: None
        })
    );
}

#[test]
fn independent_messages_and_parallel_reviews_share_only_the_intended_round() {
    let home = tempdir().unwrap();
    let owner = Owner::default();
    let mut store = Store::open(&home.path().join("db"), owner.clone()).unwrap();
    let mut run = |request| owner.run(&mut store, agent(FIRST), on(&target(), request));
    let a = draft(run(create(None, "a", "one")));
    let next = create(Some(&a.message.review_uid), "b", "two");
    let b = draft(run(next.clone()));
    let c = draft(run(create(None, "c", "one")));
    assert_eq!(a.message.review_uid, b.message.review_uid);
    assert_eq!((a.round, b.round), (1, 1));
    assert_ne!(a.thread_id, b.thread_id);
    assert_ne!(a.message.message_id, b.message.message_id);
    assert_ne!(a.message.review_uid, c.message.review_uid);
    assert_eq!(draft(run(next)), b);
    assert_eq!(run(create(None, "b", "two")), Err(Failure::Conflict));
    assert_eq!(draft(run(read(&a.message, None))), a);
    let crossed = Message {
        review_uid: c.message.review_uid,
        message_id: b.message.message_id,
    };
    assert_eq!(run(read(&crossed, None)), Err(Failure::Missing));
}

#[test]
fn a_new_assignment_at_the_same_address_cannot_read_edit_append_or_discover_by_retry() {
    let home = tempdir().unwrap();
    let path = home.path().join("db");
    let owner = Owner::default();
    let mut store = Store::open(&path, owner.clone()).unwrap();
    let first = on(&target(), create(None, "reuse", "private"));
    let a = draft(owner.run(&mut store, agent(FIRST), first.clone()));
    drop(store);
    let mut store = Store::open(&path, owner.clone()).unwrap();
    for other in [agent(SECOND), Subject::User] {
        let mut run = |request| owner.run(&mut store, other.clone(), on(&target(), request));
        assert_eq!(
            run(Request::List { before: None }),
            Ok(Reply::Drafts {
                items: vec![],
                before: None
            })
        );
        assert_eq!(run(read(&a.message, Some(1))), Err(Failure::Missing));
        assert_eq!(run(edit(&a.message, 1, "e", "new")), Err(Failure::Missing));
        assert_eq!(
            run(create(Some(&a.message.review_uid), "b", "new")),
            Err(Failure::Missing)
        );
        let own = draft(run(create(None, "reuse", "private")));
        assert_ne!(own.message, a.message);
    }
    assert_eq!(draft(owner.run(&mut store, agent(FIRST), first)), a);
}

#[test]
fn another_project_checkout_generation_or_presentation_cannot_reuse_a_review() {
    let home = tempdir().unwrap();
    let owner = Owner::default();
    let mut store = Store::open(&home.path().join("db"), owner.clone()).unwrap();
    let git = target();
    let mut artifact = git.clone();
    artifact.resource.source = Source::Artifact {
        slug: "plan".into(),
        generation: "g1".into(),
    };
    artifact.presentation = Presentation::Artifact { version: 1 };
    for base in [git, artifact] {
        let a = draft(owner.run(
            &mut store,
            Subject::User,
            on(&base, create(None, "k", "private")),
        ));
        let mut project = base.clone();
        project.resource.project = "other".into();
        let mut resource = base.clone();
        match &mut resource.resource.source {
            Source::Git { worktree, .. } => *worktree = "another".into(),
            Source::Artifact { generation, .. } => *generation = "g2".into(),
        }
        let mut presented = base.clone();
        match &mut presented.presentation {
            Presentation::Git { snapshot } => *snapshot = "s2".into(),
            Presentation::Artifact { version } => *version = 2,
            Presentation::Unavailable => unreachable!(),
        }
        for other in [project, resource, presented] {
            let mut run = |request| owner.run(&mut store, Subject::User, on(&other, request));
            assert_eq!(run(read(&a.message, None)), Err(Failure::Missing));
            assert_eq!(
                run(create(Some(&a.message.review_uid), "b", "x")),
                Err(Failure::Missing)
            );
            assert_eq!(
                run(Request::List { before: None }),
                Ok(Reply::Drafts {
                    items: vec![],
                    before: None
                })
            );
        }
    }
}

#[test]
fn revocation_and_subject_changes_gate_the_transaction_and_the_reply_separately() {
    for stage in 1..=3 {
        for replacement in [None, Some(agent(SECOND))] {
            if stage == 1 && replacement.is_some() {
                continue;
            }
            let home = tempdir().unwrap();
            let path = home.path().join("db");
            let owner = Owner::default();
            let store = Store::open(&path, owner.clone()).unwrap();
            let create = on(&target(), create(None, "k", "secret"));
            let grant = owner.issue(agent(FIRST), &create);
            owner.change(stage, replacement);
            assert_eq!(
                store.execute(&grant, &create, |_| panic!("leaked reply")),
                Err(Failure::Denied)
            );
            drop(store);
            let mut store = Store::open(&path, owner.clone()).unwrap();
            let list = on(&target(), Request::List { before: None });
            let Reply::Drafts {
                items: before,
                before: None,
            } = owner.run(&mut store, agent(FIRST), list.clone()).unwrap()
            else {
                panic!()
            };
            // Only a lost delivery leaves a committed revision to replay.
            assert_eq!(before.len(), usize::from(stage == 3));
            let saved = draft(owner.run(&mut store, agent(FIRST), create));
            if stage == 3 {
                assert_eq!(before[0], saved);
            }
            assert_eq!(
                owner.run(&mut store, agent(FIRST), list),
                Ok(Reply::Drafts {
                    items: vec![saved],
                    before: None
                })
            );
        }
    }
}

#[test]
fn a_read_grant_cannot_be_substituted_and_a_late_revocation_hides_a_private_read() {
    let home = tempdir().unwrap();
    let owner = Owner::default();
    let mut store = Store::open(&home.path().join("db"), owner.clone()).unwrap();
    let add = on(&target(), create(None, "k", "secret"));
    let saved = draft(owner.run(&mut store, Subject::User, add.clone()));
    let operation = on(&target(), read(&saved.message, None));
    let grant = owner.issue(Subject::User, &operation);
    let mut new_page = target();
    new_page.resource.instance = "other".into();
    for changed in [add, on(&new_page, read(&saved.message, None))] {
        assert_eq!(
            store.execute(&grant, &changed, |_| panic!("substituted")),
            Err(Failure::Denied)
        );
    }
    owner.change(2, None);
    assert_eq!(
        store.execute(&grant, &operation, |_| panic!("leaked read")),
        Err(Failure::Denied)
    );
}

#[test]
fn only_lifecycle_can_forget_a_project_and_cleanup_survives_retries_and_restart() {
    let home = tempdir().unwrap();
    let path = home.path().join("db");
    let owner = Owner::default();
    let mut store = Store::open(&path, owner.clone()).unwrap();
    let mut elsewhere = target();
    elsewhere.resource.project = "other".into();
    let add = on(&target(), create(None, "k", "private"));
    let other = draft(owner.run(
        &mut store,
        Subject::User,
        on(&elsewhere, create(None, "k", "kept")),
    ));
    let a = draft(owner.run(&mut store, agent(FIRST), add.clone()));
    owner
        .run(
            &mut store,
            agent(FIRST),
            on(&target(), edit(&a.message, 1, "e", "edited")),
        )
        .unwrap();
    let forget = Operation::ForgetProject {
        project: target().resource.project,
    };
    assert_eq!(
        owner.run(&mut store, Subject::User, forget.clone()),
        Err(Failure::Denied)
    );
    owner.change(2, None);
    assert_eq!(
        owner.run(&mut store, Subject::Lifecycle, forget.clone()),
        Err(Failure::Denied)
    );
    assert_eq!(draft(owner.run(&mut store, agent(FIRST), add.clone())), a);
    for _ in 0..2 {
        assert_eq!(
            owner.run(&mut store, Subject::Lifecycle, forget.clone()),
            Ok(Reply::Forgotten)
        );
    }
    drop(store);
    let check = Connection::open(&path).unwrap();
    for table in ["reviews", "rounds", "messages", "revisions", "profile"] {
        let count: i64 = check
            .query_row(&format!("SELECT count(*) FROM {table}"), [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(count, 1, "{table}");
    }
    let mut store = Store::open(&path, owner.clone()).unwrap();
    assert_eq!(
        draft(owner.run(
            &mut store,
            Subject::User,
            on(&elsewhere, read(&other.message, None))
        )),
        other
    );
    assert_ne!(
        draft(owner.run(&mut store, agent(FIRST), add)).message,
        a.message
    );
}

#[test]
fn damage_does_not_mint_a_replacement_profile() {
    let home = tempdir().unwrap();
    let path = home.path().join("db");
    drop(Store::open(&path, Owner::default()).unwrap());
    for sql in ["UPDATE profile SET uuid = 'bad'", "DELETE FROM profile"] {
        Connection::open(&path).unwrap().execute(sql, []).unwrap();
        assert!(matches!(
            Store::open(&path, Owner::default()),
            Err(Failure::Unavailable)
        ));
    }
}
