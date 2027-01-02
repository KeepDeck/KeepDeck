use super::*;
use crate::{
    discussions::mcp::Seat,
    mcp::{bridge::McpBridge, git::Intent},
};
use serde_json::{json, Value};

pub(super) fn seat(assignment: &str, epoch: &str) -> Seat {
    serde_json::from_value(json!({"pane":"pane-1","session":7,"assignment":assignment,
        "project":test_project_id().0,"instance":"ws-a#1","team":"team-r","role":"impl",
        "roleId":null,"shared":true,"epoch":epoch}))
    .unwrap()
}

pub(super) fn setup(dir: &Path, repo: &Path, assignment: &str) -> (Host, McpBridge) {
    let host = Host::with_root(
        dir,
        assignment,
        Forget::default().gate(),
        7,
        repo.to_str().unwrap(),
    );
    let bridge = McpBridge::default();
    let owner = &bridge.native.owner;
    owner.connect(host.db.clone());
    assert!(owner.replace(host.page(), 1, vec![seat(assignment, "live")]));
    owner.refresh();
    (host, bridge)
}

pub(super) fn line(tool: &str, args: Value) -> Value {
    json!({"jsonrpc":"2.0","id":"original","method":"tools/call",
        "params":{"name":format!("keepdeck_git_{tool}"),"arguments":args}})
}

pub(super) fn call(bridge: &McpBridge, tool: &str, args: Value) -> Value {
    let rpc = bridge.review_test_line(line(tool, args).to_string(), || "live".into());
    assert_eq!(rpc["id"], "original");
    assert!(rpc.get("result").is_some(), "{rpc}");
    serde_json::from_str(rpc["result"]["content"][0]["text"].as_str().unwrap()).unwrap()
}

fn diff(bridge: &McpBridge) -> Value {
    let changes = call(bridge, "changes", json!({}));
    assert_eq!((&changes["total"], &changes["next"]), (&json!(1), &Value::Null));
    assert_eq!(
        changes["changes"][0],
        json!({"index":0,"path":"a","staged":".","unstaged":"M"})
    );
    call(
        bridge,
        "diff",
        json!({"version":changes["version"],"index":0,"view":"working"}),
    )
}

#[test]
fn mail_registration_retries_after_assignment_confirmation_without_a_dock_or_tool_call() {
    delayed_registration(false);
}

#[test]
fn mail_registration_also_retries_when_only_the_pty_is_late() {
    delayed_registration(true);
}

fn delayed_registration(pty: bool) {
    let dir = tempfile::tempdir().unwrap();
    let repo = working_repo(dir.path());
    let host = Host::with_root(
        dir.path(),
        FIRST,
        Forget::default().gate(),
        7,
        repo.to_str().unwrap(),
    );
    let pane = PaneId::parse("pane-1").unwrap();
    let roots = host.lifecycle.borrow().value.live_roots().clone();
    let mut delayed = None;
    if pty {
        host.sessions
            .send_modify(|at| delayed = Some(std::mem::take(&mut at.value.rows)));
    } else {
        host.lifecycle.send_modify(|at| {
            let facts = at.value.starts.facts.as_mut().unwrap();
            facts.panes.get_mut(&pane).unwrap().assignment_uuid = None;
        });
    }
    let bridge = McpBridge::default();
    let owner = &bridge.native.owner;
    let (wake, ready) = std::sync::mpsc::sync_channel(1);
    owner.connect(host.db.clone().with_wake(move || {
        let _ = wake.try_send(());
    }));
    assert!(owner.replace(host.page(), 1, vec![seat(FIRST, "live")]));
    owner.refresh();
    let routes = || {
        let mail::Response::Routes(keys) =
            mail::collect(&host.db, mail::Action::Routes, deadline()).unwrap()
        else {
            panic!()
        };
        keys
    };
    assert!(routes().is_empty());
    if let Some(rows) = delayed {
        host.sessions.send_modify(|at| at.value.rows = rows);
    } else {
        host.lifecycle.send_modify(|at| {
            let facts = at.value.starts.facts.as_mut().unwrap();
            facts.seq += 1;
            facts.deck_rev = Revision(2);
            facts.panes.get_mut(&pane).unwrap().assignment_uuid = Some(FIRST.into());
            at.value.saved = Some(Revision(2));
        });
    }
    ready
        .recv_timeout(std::time::Duration::from_secs(5))
        .unwrap();
    assert!(Arc::ptr_eq(
        &roots.0,
        &host.lifecycle.borrow().value.live_roots().0
    ));
    let keys = routes();
    assert_eq!(keys.len(), 1);
    let read = || {
        mail::collect(
            &host.db,
            mail::Action::Inbox {
                route: keys[0].clone(),
            },
            deadline(),
        )
    };
    assert!(
        matches!(read(), Ok(mail::Response::Inbox { assignment_uuid, .. }) if assignment_uuid == FIRST)
    );
    assert!(owner.replace(host.page(), 2, vec![]));
    assert!(read().is_err());
}

