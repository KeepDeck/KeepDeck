use super::*;
use keepdeck_discussions_api::anchor::{
    Anchor, Comparison, Context, Excerpt, File, GitAnchor, Location, Side,
};

pub(super) fn anchored(review: Option<&str>, key: &str, anchor: Anchor) -> Request {
    Request::Create {
        review: review.map(|uid| keepdeck_discussions_api::ReviewRound {
            review_uid: uid.into(),
            number: 1,
        }),
        anchor: Some(anchor),
        key: key.into(),
        body: "note".into(),
    }
}

fn artifact(generation: &str, version: u32) -> Target {
    Target {
        resource: Resource {
            source: Source::Artifact {
                slug: "plan".into(),
                generation: generation.into(),
            },
            ..target().resource
        },
        presentation: Presentation::Artifact { version },
    }
}

#[test]
fn reopened_original_quotes_can_be_located_in_a_later_projection_without_moving_the_thread() {
    // Inert projections. The second version changes markup, repeats a block,
    // drops one paragraph and removes a space in preformatted text.
    let v1 = "Дубль: Срок & цена.\n🚀 Заказ: Срок & цена.\nСнять: Отмена.\nкод: a  b";
    let v2 =
        "Дубль: Срок & цена.\nВвод\nещё\n🚀 Заказ: Срок & цена.\nДубль: Срок & цена.\nкод: a b";
    let home = tempdir().unwrap();
    let path = home.path().join("db");
    let owner = Owner::default();
    let mut store = Store::open(&path, owner.clone()).unwrap();
    let t = artifact("G", 1);
    let mut review = None;
    let mut saved = Vec::new();
    for (line, quote, expected) in [
        (0, "Срок & цена", Location::Ambiguous),
        (1, "Срок & цена", Location::Unique(39..50)),
        (2, "Отмена", Location::Missing),
        (3, "a  b", Location::Missing),
    ] {
        let block = v1.lines().nth(line).unwrap();
        let left = v1.find(block).unwrap();
        let start = left + block.find(quote).unwrap();
        let excerpt =
            Excerpt::capture(v1, start..start + quote.len(), left..left + block.len()).unwrap();
        let anchor = Anchor::ArtifactV1(excerpt);
        let request = anchored(review.as_deref(), &line.to_string(), anchor.clone());
        let created = draft(owner.run(&mut store, Subject::User, on(&t, request)));
        review = Some(created.message.review_uid.clone());
        saved.push((created.message, anchor, expected));
    }
    drop(store);
    let mut store = Store::open(&path, owner.clone()).unwrap();
    for (message, original, expected) in saved {
        let found = draft(owner.run(&mut store, Subject::User, on(&t, read(&message, None))));
        assert_eq!(found.round, 1);
        assert_eq!(found.anchor.as_ref(), Some(&original));
        let Some(Anchor::ArtifactV1(excerpt)) = found.anchor else {
            panic!()
        };
        assert_eq!(excerpt.locate(Some(v2)), expected);
        assert_eq!(excerpt.locate(None), Location::Unavailable);
        if matches!(expected, Location::Unique(_)) {
            assert_eq!(excerpt.start..excerpt.end, 30..41);
            assert_eq!(
                (
                    excerpt.prefix.as_str(),
                    excerpt.quote.as_str(),
                    excerpt.suffix.as_str()
                ),
                ("🚀 Заказ: ", "Срок & цена", ".")
            );
        }
        for other in [artifact("G", 2), artifact("H", 1)] {
            assert_eq!(
                owner.run(&mut store, Subject::User, on(&other, read(&message, None))),
                Err(Failure::Missing)
            );
        }
    }
}

pub(super) fn git() -> Target {
    Target {
        presentation: Presentation::Git {
            snapshot: "ab".repeat(32),
        },
        ..target()
    }
}

