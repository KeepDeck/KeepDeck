use super::*;
use keepdeck_discussions_api::{ReviewRound, Revision as Selected, ThreadAction};
use keepdeck_git_operations::{
    domain::{wire::GitTarget, Roots},
    infrastructure::GitOperations,
};

pub(super) async fn select(host: &Host, dir: &Path) -> (GitOperations, String, String) {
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
        dir.join("operations"),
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
    (git, owner, key)
}

#[tokio::test]
async fn the_last_notice_projection_needs_the_page_and_checkout_that_started_the_read() {
    let dir = tempfile::tempdir().unwrap();
    let repo = working_repo(dir.path());
    let host = Host::with_root(
        dir.path(),
        FIRST,
        Forget::default().gate(),
        7,
        repo.to_str().unwrap(),
    );
    let (git, owner, key) = select(&host, dir.path()).await;
    let page = host.page();
    let deliver = |page, due| {
        review::on_page(&git, &host.db, owner.clone(), key.clone(), page, due, |_, _| {
            Ok(bridge::Answer::Open(Vec::new()))
        })
    };
    assert!(matches!(deliver(page, deadline()).await, Ok(bridge::Answer::Open(_))));
    assert!(matches!(deliver(page, Instant::now()).await, Err(Failure::Denied)));
    // A worker has returned. Replace only the page before its result is projected.
    host.lifecycle.send_modify(|at| at.value.page += 1);
    assert!(matches!(deliver(page, deadline()).await, Err(Failure::Denied)));
    assert!(deliver(host.page(), deadline()).await.is_ok());
    git.revoke(owner.clone());
    assert!(matches!(deliver(host.page(), deadline()).await, Err(Failure::Denied)));
}