#[test]
fn closed_dock_uses_the_live_assignment_for_private_drafts_and_public_authors() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let repo = working_repo(dir);
    let (host, bridge) = setup(dir, &repo, FIRST);
    let file = diff(&bridge);
    assert_eq!(
        file["blocks"],
        json!([{"before":[0,1],"after":[0,1],"text":"-before\n+after\n"}])
    );
    let mut create = json!({"file":file["file"],"snapshot":file["snapshot"],"side":"after","first":0,
        "end":1,"body":"private","key":"create"});
    let draft = call(&bridge, "create", create.clone())["result"]["draft"].clone();
    assert_eq!(draft["body"], "private");
    assert_eq!(draft["anchor"]["lines"], json!({"start":0,"end":1}));
    assert_eq!(
        call(&bridge, "create", create.clone())["result"]["draft"],
        draft
    );
    let uid = &draft["message"]["reviewUid"];
    let message = &draft["message"]["messageId"];
    drop((bridge, host));

    let (host, bridge) = setup(dir, &repo, OTHER);
    let other = diff(&bridge);
    assert_eq!(
        call(&bridge, "drafts", json!({"file":other["file"]}))["result"]["items"],
        json!([])
    );
    let edit = call(
        &bridge,
        "edit",
        json!({"file":other["file"],"snapshot":other["snapshot"],
        "review":uid,"message":message,"version":draft["version"],"body":"forged","key":"edit"}),
    );
    assert_eq!(edit["code"], "missing");
    assert_eq!(
        call(&bridge, "drafts", json!({"file":file["file"]}))["code"],
        "denied"
    );
    drop((host, bridge));

    let (_host, bridge) = setup(dir, &repo, FIRST);
    let file = diff(&bridge);
    create["file"] = file["file"].clone();
    assert_eq!(call(&bridge, "create", create)["result"]["draft"], draft);
    let published = call(
        &bridge,
        "publish",
        json!({"file":file["file"],"snapshot":file["snapshot"],
        "review":uid,"round":draft["round"],"selected":json!([{"messageId":message,"version":draft["version"]}]).to_string(),
        "key":"publish"}),
    );
    assert_eq!(published["result"]["kind"], "publication", "{published}");
    let review = call(
        &bridge,
        "review",
        json!({"file":file["file"],"snapshot":file["snapshot"],"review":uid,"page":"threads"}),
    );
    assert_eq!(
        review["result"]["items"]["rows"][0]["root"]["author"],
        json!({"kind":"agent","assignmentUuid":FIRST}),
        "{review}"
    );
}

