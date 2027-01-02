use super::*;
use keepdeck_discussions_api::{
    InputAnswer, InputRequest, ReviewRound, Revision as Selected, ThreadAction,
};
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
        project: test_project_id(),
        instance: "ws-a#1".into(),
        assigned_at: 1,
        team: None, folder_id: Some("root".into()), linked: None,
    };
    let git = GitOperations::start(
        |_| None,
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
async fn a_clean_checkout_can_revoke_but_cannot_grant_review_access() {
    use serde_json::json;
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
    let scope = || git.review_access(owner.clone(), key.clone());
    let file = opened(&repo);
    let mut work = target();
    work.resource.source = file.source().clone();
    work.presentation = file.presentation();
    let seed = |scope, request| {
        let caller = Caller::User {
            page: host.page(),
            scope: Some(Box::new(scope)),
        };
        let approved = host
            .db
            .approve(caller, work.clone(), request, deadline())
            .unwrap();
        host.run(approved).unwrap()
    };
    let Reply::Draft(note) = seed(scope().await.unwrap(), create()) else {
        panic!()
    };
    let current = ReviewRound {
        review_uid: note.message.review_uid.clone(),
        number: 1,
    };
    seed(
        scope().await.unwrap(),
        Request::Publish {
            review_uid: current.review_uid.clone(),
            round: 1,
            key: "public".into(),
            message: None,
            selected: vec![Selected {
                message_id: note.message.message_id,
                version: note.version,
            }],
            recipients: vec![],
        },
    );
    let Reply::Assignment(assigned) = seed(
        scope().await.unwrap(),
        Request::Assign {
            current: current.clone(),
            expected_epoch: None,
            assignment_uuid: Some(FIRST.into()),
        },
    ) else {
        panic!()
    };

    fs::write(repo.join("a"), "before\n").unwrap();
    let ask = |scope, action: serde_json::Value| {
        let query =
            serde_json::from_value(json!({"selection": null, "snapshot": null, "action": action}))
                .unwrap();
        review::run(&host.db, scope, host.page(), query, deadline())
            .map(|answer| serde_json::to_value(answer).unwrap())
    };
    let catalog = ask(scope().await.unwrap(), json!({"kind":"reviews"})).unwrap();
    assert!(catalog.get("snapshot").is_none());
    assert_eq!(catalog["result"]["items"][0]["current"], json!(current));
    let detail = ask(
        scope().await.unwrap(),
        json!({
            "kind":"review","reviewUid": current.review_uid,"page":{"kind":"rounds","after":0}
        }),
    )
    .unwrap();
    assert_eq!(detail["result"]["assignment"], json!(assigned));
    let change = |uuid: Option<&str>| {
        json!({"kind":"assign","current":current,
        "expectedEpoch":assigned.epoch, "assignmentUuid":uuid})
    };
    assert_eq!(
        ask(scope().await.unwrap(), change(Some(FIRST))),
        Err(Failure::Denied)
    );
    assert_eq!(
        ask(scope().await.unwrap(), json!({"kind":"list"})),
        Err(Failure::Denied)
    );
    let recover = |scope| {
        input::run(
            &host.db,
            scope,
            host.page(),
            InputRequest::PrivateInputs,
            deadline(),
        )
    };
    assert!(matches!(
        recover(scope().await.unwrap()),
        Ok(InputAnswer::PrivateInputs { items, .. }) if items.is_empty()
    ));
    let result = ask(scope().await.unwrap(), change(None)).unwrap();
    assert_eq!(result["result"]["kind"], "assignment");
    assert!(result["result"]["assignment"]["assignmentUuid"].is_null());
    assert_eq!(
        ask(scope().await.unwrap(), change(None)),
        Err(Failure::Conflict)
    );
    let stale = scope().await.unwrap();
    let stale_input = scope().await.unwrap();
    git.revoke(owner.clone());
    assert_eq!(ask(stale, change(None)), Err(Failure::Denied));
    assert_eq!(recover(stale_input), Err(Failure::Denied));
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
            .execute_git(ticket, checkout, selection, None, |answer| out = Some(answer))?;
        out.unwrap()
    };
    let uid = draft["message"]["reviewUid"].as_str().unwrap().to_owned();
    let publish = |recipients| Request::Publish {
        review_uid: uid.clone(),
        round: 1,
        key: "publish".into(),
        message: None,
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
    // The project stays open while the recipient moves to a different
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
                .projects
                .get_mut(&test_project_id())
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
        .execute_git(held, checkout, selection, None, |answer| result = Some(answer));
    assert_eq!(refused.and_then(|_| result.unwrap()), Err(Failure::Denied));
    run(Some(scope().await.unwrap()), notify()).unwrap();

    let send = |key: &str| Request::Notify {
        current: ReviewRound {
            review_uid: uid.clone(),
            number: 1,
        },
        thread_id: None,
        recipients: vec![Author::Agent {
            assignment_uuid: FIRST.into(),
        }],
        key: key.into(),
        message: Some("Please look at this review.".into()),
    };
    let approve_notice = |scope: ReviewAccess, request| {
        let checkout = scope.checkout().unwrap();
        let work = review::stored_target(&scope, &checkout)?;
        let ticket = host.db.approve(
            Caller::User {
                page: host.page(),
                scope: Some(Box::new(scope)),
            },
            work,
            request,
            deadline(),
        )?;
        Ok::<_, Failure>((checkout, ticket))
    };
    let execute_notice = |(checkout, (ticket, _held))| {
        let mut answer = None;
        host.db
            .execute_stored(ticket, checkout, None, |reply| answer = Some(reply))?;
        answer.unwrap()
    };
    let notice = execute_notice(approve_notice(scope().await.unwrap(), send("notice")).unwrap());
    let Ok(Reply::Notification { id }) = &notice else {
        panic!()
    };
    let report = || Request::NotificationDeliveries {
        notification_id: id.clone(),
    };
    let before = execute_notice(approve_notice(scope().await.unwrap(), report()).unwrap()).unwrap();
    let pending = approve_notice(scope().await.unwrap(), send("pending")).unwrap();
    move_team(dir.path());
    let run_notice = |scope, request| approve_notice(scope, request).and_then(execute_notice);
    assert_eq!(run_notice(scope().await.unwrap(), send("notice")), notice);
    assert_eq!(
        run_notice(scope().await.unwrap(), send("new")),
        Err(Failure::Denied)
    );
    assert_eq!(execute_notice(pending), Err(Failure::Denied));
    assert_eq!(run_notice(scope().await.unwrap(), report()), Ok(before));
    let retry = Request::RetryNotification {
        notification_id: id.clone(),
        recipient: Author::Agent {
            assignment_uuid: FIRST.into(),
        },
    };
    assert_eq!(
        run_notice(scope().await.unwrap(), retry),
        Err(Failure::Denied)
    );
    move_team(&repo);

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
            .execute_git(ticket, checkout, selection, None, |answer| out = Some(answer))?;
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
        confirmed: false,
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
            .execute_git(ticket, checkout, selection, None, |_| panic!("late delivery")),
        Err(Failure::Denied)
    );
    assert_eq!(run(Some(stale), ready), Err(Failure::Denied));
}