pub(super) fn selection(path: &[u8], line: u32) -> Anchor {
    let file = File {
        path: path.into(),
        mode: Some(0o100644),
        oid: None,
        content: [7; 32],
        context: None,
    };
    let prefix = "before\r\n".repeat(line as usize);
    let text = format!("{prefix}selected\r\nafter");
    let start = prefix.len();
    Anchor::GitV1(Box::new(GitAnchor {
        comparison: [0xab; 32],
        source: Comparison::Working { head: None },
        before: Some(File {
            context: Some(Context {
                first_line: 3,
                text: "old\r\n".into(),
            }),
            content: [8; 32],
            ..file.clone()
        }),
        after: Some(file),
        side: Side::After,
        lines: line..line + 1,
        excerpt: Excerpt::capture(
            &text,
            start..start + 10,
            start.saturating_sub(24)..text.len(),
        )
        .unwrap(),
    }))
}

#[test]
fn selections_on_two_files_share_a_round_and_survive_edit_and_replay() {
    let home = tempdir().unwrap();
    let path = home.path().join("db");
    let owner = Owner::default();
    let mut store = Store::open(&path, owner.clone()).unwrap();
    let t = git();
    let original = selection(b"src/\xff", 2);
    let first = anchored(None, "a", original.clone());
    let a = draft(owner.run(&mut store, agent(FIRST), on(&t, first.clone())));
    let uid = &a.message.review_uid;
    let next = anchored(Some(uid), "b", selection(b"src/other", 7));
    let b = draft(owner.run(&mut store, agent(FIRST), on(&t, next.clone())));
    assert_eq!(a.message.review_uid, b.message.review_uid);
    assert_eq!(a.round, b.round);
    assert_ne!(a.thread_id, b.thread_id);
    assert_eq!(
        draft(owner.run(
            &mut store,
            agent(FIRST),
            on(&t, edit(&a.message, 1, "e", "changed"))
        ))
        .anchor,
        Some(original.clone())
    );
    drop(store);
    let mut store = Store::open(&path, owner.clone()).unwrap();
    let mut run = |request| owner.run(&mut store, agent(FIRST), on(&t, request));
    assert_eq!(draft(run(first)), a);
    assert_eq!(draft(run(next)), b);
    assert_eq!(
        draft(run(read(&a.message, Some(1)))).anchor,
        Some(original.clone())
    );
    let changed = draft(run(read(&a.message, None)));
    assert_eq!(changed.body, "changed");
    assert_eq!(changed.anchor, Some(original));
    assert_eq!(
        run(anchored(None, "a", selection(b"src/\xff", 3))),
        Err(Failure::Conflict)
    );
    assert_eq!(run(create(None, "a", "note")), Err(Failure::Conflict));
    let mut different = selection(b"src/other", 7);
    let Anchor::GitV1(ref mut other) = different else {
        panic!()
    };
    other.source = Comparison::Staged { head: None };
    assert_eq!(
        run(anchored(Some(uid), "c", different)),
        Err(Failure::Conflict)
    );
    let Reply::Drafts {
        items: list,
        before: None,
    } = run(Request::List { before: None }).unwrap()
    else {
        panic!()
    };
    assert_eq!(list.len(), 2);
    assert!(list.contains(&changed) && list.contains(&b));
}