#[test]
fn a_cursor_reads_on_from_what_it_was_given_or_reports_a_conflict() {
    let temp = tempfile::tempdir().unwrap();
    let repo = working_repo(temp.path());
    let long = "é\"\u{1f600}".repeat(9000);
    fs::write(repo.join("a"), format!("{long}\nend\n")).unwrap();
    for n in 0..250 {
        fs::write(repo.join(format!("new-{n:03}-{}", "x".repeat(180))), "x\n").unwrap();
    }
    for n in 0..5 {
        fs::write(repo.join(format!("big-{n}")), "x".repeat(1_000_000)).unwrap();
    }
    let (host, bridge) = setup(temp.path(), &repo, FIRST);
    let bounded = |value: Value| {
        assert!(value.to_string().len() <= 16 * 1024);
        value
    };
    let more = |part: &Value| bounded(call(&bridge, "more", json!({"cursor":part["next"]})));

    let first = bounded(call(&bridge, "changes", json!({})));
    let (mut part, mut paths) = (first.clone(), vec![]);
    loop {
        paths.extend(part["changes"].as_array().unwrap().clone());
        if part["next"].is_null() {
            break;
        }
        part = more(&part);
    }
    assert_eq!((paths.len(), &first["total"]), (256, &json!(256)));
    assert!(paths.iter().enumerate().all(|(n, row)| row["index"] == n));

    let open = json!({"version":first["version"],"index":0,"view":"working"});
    let diff = bounded(call(&bridge, "diff", open));
    let (mut part, mut text) = (diff.clone(), String::new());
    loop {
        for block in part["blocks"].as_array().unwrap() {
            // A resumed line repeats only its sign.
            let resumed = usize::from(!block["offset"].is_null());
            text += &block["text"].as_str().unwrap()[resumed..];
        }
        if part["next"].is_null() {
            break;
        }
        let next = more(&part);
        assert_eq!(more(&part)["blocks"], next["blocks"], "a lost part can be read again");
        assert_eq!((&next["file"], &next["snapshot"]), (&diff["file"], &diff["snapshot"]));
        part = next;
    }
    assert_eq!(text, format!("-before\n+{long}\n+end\n"));

    let ask = json!({"file":diff["file"],"side":"after","first":1,"end":9});
    let lines = call(&bridge, "lines", ask.clone());
    assert_eq!(lines["part"], json!({"lines":[1,2],"text":"end\n"}));
    assert_eq!(lines["next"], Value::Null);

    // Other files take the place of this one, and it is read again.
    let crowd = |version: &Value| {
        for index in 1..6 {
            let open = json!({"version":version,"index":index,"view":"working"});
            assert_eq!(call(&bridge, "diff", open)["diff"], "blocks");
        }
    };
    let second = more(&diff)["blocks"].clone();
    crowd(&first["version"]);
    assert_eq!(more(&diff)["blocks"], second);

    // What is kept outlives the files. A comment on it does not.
    fs::write(repo.join("a"), "moved on\n").unwrap();
    assert_eq!(more(&diff)["blocks"], second);
    assert_eq!(call(&bridge, "lines", ask.clone())["part"], lines["part"]);
    let listed = more(&first)["changes"].clone();
    assert_eq!(listed[0], paths[first["changes"].as_array().unwrap().len()]);
    let code = |tool: &str, args: Value| call(&bridge, tool, args)["code"].clone();
    let note = json!({"file":diff["file"],"snapshot":diff["snapshot"],"side":"after",
        "first":1,"end":2,"body":"late","key":"late"});
    assert_eq!(code("create", note), "conflict");

    // Once it has to be read again, the change shows.
    // Each new observation uses a list slot, and only the single-page ones
    // leave the earlier cursor in place as their lists take its place.
    for n in 0..250 {
        fs::remove_file(repo.join(format!("new-{n:03}-{}", "x".repeat(180)))).unwrap();
    }
    let mut version = Value::Null;
    for observation in 0..64 {
        fs::write(repo.join("a"), format!("observation {observation}\n")).unwrap();
        let fresh = call(&bridge, "changes", json!({}));
        assert_eq!(fresh["total"], 6);
        assert_eq!(fresh["next"], Value::Null);
        version = fresh["version"].clone();
    }
    crowd(&version);
    assert_eq!(code("more", json!({"cursor":first["next"]})), "conflict");
    assert_eq!(code("more", json!({"cursor":diff["next"]})), "conflict");
    assert_eq!(code("lines", ask.clone()), "conflict");

    // A kept text still belongs to the grant it was read under.
    let owner = &bridge.native.owner;
    let kept = call(&bridge, "diff", json!({"version":version,"index":1,"view":"working"}));
    assert!(owner.replace(host.page(), 2, vec![]));
    let next = line("more", json!({"cursor":kept["next"]})).to_string();
    let revoked = bridge.review_test_line(next, || "live".into());
    assert!(revoked.get("error").is_some());
    assert!(owner.replace(host.page(), 3, vec![seat(FIRST, "live")]));
    owner.refresh();
    assert_eq!(code("more", json!({"cursor":kept["next"]})), "denied");
    assert_eq!(code("lines", json!({"file":kept["file"],"side":"after","first":0,"end":1})), "denied");
}