#[tokio::test]
async fn the_pinned_user_can_delegate_ready_and_present_only_to_the_live_checkout_assignment() {
    let dir = tempfile::tempdir().unwrap();
    let repo = working_repo(dir.path());
    let host = Host::with_root(
        dir.path(),
        FIRST,
        Forget::default().gate(),
        7,
        repo.to_str().unwrap(),
    );
    let (git, owner, key) = select(&host, dir.path()).await;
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
    let approve = |scope: Option<ReviewAccess>, req: Request| {
        let file = opened(&repo);
        let mut work = target();
        work.resource.source = file.source().clone();
        work.presentation = file.presentation();
        host.db.approve(
            Caller::User {
                page: host.page(),
                scope: scope.map(Box::new),
            },
            work,
            req,
            deadline(),
        )
    };
    let run = |scope: Option<ReviewAccess>, req: Request| {
        let (ticket, _held) = approve(scope, req)?;
        let (checkout, selection) = working(&repo);
        let mut out = None;
        host.db
            .execute_git(ticket, checkout, selection, |answer| out = Some(answer))?;
        out.unwrap()
    };
    let uid = draft["message"]["reviewUid"].as_str().unwrap().to_owned();
    let publish = |recipients| Request::Publish {
        review_uid: uid.clone(),
        round: 1,
        key: "publish".into(),
        selected: vec![Selected {
            message_id: draft["message"]["messageId"].as_str().unwrap().into(),
            version: 1,
        }],
        recipients,
    };
    let notify = || {
        publish(vec![Author::Agent {
            assignment_uuid: FIRST.into(),
        }])
    };
    let (held, _active) = approve(Some(scope().await.unwrap()), notify()).unwrap();
    // The workspace stays open while the recipient moves to a different
    // checkout. The UUID and team name stay the same throughout.
    let move_team = |cwd: &Path| {
        host.lifecycle.send_modify(|at| {
            let state = &mut at.value;
            let team = TeamId("team-r".into());
            let cwd = cwd.to_str().unwrap();
            state.world.teams.get_mut(&team).unwrap().at =
                keepdeck_lifecycle::domain::world::TeamAt::Attached {
                    cwd: Dir::new(cwd),
                    branch: None,
                };
            let mut facts = state.starts.facts.clone().unwrap();
            facts.seq += 1;
            facts.deck_rev = Revision(facts.deck_rev.0 + 1);
            let directory = facts
                .workspaces
                .get_mut(&ws())
                .unwrap()
                .teams
                .get_mut(&team)
                .unwrap();
            directory.cwd = cwd.into();
            directory.assigned_at = facts.deck_rev;
            let _effects = step(state, Event::StartFacts { facts }, update);
        })
    };
    move_team(dir.path());
    assert!(matches!(
        approve(Some(scope().await.unwrap()), notify()),
        Err(Failure::Denied)
    ));
    move_team(&repo);
    let (checkout, selection) = working(&repo);
    let mut result = None;
    let refused = host
        .db
        .execute_git(held, checkout, selection, |answer| result = Some(answer));
    assert_eq!(refused.and_then(|_| result.unwrap()), Err(Failure::Denied));
    run(Some(scope().await.unwrap()), notify()).unwrap();
    let assign = |uuid: &str| Request::Assign {
        current: ReviewRound {
            review_uid: uid.clone(),
            number: 1,
        },
        expected_epoch: None,
        assignment_uuid: Some(uuid.into()),
    };
    let run_agent = |session: &Host, req| {
        let file = opened(&repo);
        let mut work = target();
        work.resource.source = file.source().clone();
        work.presentation = file.presentation();
        let (ticket, _held) = session
            .db
            .agent(grant(), current(), work, req, deadline())?;
        let (checkout, selection) = working(&repo);
        let mut out = None;
        session
            .db
            .execute_git(ticket, checkout, selection, |answer| out = Some(answer))?;
        out.unwrap()
    };
    assert_eq!(run_agent(&host, assign(FIRST)), Err(Failure::Denied));
    assert_eq!(run(None, assign(FIRST)), Err(Failure::Denied));
    assert_eq!(
        run(Some(scope().await.unwrap()), assign(OTHER)),
        Err(Failure::Denied)
    );
    let Reply::Assignment(assigned) = run(Some(scope().await.unwrap()), assign(FIRST)).unwrap()
    else {
        panic!()
    };
    let agent_ready = Request::Transition {
        assignment_epoch: Some(assigned.epoch.clone()),
        current: ReviewRound {
            review_uid: uid.clone(),
            number: 1,
        },
        thread_id: draft["threadId"].as_str().unwrap().into(),
        expected_version: 0,
        action: ThreadAction::Ready,
        key: "agent-ready".into(),
    };
    let replaced = Host::with_root(
        dir.path(),
        OTHER,
        Forget::default().gate(),
        7,
        repo.to_str().unwrap(),
    );
    assert_eq!(
        run_agent(&replaced, agent_ready.clone()),
        Err(Failure::Denied)
    );
    run_agent(&host, agent_ready).unwrap();
    fs::write(repo.join("a"), "next version\n").unwrap();
    let present = |number, assignment_epoch| Request::Present {
        assignment_epoch,
        current: ReviewRound {
            review_uid: uid.clone(),
            number,
        },
        key: "next".into(),
    };
    assert_eq!(run(None, present(1, None)), Err(Failure::Denied));
    assert_eq!(run_agent(&host, present(1, None)), Err(Failure::Denied));
    let agent_present = present(1, Some(assigned.epoch));
    assert_eq!(
        run_agent(&replaced, agent_present.clone()),
        Err(Failure::Denied)
    );
    run_agent(&host, agent_present).unwrap();
    fs::write(repo.join("a"), "third version\n").unwrap();
    let Reply::Round(current) = run(Some(scope().await.unwrap()), present(2, None)).unwrap() else {
        panic!()
    };
    assert_eq!(current.number, 3);
    let ready = Request::Transition {
        assignment_epoch: None,
        current,
        thread_id: draft["threadId"].as_str().unwrap().into(),
        expected_version: 1,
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
            Request::List { before: None },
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