#[test]
fn an_anchor_requires_the_verified_operation_and_the_exact_git_snapshot() {
    let home = tempdir().unwrap();
    let owner = Owner::default();
    let mut store = Store::open(&home.path().join("db"), owner.clone()).unwrap();
    let request = anchored(None, "a", selection(b"src/a", 2));
    let grant = owner.issue(agent(FIRST), &on(&git(), request.clone()));
    let changed = on(&git(), anchored(None, "a", selection(b"src/a", 3)));
    assert_eq!(
        store.execute(&grant, &changed, |_| panic!("substituted selection")),
        Err(Failure::Denied)
    );
    for wrong in [
        artifact("G", 1),
        Target {
            presentation: Presentation::Git {
                snapshot: "AB".repeat(32),
            },
            ..target()
        },
        Target {
            presentation: Presentation::Git {
                snapshot: "ac".repeat(32),
            },
            ..target()
        },
    ] {
        assert_eq!(
            owner.run(&mut store, agent(FIRST), on(&wrong, request.clone())),
            Err(Failure::Invalid)
        );
    }
    let mut malformed = selection(b"src/a", 2);
    let Anchor::GitV1(ref mut git_anchor) = malformed else {
        panic!()
    };
    git_anchor.after = None;
    assert_eq!(
        owner.run(
            &mut store,
            agent(FIRST),
            on(&git(), anchored(None, "bad", malformed))
        ),
        Err(Failure::Invalid)
    );
    assert_eq!(
        owner.run(
            &mut store,
            agent(FIRST),
            on(&git(), Request::List { before: None })
        ),
        Ok(Reply::Drafts {
            items: vec![],
            before: None
        })
    );
}

#[test]
fn an_anchor_is_private_and_rolls_back_and_disappears_with_its_workspace() {
    let home = tempdir().unwrap();
    let path = home.path().join("db");
    let owner = Owner::default();
    let mut store = Store::open(&path, owner.clone()).unwrap();
    let add = on(&git(), anchored(None, "k", selection(b"secret", 2)));
    let count = || {
        Connection::open(&path)
            .unwrap()
            .query_row("SELECT count(*) FROM anchors", [], |row| {
                row.get::<_, i64>(0)
            })
            .unwrap()
    };
    owner.change(2, None);
    assert_eq!(
        owner.run(&mut store, agent(FIRST), add.clone()),
        Err(Failure::Denied)
    );
    assert_eq!(count(), 0);
    let a = draft(owner.run(&mut store, agent(FIRST), add));
    assert_eq!(count(), 1);
    let get = on(&git(), read(&a.message, None));
    assert_eq!(
        owner.run(&mut store, agent(SECOND), get.clone()),
        Err(Failure::Missing)
    );
    owner.change(2, None);
    assert_eq!(
        owner.run(&mut store, agent(FIRST), get.clone()),
        Err(Failure::Denied)
    );
    Connection::open(&path)
        .unwrap()
        .execute("UPDATE anchors SET payload = '{}'", [])
        .unwrap();
    assert_eq!(
        owner.run(&mut store, agent(FIRST), get),
        Err(Failure::Unavailable)
    );
    let forget = Operation::ForgetWorkspace {
        workspace: git().resource.workspace,
    };
    assert_eq!(
        owner.run(&mut store, Subject::Lifecycle, forget),
        Ok(Reply::Forgotten)
    );
    assert_eq!(count(), 0);
}

#[test]
fn older_rows_replay_only_the_same_selection_without_inventing_a_uniqueness_proof() {
    let home = tempdir().unwrap();
    let path = home.path().join("db");
    let owner = Owner::default();
    let mut store = Store::open(&path, owner.clone()).unwrap();
    let add = on(&git(), anchored(None, "k", selection(b"a", 1)));
    let saved = draft(owner.run(&mut store, agent(FIRST), add.clone()));
    drop(store);
    Connection::open(&path)
        .unwrap()
        .execute(
            "UPDATE anchors SET payload = json_remove(payload,'$.GitV1.excerpt.unique_at_capture')",
            [],
        )
        .unwrap();
    let mut store = Store::open(&path, owner.clone()).unwrap();
    let legacy = draft(owner.run(&mut store, agent(FIRST), add));
    assert_eq!(legacy.message, saved.message);
    let Some(Anchor::GitV1(anchor)) = legacy.anchor else {
        panic!()
    };
    assert_eq!(
        anchor.excerpt.locate(Some("before\r\nselected\r\nafter")),
        Location::Ambiguous
    );
    let wrong = on(&git(), anchored(None, "k", selection(b"b", 1)));
    assert_eq!(
        owner.run(&mut store, agent(FIRST), wrong),
        Err(Failure::Conflict)
    );
}