#[test]
fn two_full_diffs_read_on_until_a_third_file_takes_their_space() {
    let temp = tempfile::tempdir().unwrap();
    let repo = working_repo(temp.path());
    let names = ["left", "right", "third"];
    let contents = |fill: u8| {
        let mut bytes = vec![fill; 1024 * 1024];
        for line in bytes.as_chunks_mut::<8192>().0 {
            line[8191] = b'\n';
        }
        bytes
    };
    let before = contents(b'a');
    for name in names {
        fs::write(repo.join(name), &before).unwrap();
    }
    assert!(Command::new("git")
        .current_dir(&repo)
        .env("HOME", temp.path())
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .args(["add", "--"])
        .args(names)
        .status()
        .unwrap()
        .success());
    let after = contents(b'b');
    for name in names {
        fs::write(repo.join(name), &after).unwrap();
    }
    let (_host, bridge) = setup(temp.path(), &repo, FIRST);
    let changes = call(&bridge, "changes", json!({}));
    let open = |name| {
        let row = changes["changes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["path"] == name)
            .unwrap();
        let reading = call(
            &bridge,
            "diff",
            json!({"version":changes["version"],
            "index":row["index"], "view":"working"}),
        );
        assert!(reading["next"].is_string());
        reading
    };
    let more = |reply: &Value| call(&bridge, "more", json!({"cursor":reply["next"]}));
    let first = open("left");
    let second = open("right");
    // Both full readings survive and the second is the more recently used.
    let previous = more(&second)["blocks"].clone();
    assert!(previous.as_array().is_some_and(|blocks| !blocks.is_empty()));
    let third = open("third");
    fs::write(repo.join("left"), "moved on\n").unwrap();
    assert_eq!(more(&first)["code"], "conflict");
    assert_eq!(more(&second)["blocks"], previous);
    assert!(more(&third)["blocks"].is_array());
}

#[test]
fn a_path_too_long_for_an_answer_is_marked_and_its_file_still_opens() {
    let temp = tempfile::tempdir().unwrap();
    let repo = working_repo(temp.path());
    // No file system takes this name, but the index and a commit do.
    let path = "\u{1}".repeat(3014);
    let git = |args: &[&str]| {
        let out = Command::new("git")
            .current_dir(&repo)
            .env("HOME", temp.path())
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .args(["-c", "user.name=test", "-c", "user.email=test@example.com"])
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    };
    let blob = git(&["rev-parse", "HEAD:a"]);
    git(&["update-index", "--add", "--cacheinfo", &format!("100644,{blob},{path}")]);
    let tree = git(&["write-tree"]);
    let commit = git(&["commit-tree", &tree, "-p", "HEAD", "-m", "long"]);
    git(&["update-ref", "HEAD", &commit]);
    git(&["update-index", "--force-remove", &path]);
    let (_host, bridge) = setup(temp.path(), &repo, FIRST);
    let changes = call(&bridge, "changes", json!({}));
    let row = &changes["changes"][0];
    assert!(changes.to_string().len() <= 16 * 1024);
    assert_eq!((&changes["total"], &row["pathCut"]), (&json!(2), &json!(3014)));
    assert!(path.starts_with(row["path"].as_str().unwrap()));
    let open = json!({"version":changes["version"],"index":0,"view":"staged"});
    let diff = call(&bridge, "diff", open);
    assert!(diff.to_string().len() <= 16 * 1024);
    assert_eq!(diff["before"]["pathCut"], 3014);
    assert_eq!(diff["blocks"][0]["text"], "-before\n");
}

#[test]
fn invalid_frames_revocation_timeout_and_replacement_do_not_release_results() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let repo = working_repo(dir);
    let (host, bridge) = setup(dir, &repo, FIRST);
    let owner = &bridge.native.owner;
    let begin = |session, via| owner.begin("pane-1", session, via, Intent::Changes, deadline());
    assert!(begin(None, true).is_none());
    assert!(begin(Some(8), true).is_none());
    assert!(begin(Some(7), false).is_none());
    for id in [
        Value::Null,
        json!(false),
        json!([]),
        json!(1.5),
        json!(9007199254740992u64),
    ] {
        let mut msg = line("changes", json!({}));
        msg["id"] = id;
        assert!(bridge
            .review_test_line(msg.to_string(), || panic!())
            .get("error")
            .is_some());
    }
    let revoke = bridge.review_test_line(line("changes", json!({})).to_string(), || {
        assert!(owner.replace(host.page(), 2, vec![]));
        assert!(owner.replace(host.page(), 3, vec![seat(FIRST, "next")]));
        assert!(!owner.replace(host.page(), 1, vec![seat(FIRST, "live")]));
        "live".into()
    });
    assert!(revoke.get("error").is_some());
    owner.refresh();
    let cancel = crate::discussions::mcp::Cancellation::default();
    cancel.cancel();
    assert!(!begin(Some(7), true)
        .unwrap()
        .run("next", &cancel, |_| panic!(), |_| panic!()));
    let call = begin(Some(7), true).unwrap();
    fs::rename(&repo, dir.join("old")).unwrap();
    working_repo(dir);
    assert!(!call.run("next", &Default::default(), |_| panic!(), |_| panic!()));
    assert!(owner.replace(host.page(), 4, vec![seat(OTHER, "wrong")]));
    assert!(begin(Some(7), true).is_none());
}