#[tokio::test]
async fn a_head_that_moves_during_a_save_is_refused_and_a_retry_keeps_one_draft() {
    use keepdeck_git_operations::domain::wire::{GitGraphRequest, GitRangeChoice};
    use serde_json::{from_value, json, to_value, Value};

    type Moves = Arc<Mutex<Option<(usize, Vec<&'static str>)>>>;
    fn git(repo: &Path, args: &[&str]) -> String {
        let output = Command::new("git")
            .current_dir(repo)
            .env("HOME", repo)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .args(["-c", "user.name=test", "-c", "user.email=test@example.com"])
            .args(args)
            .output()
            .unwrap();
        assert!(output.status.success(), "{args:?}");
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    }
    // Move HEAD at a chosen admission.
    struct Mover(PathBuf, Moves);
    impl crate::forgotten::Forgetting for Mover {
        fn forgotten(&self, _: &Source) -> bool {
            let mut next = self.1.lock().unwrap();
            if let Some((left, _)) = next.as_mut() {
                *left -= 1;
            }
            if let Some((_, args)) = next.take_if(|(left, _)| *left == 0) {
                git(&self.0, &args);
            }
            false
        }
    }

    let dir = tempfile::tempdir().unwrap();
    let repo = working_repo(dir.path());
    let left = git(&repo, &["rev-parse", "HEAD"]);
    git(&repo, &["commit", "-qam", "next"]);
    git(&repo, &["branch", "other"]);
    let right = git(&repo, &["rev-parse", "HEAD"]);
    let branch = git(&repo, &["rev-parse", "--abbrev-ref", "HEAD"]);
    let moves = Moves::default();
    let gate = Gate::new(Mover(repo.clone(), moves.clone()));
    let host = Host::with_root(dir.path(), FIRST, gate, 7, repo.to_str().unwrap());
    let (operations, owner, key) = select(&host, dir.path()).await;
    let snapshot = operations.snapshot(owner.clone(), key.clone());
    let graph = snapshot.await.unwrap().repository.unwrap().graph_version;
    let list_files = async |choice: &Value, attempt| {
        let request = GitGraphRequest {
            version: graph.clone(),
            attempt,
            next: None,
        };
        let choice: GitRangeChoice = from_value(choice.clone()).unwrap();
        let page = operations.range(owner.clone(), key.clone(), request, choice);
        assert_eq!(page.await.unwrap().changes.len(), 1);
    };
    let ask = async |choice: &Value, snapshot: Option<&str>, action: Value| {
        let scope = operations.review_access(owner.clone(), key.clone()).await;
        let selection = json!({"kind": "range", "graph": graph, "choice": choice, "index": 0});
        let query = json!({"selection": selection, "snapshot": snapshot, "action": action});
        let query = from_value(query).unwrap();
        review::run(&host.db, scope.unwrap(), host.page(), query, deadline())
            .map(|answer| to_value(answer).unwrap())
    };
    let list = || json!({"kind": "list"});
    let create = |key: String| {
        json!({
            "kind": "create", "side": "after", "first": 0, "end": 1, "body": "note", "key": key,
        })
    };

    let by_branch = json!({
        "kind": "branch", "left": left, "right": right, "base": {"kind": "commit", "oid": left},
    });
    let direct = json!({"kind": "direct", "left": left, "right": right});
    let switch = || vec!["switch", "-q", "other"];
    let detach = || vec!["switch", "-q", "--detach"];
    let advance = || vec!["commit", "--allow-empty", "-qm", "more"];
    // Admission asks once, and each gate of the store twice around its check:
    // the fourth is before the commit, the sixth before the answer.
    let rows = [
        (&by_branch, &by_branch, vec![(4, switch()), (6, switch())]),
        // HEAD stays what the page saw, though both commits are in reach.
        (
            &direct,
            &direct,
            vec![(4, switch()), (4, detach()), (4, advance()), (6, switch())],
        ),
        // Opened in full, because the page has listed something else since.
        (&direct, &by_branch, vec![(4, switch())]),
    ];
    for (row, (choice, listed, cases)) in rows.into_iter().enumerate() {
        list_files(listed, row as u64 + 1).await;
        let drafts = async || {
            let all = ask(choice, None, list()).await.unwrap();
            all["result"]["items"].as_array().unwrap().len()
        };
        let back = || {
            git(&repo, &["switch", "-q", &branch]);
            git(&repo, &["reset", "-q", "--hard", &right]);
        };
        let shown = ask(choice, None, list()).await.unwrap();
        let shown = shown["snapshot"].as_str();

        let before = drafts().await;
        git(&repo, &switch());
        let early = ask(choice, shown, create(format!("{row}-early"))).await;
        back();
        assert_eq!(early.unwrap_err(), Failure::Conflict, "{choice}");
        assert_eq!(drafts().await, before);

        for (case, (admission, args)) in cases.into_iter().enumerate() {
            let before = drafts().await;
            let request = create(format!("{row}-{case}"));
            *moves.lock().unwrap() = Some((admission, args.clone()));
            let refused = ask(choice, shown, request.clone()).await;
            assert!(moves.lock().unwrap().is_none());
            back();
            let saved = usize::from(admission == 6);
            assert_eq!(refused.unwrap_err(), Failure::Denied, "{choice} {args:?}");
            assert_eq!(drafts().await, before + saved);
            let draft = ask(choice, shown, request).await.unwrap();
            assert_eq!(draft["result"]["draft"]["anchor"]["quote"], "after\n");
            assert_eq!(drafts().await, before + 1);
        }
    }
}