#[test]
fn rejects_impossible_context_or_substituted_source_when_reading_a_stored_anchor() {
    let home = tempdir().unwrap();
    let path = home.path().join("db");
    let owner = Owner::default();
    let mut store = Store::open(&path, owner.clone()).unwrap();
    let original = selection(b"file", 2);
    let add = on(&git(), anchored(None, "k", original.clone()));
    let saved = draft(owner.run(&mut store, agent(FIRST), add));
    let db = Connection::open(&path).unwrap();
    let get = on(&git(), read(&saved.message, None));
    for corrupt in 0..6 {
        let mut damaged = original.clone();
        let Anchor::GitV1(ref mut anchor) = damaged else {
            unreachable!()
        };
        match corrupt {
            0 => {
                anchor.excerpt.start = 0;
                anchor.excerpt.end = anchor.excerpt.quote.encode_utf16().count() as u32;
            }
            1 => anchor.comparison[0] ^= 1,
            2 => anchor.source = Comparison::Staged { head: None },
            3 => anchor.excerpt.prefix = "no break".into(),
            4 => anchor.lines = 3..4,
            _ => {
                anchor
                    .before
                    .as_mut()
                    .unwrap()
                    .context
                    .as_mut()
                    .unwrap()
                    .first_line = u32::MAX
            }
        }
        db.execute(
            "UPDATE anchors SET payload = ?1",
            [serde_json::to_string(&damaged).unwrap()],
        )
        .unwrap();
        assert_eq!(
            owner.run(&mut store, agent(FIRST), get.clone()),
            Err(Failure::Unavailable)
        );
    }
    db.execute(
        "UPDATE anchors SET payload = ?1",
        [serde_json::to_string(&original).unwrap()],
    )
    .unwrap();
    assert_eq!(draft(owner.run(&mut store, agent(FIRST), get)), saved);
}

#[test]
fn a_v1_thread_stays_unanchored_when_another_thread_adds_the_first_comparison() {
    let home = tempdir().unwrap();
    let path = home.path().join("db");
    let t = git();
    let db = Connection::open(&path).unwrap();
    db.execute_batch(include_str!("../../src/infrastructure/schema.sql"))
        .unwrap();
    db.execute("INSERT INTO profile VALUES(1,?1)", [FIRST])
        .unwrap();
    db.execute(
        "INSERT INTO reviews VALUES('r','workspace',?1)",
        [serde_json::to_string(&t.resource.source).unwrap()],
    )
    .unwrap();
    db.execute(
        "INSERT INTO rounds VALUES('r',1,?1)",
        [serde_json::to_string(&t.presentation).unwrap()],
    )
    .unwrap();
    db.execute(
        "INSERT INTO messages VALUES('m','r',1,'old',?1)",
        [format!("user:{FIRST}")],
    )
    .unwrap();
    db.execute("INSERT INTO revisions VALUES('m',1,'legacy','k',1)", [])
        .unwrap();
    drop(db);
    let owner = Owner::default();
    let mut store = Store::open(&path, owner.clone()).unwrap();
    let old = draft(owner.run(
        &mut store,
        Subject::User,
        on(&t, create(None, "k", "legacy")),
    ));
    assert_eq!(old.anchor, None);
    let request = anchored(Some("r"), "new", selection(b"p", 8));
    let added = draft(owner.run(&mut store, Subject::User, on(&t, request)));
    assert!(added.anchor.is_some());
    drop(store);
    let mut store = Store::open(&path, owner.clone()).unwrap();
    assert_eq!(
        draft(owner.run(&mut store, Subject::User, on(&t, read(&old.message, None)))),
        old
    );
    assert_eq!(
        draft(owner.run(
            &mut store,
            Subject::User,
            on(&t, read(&added.message, None))
        )),
        added
    );
}