#[test]
fn calls_of_one_agent_that_overlap_are_both_answered() {
    let temp = tempfile::tempdir().unwrap();
    let repo = working_repo(temp.path());
    let (_host, bridge) = setup(temp.path(), &repo, FIRST);
    let begin = || {
        let owner = &bridge.native.owner;
        let call = owner.begin("pane-1", Some(7), true, Intent::Changes, deadline());
        call.unwrap()
    };
    let (first, second) = (begin(), begin());
    let answer = |answer: Result<Value, Failure>| answer.unwrap().to_string();
    let (started, running) = std::sync::mpsc::channel();
    std::thread::scope(|threads| {
        let mut second = Some(second);
        let mut other = None;
        // A response is sent under the grant, so the second call finds it busy.
        assert!(first.run("live", &Default::default(), answer, |_| {
            let (second, started) = (second.take().unwrap(), started.clone());
            other = Some(threads.spawn(move || {
                started.send(()).unwrap();
                second.run("live", &Default::default(), answer, |_| true)
            }));
            running.recv().is_ok()
        }));
        assert!(other.unwrap().join().unwrap());
    });
}

#[tokio::test]
async fn revoking_the_implementer_while_encoding_a_conflict_withholds_the_error() {
    use keepdeck_discussions_api::ReviewRound;
    use keepdeck_git_operations::infrastructure::review::Action;
    let temp = tempfile::tempdir().unwrap();
    let repo = working_repo(temp.path());
    let (host, bridge) = setup(temp.path(), &repo, FIRST);
    let file = diff(&bridge);
    let draft = call(
        &bridge,
        "create",
        json!({
            "file":file["file"],"snapshot":file["snapshot"],"side":"after",
            "first":0,"end":1,"body":"review","key":"note"
        }),
    );
    let draft = &draft["result"]["draft"];
    let uid = &draft["message"]["reviewUid"];
    let published = call(
        &bridge,
        "publish",
        json!({
            "file":file["file"],"snapshot":file["snapshot"],"review":uid,
            "round":1,"selected":json!([{"messageId":draft["message"]["messageId"],"version":1}]).to_string(),
            "key":"publish"
        }),
    );
    assert_eq!(published["result"]["kind"], "publication");
    let (git, owner, key) = pinned::select(&host, temp.path()).await;
    let scope = || git.review_access(owner.clone(), key.clone());
    let current = ReviewRound {
        review_uid: uid.as_str().unwrap().into(),
        number: 1,
    };
    let assign = |scope, expected_epoch, assignment_uuid| {
        let file = opened(&repo);
        let mut work = target();
        work.resource.source = file.source().clone();
        work.presentation = file.presentation();
        let caller = Caller::User {
            page: host.page(),
            scope: Some(Box::new(scope)),
        };
        let request = Request::Assign {
            current: current.clone(),
            expected_epoch,
            assignment_uuid,
        };
        let (ticket, _held) = host.db.approve(caller, work, request, deadline()).unwrap();
        let (checkout, selection) = working(&repo);
        let mut out = None;
        host.db
            .execute_git(ticket, checkout, selection, None, |answer| out = Some(answer))
            .unwrap();
        let Reply::Assignment(assignment) = out.unwrap().unwrap() else {
            panic!()
        };
        assignment.epoch
    };
    let epoch = assign(scope().await.unwrap(), None, Some(FIRST.into()));
    for revoke in [false, true] {
        let access = scope().await.unwrap();
        let intent = Intent::Review {
            file: file["file"].as_str().unwrap().into(),
            snapshot: Some("outdated".into()),
            action: Action::Present {
                current: current.clone(),
                key: "present".into(),
                assignment_epoch: Some(epoch.clone()),
            }
            .prepare(),
        };
        let work = bridge
            .native
            .owner
            .begin("pane-1", Some(7), true, intent, deadline())
            .unwrap();
        let mut encoded = false;
        let mut sent = false;
        let delivered = work.run(
            "live",
            &Default::default(),
            |result| {
                assert_eq!(result, Err(Failure::Conflict));
                encoded = true;
                if revoke {
                    assign(access, Some(epoch.clone()), None);
                }
                "error".into()
            },
            |_| {
                sent = true;
                true
            },
        );
        assert!(encoded);
        assert_eq!((delivered, sent), (!revoke, !revoke));
    }
}

