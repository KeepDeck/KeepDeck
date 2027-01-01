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
            .execute_git(ticket, checkout, selection, |_| panic!("late delivery")),
        Err(Failure::Denied)
    );
    assert_eq!(run(Some(stale), ready), Err(Failure::Denied));
}

#[tokio::test]
async fn a_branch_switch_during_a_save_is_refused_and_a_retry_keeps_one_draft() {
    use keepdeck_git_operations::domain::wire::{GitGraphRequest, GitRangeChoice};
    use serde_json::{json, to_value};

    // Switch to another branch of the same commit at a chosen admission.
    struct Switch {
        repo: PathBuf,
        after: Arc<AtomicUsize>,
    }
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
    impl crate::forgotten::Forgetting for Switch {
        fn forgotten(&self, _: &Source) -> bool {
            let last = self
                .after
                .try_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1));
            if last == Ok(1) {
                git(&self.repo, &["switch", "-q", "other"]);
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
    let after = Arc::new(AtomicUsize::new(0));
    let gate = Gate::new(Switch {
        repo: repo.clone(),
        after: after.clone(),
    });
    let host = Host::with_root(dir.path(), FIRST, gate, 7, repo.to_str().unwrap());
    let (operations, owner, key) = select(&host, dir.path()).await;
    let snapshot = operations.snapshot(owner.clone(), key.clone());
    let graph = snapshot.await.unwrap().repository.unwrap().graph_version;
    let choice = json!({
        "kind": "branch", "left": left, "right": right, "base": {"kind": "commit", "oid": left},
    });
    // The page lists the files first, and the review opens them from there.
    let request = GitGraphRequest {
        version: graph.clone(),
        attempt: 1,
        next: None,
    };
    let listed: GitRangeChoice = serde_json::from_value(choice.clone()).unwrap();
    let page = operations.range(owner.clone(), key.clone(), request, listed);
    assert_eq!(page.await.unwrap().changes.len(), 1);

    let selection = json!({"kind": "range", "graph": graph, "choice": choice, "index": 0});
    let ask = async |snapshot: Option<&str>, action: serde_json::Value| {
        let scope = operations.review_access(owner.clone(), key.clone()).await;
        let query = json!({"selection": selection, "snapshot": snapshot, "action": action});
        let query = serde_json::from_value(query).unwrap();
        review::run(&host.db, scope.unwrap(), host.page(), query, deadline())
            .map(|answer| to_value(answer).unwrap())
    };
    let list = json!({"kind": "list"});
    let shown = ask(None, list.clone()).await.unwrap();
    let shown = shown["snapshot"].as_str();
    // The branch is part of what was listed, even at the same commit.
    git(&repo, &["switch", "-q", "other"]);
    let create = json!({
        "kind": "create", "side": "after", "first": 0, "end": 1, "body": "note", "key": "early",
    });
    let refused = ask(shown, create).await;
    assert_eq!(refused.unwrap_err(), Failure::Conflict);
    git(&repo, &["switch", "-q", "-"]);
    // Admission asks once, and each gate of the store twice around its check.
    for (admission, saved) in [(4, 0), (6, 1)] {
        let create = json!({
            "kind": "create", "side": "after", "first": 0, "end": 1,
            "body": "note", "key": format!("note-{admission}"),
        });
        let drafts = async || {
            let all = ask(None, list.clone()).await.unwrap();
            let items = all["result"]["items"].as_array().unwrap();
            let own = |item: &&serde_json::Value| item["body"] == "note";
            items.iter().filter(own).count()
        };
        let before = drafts().await;
        after.store(admission, Ordering::SeqCst);
        let refused = ask(shown, create.clone()).await;
        assert_eq!(refused.unwrap_err(), Failure::Denied);
        assert_eq!(after.load(Ordering::SeqCst), 0);
        git(&repo, &["switch", "-q", "-"]);
        assert_eq!(drafts().await, before + saved);
        let draft = ask(shown, create).await.unwrap();
        assert_eq!(draft["result"]["draft"]["anchor"]["quote"], "after\n");
        assert_eq!(drafts().await, before + 1);
    }
}
