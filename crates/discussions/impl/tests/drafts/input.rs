use super::*;
use keepdeck_discussions_api::{
    InputAnswer, InputEdit, InputPlacement, InputRequest, InputSide, ReviewInput, ReviewRound,
    Revision, StorageReport, StorageRequest,
};

const A: &str = "4611dd0d-79ca-42aa-ad96-30158cf01daf";
const B: &str = "93cae070-8dd3-4087-97a9-8c55655268fa";
const C: &str = "41f2ca6f-b983-4ac7-a2ce-a1979f737c70";

pub(super) fn input(
    id: &str,
    body: &str,
    file: &str,
    side: InputSide,
    round: &ReviewRound,
) -> ReviewInput {
    ReviewInput {
        id: id.into(),
        body: body.into(),
        path: file.into(),
        quote: format!("line in {file}"),
        snapshot: "a".repeat(64),
        round: Some(round.clone()),
        placement: InputPlacement::Line {
            file: file.into(),
            side,
            first: 3,
            end: 5,
            origin: 4,
        },
        edit: None,
    }
}

fn private(target: &Target, action: InputRequest) -> Operation {
    let mut target = target.clone();
    target.presentation = Presentation::Unavailable;
    on(&target, Request::Input(action))
}

pub(super) fn list(
    owner: &Owner,
    store: &mut Store<Owner>,
    target: &Target,
) -> (String, Vec<ReviewInput>) {
    let Reply::Input(InputAnswer::PrivateInputs { revision, items }) = owner
        .run(
            store,
            Subject::User,
            private(target, InputRequest::PrivateInputs),
        )
        .unwrap()
    else {
        panic!("private input list");
    };
    (revision, items)
}

pub(super) fn remember(target: &Target, revision: &str, input: &ReviewInput) -> Operation {
    private(
        target,
        InputRequest::RememberInput {
            revision: revision.into(),
            input: Box::new(input.clone()),
        },
    )
}

pub(super) fn write(owner: &Owner, store: &mut Store<Owner>, op: Operation) -> String {
    let Reply::Input(InputAnswer::InputChanged { revision }) =
        owner.run(store, Subject::User, op).unwrap()
    else {
        panic!("private input receipt");
    };
    revision
}

fn report(owner: &Owner, store: &mut Store<Owner>) -> StorageReport {
    let Reply::Storage(report) = owner
        .run(
            store,
            Subject::User,
            Operation::Storage(StorageRequest::Read),
        )
        .unwrap()
    else {
        panic!("storage usage");
    };
    report
}

fn used(owner: &Owner, store: &mut Store<Owner>) -> u64 {
    report(owner, store).profile.used
}

/// The listed workspaces, which together must hold each stored byte once.
fn listed(owner: &Owner, store: &mut Store<Owner>) -> Vec<String> {
    let report = report(owner, store);
    let total: u64 = report.workspaces.iter().map(|row| row.budget.used).sum();
    assert_eq!(total, report.profile.used);
    let mut names: Vec<_> = report
        .workspaces
        .into_iter()
        .map(|row| row.workspace)
        .collect();
    names.sort();
    names
}