#[test]
fn losing_delivery_after_commit_allows_the_same_key_to_recover_only_one_draft() {
    use keepdeck_git_operations::infrastructure::review::{Action, Pane};
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let repo = working_repo(dir);
    let (host, bridge) = setup(dir, &repo, FIRST);
    let file = diff(&bridge);
    let owner = &bridge.native.owner;
    let intent = Intent::Review {
        file: file["file"].as_str().unwrap().into(),
        snapshot: Some(file["snapshot"].as_str().unwrap().into()),
        action: Action::Create {
            review: None,
            side: Pane::After,
            first: 0,
            end: 1,
            body: "lost".into(),
            key: "retry".into(),
        }
        .prepare(),
    };
    let work = owner
        .begin("pane-1", Some(7), true, intent, deadline())
        .unwrap();
    let mut committed = None;
    assert!(!work.run(
        "live",
        &Default::default(),
        |answer| {
            committed = Some(answer.unwrap());
            assert!(owner.replace(host.page(), 2, vec![]));
            String::new()
        },
        |_| panic!()
    ));
    assert!(owner.replace(host.page(), 3, vec![seat(FIRST, "live")]));
    owner.refresh();
    let file = diff(&bridge);
    let retry = call(
        &bridge,
        "create",
        json!({"file":file["file"],"snapshot":file["snapshot"],"side":"after","first":0,
        "end":1,"body":"lost","key":"retry"}),
    );
    assert_eq!(committed, Some(retry));
    let drafts = call(&bridge, "drafts", json!({"file":file["file"]}));
    assert_eq!(drafts["result"]["items"].as_array().unwrap().len(), 1);
}

fn bind_conversation(lifecycle: &watch::Sender<At<State>>, name: &str) {
    lifecycle.send_modify(|at| {
        let row = at
            .value
            .starts
            .facts
            .as_mut()
            .unwrap()
            .panes
            .get_mut(&PaneId(1))
            .unwrap();
        row.bound = true;
        row.conversation = Some(keepdeck_lifecycle::domain::model::SessionKey {
            agent: row.agent.clone(),
            session: name.into(),
        });
    })
}

