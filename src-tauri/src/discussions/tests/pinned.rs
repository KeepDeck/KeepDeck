use super::*;
use keepdeck_discussions_api::{ReviewRound, Revision as Selected, ThreadAction};
use keepdeck_git_operations::{
    domain::{wire::GitTarget, Roots},
    infrastructure::GitOperations,
};

#[tokio::test]
async fn only_the_pinned_user_can_present_changed_work_and_mark_it_ready() {
    let dir = tempfile::tempdir().unwrap();
    let repo = working_repo(dir.path());
    let host = Host::with_root(
        dir.path(),
        FIRST,
        Forget::default().gate(),
        7,
        repo.to_str().unwrap(),
    );
    let roots = Roots {
        version: 1,
        live: host.lifecycle.borrow().value.live_roots().clone(),
    };
    let selected = GitTarget {
        workspace: ws(),
        instance: "ws-a#1".into(),
        assigned_at: 1,
        team: None,
    };
    let git = GitOperations::start(
        |_, _, _| unreachable!(),
        dir.path().join("operations"),
        |_, _, _, act| act(),
        move || roots.clone(),
        |_, _| None,
    );
    let owner = git.bind().unwrap();
    let key = git
        .discover(owner.clone(), selected, 1)
        .await
        .unwrap()
        .scope;
    let query = |value| serde_json::from_value::<review::Query>(value).unwrap();
    let (_, selection) = working(&repo);
    let Selection::Local(local) = selection else {
        panic!()
    };
    let selected = serde_json::json!({"kind":"local","view":local.view,"version":local.version,"attempt":1,"index":0});
    let scope = || git.review_access(owner.clone(), key.clone());
    let ask = |scope, value| review::run(&host.db, scope, host.page(), query(value), deadline());
    let start = ask(
        scope().await.unwrap(),
        serde_json::json!({"selection":selected,"action":{"kind":"list"}}),
    )
    .unwrap();
    let draft=ask(scope().await.unwrap(),serde_json::json!({"selection":selected,"snapshot":start.snapshot,"action":{"kind":"create","side":"after","first":0,"end":1,"body":"**Test**","key":"note"}})).unwrap();
    let output = serde_json::to_value(draft).unwrap();
    let draft = &output["result"]["draft"];
    assert_eq!(draft["anchor"]["quote"], "after\n");
    assert_eq!(draft["anchor"]["path"], "a");
    let run = |scope: Option<ReviewAccess>, req: Request| {
        let file = opened(&repo);
        let mut work = target();
        work.resource.source = file.source().clone();
        work.presentation = file.presentation();
        let (ticket, _held) = host.db.approve(
            Caller::User {
                page: host.page(),
                scope: scope.map(Box::new),
            },
            work,
            req,
            deadline(),
        )?;
        let (checkout, selection) = working(&repo);
        let mut out = None;
        host.db
            .execute_git(ticket, checkout, selection, |answer| out = Some(answer))?;
        out.unwrap()
    };
    let uid = draft["message"]["reviewUid"].as_str().unwrap().to_owned();
    run(
        Some(scope().await.unwrap()),
        Request::Publish {
            review_uid: uid.clone(),
            round: 1,
            key: "publish".into(),
            selected: vec![Selected {
                message_id: draft["message"]["messageId"].as_str().unwrap().into(),
                version: 1,
            }],
            recipients: vec![],
        },
    )
    .unwrap();
    fs::write(repo.join("a"), "next version\n").unwrap();
    let present = Request::Present {
        current: ReviewRound {
            review_uid: uid.clone(),
            number: 1,
        },
        key: "next".into(),
    };
    assert_eq!(run(None, present.clone()), Err(Failure::Denied));
    let Reply::Round(current) = run(Some(scope().await.unwrap()), present).unwrap() else {
        panic!()
    };
    assert_eq!(current.number, 2);
    let ready = Request::Transition {
        current,
        thread_id: draft["threadId"].as_str().unwrap().into(),
        expected_version: 0,
        action: ThreadAction::Ready,
        key: "ready".into(),
    };
    let stale = scope().await.unwrap();
    let valid = scope().await.unwrap();
    run(Some(valid), ready.clone()).unwrap();
    // The pinned Git selection must remain current even after admission.
    // A cached checkout alone cannot authorize a response.
    let approved = scope().await.unwrap();
    let checkout = approved.checkout().unwrap();
    let mut work = target();
    let file = opened(&repo);
    work.resource.source = file.source().clone();
    work.presentation = file.presentation();
    let (ticket, _held) = host
        .db
        .approve(
            Caller::User {
                page: host.page(),
                scope: Some(Box::new(approved)),
            },
            work,
            Request::List,
            deadline(),
        )
        .unwrap();
    let (_, selection) = working(&repo);
    git.revoke(owner);
    assert_eq!(
        host.db
            .execute_git(ticket, checkout, selection, |_| panic!("late delivery")),
        Err(Failure::Denied)
    );
    assert_eq!(run(Some(stale), ready), Err(Failure::Denied));
}