#[test]
fn private_input_survives_reopen_and_never_implicitly_publishes_the_saved_revision() {
    let temp = tempdir().unwrap();
    let path = temp.path().join("review.sqlite");
    let owner = Owner::default();
    let mut store = Store::open(&path, owner.clone()).unwrap();
    let mut target = target();
    target.presentation = Presentation::Git {
        snapshot: "a".repeat(64),
    };
    let Reply::Draft(saved) = owner
        .run(
            &mut store,
            Subject::User,
            on(&target, create(None, "saved-A", "A0")),
        )
        .unwrap()
    else {
        panic!("saved draft");
    };
    let baseline = used(&owner, &mut store);
    let round = ReviewRound {
        review_uid: saved.message.review_uid.clone(),
        number: saved.round,
    };
    let mut a = input(A, "A1", "a.txt", InputSide::Before, &round);
    a.edit = Some(InputEdit {
        message: saved.message.clone(),
        version: saved.version,
    });
    let b = input(B, "B1", "b.txt", InputSide::After, &round);
    let mut c = input(C, "a reply", "a.txt", InputSide::Before, &round);
    c.placement = InputPlacement::Reply {
        thread_id: saved.thread_id.clone(),
    };
    let (fresh, _) = list(&owner, &mut store, &target);
    let first = write(&owner, &mut store, remember(&target, &fresh, &a));
    let second = write(&owner, &mut store, remember(&target, &first, &b));
    let last = write(&owner, &mut store, remember(&target, &second, &c));
    assert!(used(&owner, &mut store) > baseline);
    drop(store);

    let mut store = Store::open(&path, owner.clone()).unwrap();
    target.resource.instance = "instance-after-reopen".into();
    let (revision, restored) = list(&owner, &mut store, &target);
    assert_ne!(last, revision);
    assert_eq!(restored, [a.clone(), b.clone(), c.clone()]);
    assert_eq!(
        owner.run(&mut store, Subject::User, remember(&target, &last, &b)),
        Err(Failure::Conflict)
    );
    assert_eq!(
        owner.run(
            &mut store,
            agent(FIRST),
            private(&target, InputRequest::PrivateInputs)
        ),
        Err(Failure::Denied)
    );
    let mut other = target.clone();
    other.resource.workspace = "other".into();
    assert!(list(&owner, &mut store, &other).1.is_empty());
    other.resource.workspace = target.resource.workspace.clone();
    other.resource.source = Source::Git {
        repository: "repo".into(),
        worktree: "other-checkout".into(),
    };
    assert!(list(&owner, &mut store, &other).1.is_empty());
    owner.change(2, None);
    assert_eq!(
        owner.run(
            &mut store,
            Subject::User,
            private(&target, InputRequest::PrivateInputs)
        ),
        Err(Failure::Denied)
    );

    let publish = |version| {
        on(
            &target,
            Request::Publish {
                review_uid: round.review_uid.clone(),
                round: round.number,
                selected: vec![Revision {
                    message_id: saved.message.message_id.clone(),
                    version,
                }],
                recipients: Vec::new(),
                key: "chosen".into(),
                message: None,
            },
        )
    };
    assert!(matches!(
        owner.run(&mut store, Subject::User, on(&target, Request::List { before: None })),
        Ok(Reply::Drafts { items, .. }) if items == [saved.clone()]
    ));
    assert_eq!(
        owner.run(&mut store, Subject::User, publish(1)),
        Err(Failure::Conflict)
    );
    let unchanged = draft(owner.run(
        &mut store,
        Subject::User,
        on(&target, create(Some(&round.review_uid), "second", "B0")),
    ));
    let batch = super::publication::publish(&round.review_uid, "editing-batch", &[&unchanged, &saved]);
    assert_eq!(
        owner.run(&mut store, Subject::User, on(&target, batch)),
        Err(Failure::Conflict)
    );
    assert!(
        matches!(owner.run(&mut store, agent(FIRST), on(&target, Request::List { before: None })),
        Ok(Reply::Drafts { items, .. }) if items.is_empty())
    );
    assert!(
        matches!(owner.run(&mut store, Subject::User, on(&target, Request::Reviews { before: None })),
        Ok(Reply::Reviews { items, .. }) if items.is_empty())
    );

    // Discard wins even when an already issued write runs after it.
    let discard = |id: &str, revision: &str| {
        private(
            &target,
            InputRequest::DiscardInput {
                id: id.into(),
                revision: revision.into(),
            },
        )
    };
    let late = remember(&target, &revision, &b);
    let after_discard = write(&owner, &mut store, discard(B, &revision));
    assert_eq!(
        owner.run(&mut store, Subject::User, late),
        Err(Failure::Conflict)
    );
    assert_eq!(list(&owner, &mut store, &target).1, [a.clone(), c.clone()]);

    // Clearing the editor writes the empty value and releases the previous text.
    c.body.clear();
    let cleared = write(&owner, &mut store, remember(&target, &after_discard, &c));
    assert_eq!(list(&owner, &mut store, &target).1, [a.clone(), c.clone()]);
    let after_reply = write(&owner, &mut store, discard(C, &cleared));

    let save_a = on(
        &target,
        Request::Edit {
            message: saved.message.clone(),
            expected_version: saved.version,
            key: format!("branch-input/{A}"),
            body: a.body.clone(),
        },
    );
    let Reply::Draft(saved_a) = owner
        .run(&mut store, Subject::User, save_a.clone())
        .unwrap()
    else {
        panic!("explicit save");
    };
    assert_eq!((saved_a.version, saved_a.body.as_str()), (2, "A1"));
    let (after_save, items) = list(&owner, &mut store, &target);
    assert!(items.is_empty());
    assert_eq!(
        owner.run(
            &mut store,
            Subject::User,
            remember(&target, &after_reply, &a)
        ),
        Err(Failure::Conflict)
    );
    assert_eq!(
        owner.run(
            &mut store,
            Subject::User,
            remember(&target, &after_save, &a)
        ),
        Err(Failure::Conflict)
    );
    assert_eq!(
        owner.run(&mut store, Subject::User, save_a),
        Ok(Reply::Draft(saved_a))
    );
    assert!(
        matches!(owner.run(&mut store, Subject::User, on(&target, Request::Reviews { before: None })),
        Ok(Reply::Reviews { items, .. }) if items.is_empty())
    );
    assert_eq!(
        owner.run(&mut store, Subject::User, publish(1)),
        Err(Failure::Conflict)
    );
    assert!(matches!(
        owner.run(&mut store, Subject::User, publish(2)),
        Ok(Reply::Publication { .. })
    ));
    assert_eq!(
        owner.run(
            &mut store,
            Subject::User,
            on(
                &target,
                Request::DiscardDraft {
                    message: saved.message,
                    expected_version: 2,
                }
            )
        ),
        Err(Failure::Conflict)
    );
}