#[test]
fn a_conversation_switch_during_commit_rejects_the_queued_panel_draft() {
    let dir = tempfile::tempdir().unwrap();
    let host = Host::open(dir.path(), FIRST, Forget::default().gate());
    bind_conversation(&host.lifecycle, "alpha");
    let caller = Caller::Agent {
        original: grant(),
        current: current(),
        conversation: Some("alpha".into()),
    };
    let (ticket, _held) = host
        .db
        .approve(caller, target(), create(), deadline())
        .unwrap();

    // The store reopens the source outside the lifecycle guard, including
    // just before commit. Switch only the conversation, keeping the PTY,
    // owner registration and assignment unchanged.
    let lifecycle = host.lifecycle.clone();
    let reads = Arc::new(AtomicUsize::new(0));
    let count = reads.clone();
    let verify: Verify = Box::new(move |_, _, _| {
        if count.fetch_add(1, Ordering::SeqCst) == 1 {
            bind_conversation(&lifecycle, "beta");
        }
        Some(())
    });
    let grant = Grant::Approved(Box::new(ticket), verify, None);
    assert_eq!(host.db.execute(grant, |_| panic!()), Err(Failure::Denied));
    assert_eq!(reads.load(Ordering::SeqCst), 2);
    let Reply::Drafts { items, .. } = host
        .run(host.agent(Request::List { before: None }))
        .unwrap()
    else {
        panic!()
    };
    assert!(items.is_empty());
}

#[test]
fn the_private_peer_needs_its_own_bound_conversation_and_current_activation() {
    let dir = tempfile::tempdir().unwrap();
    let repo = working_repo(dir.path());
    let host = Host::with_root(
        dir.path(),
        FIRST,
        Forget::default().gate(),
        7,
        repo.to_str().unwrap(),
    );
    let owner = Arc::new(crate::discussions::mcp::Owner::default());
    owner.connect(host.db.clone());
    let bind = |name: &str| bind_conversation(&host.lifecycle, name);
    let panel_seat = || {
        serde_json::from_value(json!({"pane":"pane-1","session":7,"assignment":FIRST,
        "project":test_project_id().0,"instance":"ws-a#1","team":"team-r","role":"impl",
        "roleId":null,"shared":true,"epoch":"live","panel":"worker"}))
        .unwrap()
    };
    bind("alpha");
    assert!(owner.replace(host.page(), 1, vec![seat(FIRST, "live")]));
    assert!(owner.panel("pane-1", 7, "alpha").is_none());
    assert!(owner.replace(host.page(), 2, vec![panel_seat()]));
    assert!(owner.panel("pane-1", 8, "alpha").is_none());
    assert!(owner.panel("pane-1", 7, "beta").is_none());
    let route = owner.panel("pane-1", 7, "alpha").unwrap();
    assert!(route.native && route.current());
    let start = || {
        owner
            .begin("pane-1", Some(7), true, Intent::Changes, deadline())
            .unwrap()
    };
    assert!(start().in_panel(&route).unwrap().run(
        "live",
        &Default::default(),
        |answer| answer.unwrap().to_string(),
        |_| true
    ));
    let queued = start().in_panel(&route).unwrap();
    bind("beta");
    assert!(!queued.run("live", &Default::default(), |_| panic!(), |_| panic!()));
    assert!(!route.current());
    assert!(owner.replace(host.page(), 3, vec![]));
    bind("alpha");
    assert!(owner.replace(host.page(), 4, vec![panel_seat()]));
    assert!(start().in_panel(&route).is_none());
    assert!(!route.current());
}

#[test]
fn nested_assignment_never_borrows_a_parent_checkout() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let sub = working_repo(dir).join("nested");
    fs::create_dir(&sub).unwrap();
    let (_host, bridge) = setup(dir, &sub, FIRST);
    let reply = bridge.review_test_line(line("changes", json!({})).to_string(), || "live".into());
    assert!(reply.get("error").is_some());
}