#[test]
fn discarding_the_last_saved_draft_keeps_independent_input_saveable() {
    let temp = tempdir().unwrap();
    let owner = Owner::default();
    let mut store = Store::open(&temp.path().join("db"), owner.clone()).unwrap();
    let mut target = target();
    target.presentation = Presentation::Git {
        snapshot: "a".repeat(64),
    };
    let save = on(&target, create(None, "save", "original"));
    let saved = draft(owner.run(&mut store, Subject::User, save.clone()));
    let edit = on(
        &target,
        edit(&saved.message, saved.version, "edit", "new revision"),
    );
    let saved = draft(owner.run(&mut store, Subject::User, edit.clone()));
    let round = ReviewRound {
        review_uid: saved.message.review_uid.clone(),
        number: saved.round,
    };
    let independent = input(B, "independent", "b.txt", InputSide::After, &round);
    let mut editing = input(A, "an edit", "a.txt", InputSide::Before, &round);
    editing.edit = Some(InputEdit {
        message: saved.message.clone(),
        version: saved.version,
    });
    let (fresh, _) = list(&owner, &mut store, &target);
    let revision = write(&owner, &mut store, remember(&target, &fresh, &independent));
    let revision = write(&owner, &mut store, remember(&target, &revision, &editing));
    let remove = |expected_version| {
        on(
            &target,
            Request::DiscardDraft {
                message: saved.message.clone(),
                expected_version,
            },
        )
    };
    assert_eq!(
        owner.run(&mut store, Subject::User, remove(saved.version)),
        Err(Failure::Conflict)
    );
    let revision = write(
        &owner,
        &mut store,
        private(
            &target,
            InputRequest::DiscardInput {
                id: A.into(),
                revision,
            },
        ),
    );
    assert_eq!(
        owner.run(&mut store, Subject::User, remove(1)),
        Err(Failure::Conflict)
    );
    assert_eq!(
        owner.run(&mut store, Subject::User, remove(saved.version)),
        Ok(Reply::DraftDiscarded)
    );
    assert_eq!(
        owner.run(&mut store, Subject::User, save),
        Err(Failure::Missing)
    );
    assert_eq!(
        owner.run(&mut store, Subject::User, edit),
        Err(Failure::Missing)
    );
    assert_eq!(
        owner.run(
            &mut store,
            Subject::User,
            remember(&target, &revision, &editing)
        ),
        Err(Failure::Conflict)
    );
    assert_eq!(
        list(&owner, &mut store, &target).1,
        std::slice::from_ref(&independent)
    );
    let request = Request::Create {
        review: Some(round),
        anchor: None,
        key: format!("branch-input/{B}"),
        body: independent.body,
    };
    assert_eq!(
        draft(owner.run(&mut store, Subject::User, on(&target, request))).body,
        "independent"
    );
    assert!(list(&owner, &mut store, &target).1.is_empty());
}

#[test]
fn private_input_is_scoped_to_the_profile_and_releases_quota() {
    let temp = tempdir().unwrap();
    let path = temp.path().join("review.sqlite");
    let owner = Owner::default();
    let mut store = Store::open(&path, owner.clone()).unwrap();
    let mut target = target();
    target.presentation = Presentation::Git {
        snapshot: "a".repeat(64),
    };
    let mut elsewhere = target.clone();
    elsewhere.resource.workspace = "other".into();
    let round = ReviewRound {
        review_uid: FIRST.into(),
        number: 1,
    };
    let a = input(A, "unpublished", "a.txt", InputSide::Before, &round);
    let (initial, _) = list(&owner, &mut store, &target);
    let kept = write(&owner, &mut store, remember(&target, &initial, &a));
    let charge = used(&owner, &mut store);
    let mut oversized = a.clone();
    oversized.body = "é".repeat(32 * 1024 + 1);
    assert_eq!(
        owner.run(
            &mut store,
            Subject::User,
            remember(&target, &kept, &oversized)
        ),
        Err(Failure::QuotaExceeded)
    );
    assert_eq!(used(&owner, &mut store), charge);
    let (initial, _) = list(&owner, &mut store, &elsewhere);
    write(&owner, &mut store, remember(&elsewhere, &initial, &a));
    let mut both = [
        target.resource.workspace.clone(),
        elsewhere.resource.workspace.clone(),
    ];
    both.sort();
    assert_eq!(listed(&owner, &mut store), both);
    drop(store);

    let db = Connection::open(&path).unwrap();
    let original: String = db
        .query_row("SELECT uuid FROM profile", [], |row| row.get(0))
        .unwrap();
    db.execute("UPDATE profile SET uuid=?1", [SECOND]).unwrap();
    let mut other = Store::open(&path, owner.clone()).unwrap();
    assert!(list(&owner, &mut other, &target).1.is_empty());
    drop(other);
    db.execute("UPDATE profile SET uuid=?1", [original])
        .unwrap();
    drop(db);

    let mut store = Store::open(&path, owner.clone()).unwrap();
    assert_eq!(list(&owner, &mut store, &target).1[0].body, "unpublished");
    assert_eq!(listed(&owner, &mut store), both);
    let (revision, _) = list(&owner, &mut store, &elsewhere);
    let discard = InputRequest::DiscardInput {
        id: A.into(),
        revision,
    };
    write(&owner, &mut store, private(&elsewhere, discard));
    let only = [target.resource.workspace.clone()];
    assert_eq!(listed(&owner, &mut store), only);
    let save = create(None, &format!("branch-input/{A}"), "unpublished");
    draft(owner.run(&mut store, Subject::User, on(&target, save)));
    assert!(list(&owner, &mut store, &target).1.is_empty());
    assert_eq!(listed(&owner, &mut store), only);
    let forget = Operation::ForgetWorkspace {
        workspace: target.resource.workspace.clone(),
    };
    assert_eq!(
        owner.run(&mut store, Subject::Lifecycle, forget),
        Ok(Reply::Forgotten)
    );
    assert_eq!(used(&owner, &mut store), 0);
    assert!(list(&owner, &mut store, &target).1.is_empty());
}
