//! An agent follows a review link, reads and answers by thread, with no code
//! open, in a real repository that has moved on since the round.
use super::compare::{code, one, page, with, Repo};
use super::mcp::{call, line, seat, setup};
use super::*;
use crate::mcp::{bridge::McpBridge, git::Intent};
use keepdeck_discussions_api::{InputRequest, ReviewRound};
use keepdeck_git_operations::infrastructure::GitOperations;
use serde_json::{json, Value};

struct User {
    git: GitOperations,
    owner: String,
    key: String,
}

impl User {
    async fn new(host: &Host, home: &Path) -> Self {
        let (git, owner, key) = pinned::select(host, home).await;
        Self { git, owner, key }
    }

    async fn scope(&self) -> ReviewAccess {
        let scope = self.git.review_access(self.owner.clone(), self.key.clone());
        scope.await.unwrap()
    }

    async fn snapshot(&self, host: &Host, repo: &Repo) -> Value {
        let list = json!({"kind":"list","before":null});
        page(host, repo, self.scope().await, 0, &Value::Null, list)["snapshot"].clone()
    }

    /// Act on the branch as it is now. `index` is the file that is open.
    async fn act(&self, host: &Host, repo: &Repo, index: u32, action: Value) -> Value {
        let snapshot = self.snapshot(host, repo).await;
        page(host, repo, self.scope().await, index, &snapshot, action)["result"].clone()
    }

    /// Act on the checkout, with none of its code open.
    async fn stored(&self, host: &Host, action: Value) -> Result<Value, Failure> {
        let query = json!({"selection":null,"snapshot":null,"action":action});
        let query = serde_json::from_value(query).unwrap();
        review::run(&host.db, self.scope().await, host.page(), query, deadline())
            .map(|answer| serde_json::to_value(answer).unwrap()["result"].clone())
    }
}

fn note(review: Value, body: &str, key: &str) -> Value {
    json!({"kind":"create","review":review,"side":"after","first":0,"end":1,"body":body,"key":key})
}

fn send(uid: &Value, round: u32, drafts: &[&Value], to: Value, key: &str) -> Value {
    let selected: Vec<_> = (drafts.iter())
        .map(|d| json!({"messageId":d["message"]["messageId"],"version":1}))
        .collect();
    json!({"kind":"publish","reviewUid":uid,"round":round,"selected":selected,
        "recipients":to,"key":key})
}

/// Every part of an answer, each within its limit.
fn parts(bridge: &McpBridge, tool: &str, args: Value) -> Vec<Value> {
    let mut parts = vec![call(bridge, tool, args)];
    loop {
        let last = parts.last().unwrap();
        assert!(last["items"].is_array(), "{last}");
        assert!(
            last.to_string().len() <= 16 * 1024,
            "{}",
            last.to_string().len()
        );
        if last["next"].is_null() {
            return parts;
        }
        assert!(last.get("since").is_none_or(Value::is_null));
        parts.push(call(bridge, "more", json!({"cursor":last["next"]})));
    }
}

/// Texts put together again, each by the ID of its message.
fn texts(parts: &[Value]) -> Vec<(Value, String, String)> {
    let mut whole: Vec<(Value, String, String)> = vec![];
    for item in parts
        .iter()
        .flat_map(|part| part["items"].as_array().unwrap())
    {
        if item.get("offset").is_none() {
            whole.push((item["message"].clone(), String::new(), String::new()));
        }
        let (id, body, quote) = whole.last_mut().unwrap();
        assert_eq!(*id, item["message"]);
        body.push_str(item["body"].as_str().unwrap_or(""));
        quote.push_str(item["quote"].as_str().unwrap_or(""));
    }
    whole
}

#[tokio::test]
async fn an_agent_answers_the_second_of_two_equal_comments_by_its_thread() {
    let temp = tempfile::tempdir().unwrap();
    let repo = Repo::new(temp.path(), 0);
    for name in ["b-one", "b-two"] {
        fs::write(repo.dir.join(name), "let limit = 40;\n").unwrap();
    }
    repo.commit("limits");
    let (host, bridge) = setup(temp.path(), &repo.dir, FIRST);
    let user = User::new(&host, temp.path()).await;
    let first = user
        .act(&host, &repo, 1, note(Value::Null, "Why 40?", "one"))
        .await["draft"]
        .clone();
    let uid = &first["message"]["reviewUid"];
    let round = json!({"reviewUid":uid,"number":1});
    let second = user
        .act(&host, &repo, 2, note(round.clone(), "Why 40?", "two"))
        .await["draft"]
        .clone();
    user.act(
        &host,
        &repo,
        0,
        note(round.clone(), "SECRET draft", "three"),
    )
    .await;
    let snapshot = user.snapshot(&host, &repo).await;
    let private = |action| async {
        let action: InputRequest = serde_json::from_value(action).unwrap();
        let scope = user.scope().await;
        let answer = input::run(&host.db, scope, host.page(), action, deadline());
        serde_json::to_value(answer.unwrap()).unwrap()
    };
    let inputs = private(json!({"kind":"privateInputs"})).await;
    private(
        json!({"kind":"rememberInput","revision":inputs["revision"],"input":{
        "id":uuid::Uuid::new_v4().to_string(),"snapshot":snapshot,"round":round,
        "placement":{"kind":"reply","threadId":second["threadId"]},"edit":null,
        "body":"SECRET input","path":"b-two","quote":"let limit = 40;\n"}}),
    )
    .await;
    let to = json!([{"kind":"agent","assignmentUuid":FIRST}]);
    let sent = user
        .act(
            &host,
            &repo,
            0,
            send(uid, 1, &[&first, &second], to, "send"),
        )
        .await;
    let link = json!({"review":uid,"publication":sent["publication"]["id"]});

    // The code of the round is no longer what the checkout shows.
    repo.git(&["mv", "b-two", "c-two"]);
    fs::write(repo.dir.join("c-two"), "let limit = 20;\n").unwrap();
    repo.commit("smaller");
    repo.write("local\n");

    let opened = call(&bridge, "open", link.clone());
    let items = opened["items"].as_array().unwrap();
    assert_eq!(
        (items.len(), &opened["round"], &opened["next"]),
        (2, &json!(1), &Value::Null)
    );
    for (item, (draft, path)) in items.iter().zip([(&first, "b-one"), (&second, "b-two")]) {
        assert_eq!(
            *item,
            json!({"thread":draft["threadId"],"message":draft["message"]["messageId"],
                "author":"user","round":1,"status":"open","version":0,"path":path,
                "side":"after","lines":[0,1],"placeRound":1,
                "body":"Why 40?","quote":"let limit = 40;\n"})
        );
    }
    // A notice is not an assignment.
    assert_eq!(opened.get("assignmentEpoch"), None, "{opened}");

    // Asked about one discussion, the agent gets that one and nothing private.
    let asked = json!({"kind":"notify","current":round,"threadId":second["threadId"],
        "recipients":[{"kind":"agent","assignmentUuid":FIRST}],"key":"question",
        "notificationMessage":"Is 40 enough?"});
    let asked = user.stored(&host, asked).await.unwrap();
    let mail = recipients::waiting(&host, FIRST);
    let mail = mail.iter().find(|item| item["publication"] == asked["id"]);
    let mail = mail.unwrap();
    assert_eq!(
        (&mail["thread"], &mail["message"]),
        (&second["threadId"], &json!("Is 40 enough?"))
    );
    let question = json!({"review":uid,"publication":asked["id"]});
    let alone = call(&bridge, "open", question.clone());
    assert_eq!(alone["linkedThread"], second["threadId"]);
    assert_eq!(alone["items"].as_array().unwrap().len(), 1, "{alone}");
    assert_eq!(alone["items"][0]["message"], second["message"]["messageId"]);
    assert_eq!(alone.get("since"), None);
    assert_eq!(alone.get("assignmentEpoch"), None);

    let about = |round: u32, key: &str| {
        json!({"review":uid,"round":round,"thread":items[1]["thread"],
            "body":"Two pages of 20.","key":key})
    };
    // The answer is lost after the reply was saved, together with the grant.
    let request = Request::ReplyDraft {
        current: ReviewRound {
            review_uid: uid.as_str().unwrap().into(),
            number: 1,
        },
        thread_id: items[1]["thread"].as_str().unwrap().into(),
        body: "Two pages of 20.".into(),
        key: "reply".into(),
    };
    let owner = &bridge.native.owner;
    let begin = |intent| {
        owner
            .begin("pane-1", Some(7), true, intent, deadline())
            .unwrap()
    };
    let mut saved = None;
    let encode = |answer: Result<Value, Failure>| {
        saved = Some(answer.unwrap());
        assert!(owner.replace(host.page(), 2, vec![]));
        String::new()
    };
    assert!(!begin(Intent::Stored(request)).run("live", &Default::default(), encode, |_| panic!()));
    let saved = saved.unwrap();
    assert!(owner.replace(host.page(), 3, vec![seat(FIRST, "live")]));
    owner.refresh();
    assert_eq!(call(&bridge, "reply", about(1, "reply")), saved);
    assert_eq!(saved.as_object().unwrap().len(), 2, "{saved}");
    let publish = json!({"review":uid,"round":1,"key":"publish",
        "selected":json!([saved]).to_string()});
    let receipt = call(&bridge, "publish", publish.clone());
    assert_eq!(
        (&receipt["number"], &receipt["round"]),
        (&json!(1), &json!(1)),
        "{receipt}"
    );
    assert_eq!(call(&bridge, "publish", publish.clone()), receipt);

    let read = |draft: &Value| {
        parts(
            &bridge,
            "thread",
            json!({"review":uid,"thread":draft["threadId"]}),
        )
    };
    let answered = read(&second);
    let answered = answered[0]["items"].as_array().unwrap();
    assert_eq!(answered.len(), 2, "one reply, and no private text");
    assert_eq!(
        (&answered[0]["replies"], answered[0].get("quote").is_some()),
        (&json!(1), true)
    );
    assert_eq!(answered[1]["body"], "Two pages of 20.");
    assert_eq!(
        (&answered[1]["author"], answered[1].get("quote")),
        (&json!("you"), None)
    );
    assert_eq!(read(&first)[0]["items"].as_array().unwrap().len(), 1);

    let updates = |since: &Value| {
        let parts = parts(&bridge, "updates", json!({"review":uid,"since":since}));
        assert!(!json!(parts).to_string().contains("SECRET"));
        assert_eq!(parts.len(), 1);
        parts[0].clone()
    };
    let mine = updates(&opened["since"]);
    assert_eq!((&mine["items"], mine.get("newRound")), (&json!([]), None));
    assert_ne!(mine["since"], opened["since"]);

    // A new round with no new message shows, and the old one is closed to
    // new replies. What was saved in it is still confirmed.
    repo.git(&["checkout", "-q", "a"]);
    let present = json!({"kind":"present","current":round,"assignmentEpoch":null,"key":"next"});
    assert_eq!(
        user.act(&host, &repo, 0, present).await["current"]["number"],
        2
    );
    let moved = updates(&mine["since"]);
    assert_eq!(
        (&moved["round"], &moved["newRound"], &moved["items"]),
        (&json!(2), &json!(true), &json!([]))
    );
    assert_eq!(updates(&moved["since"]).get("newRound"), None);
    assert_eq!(code(&bridge, "reply", about(1, "late")), "conflict");
    assert_eq!(call(&bridge, "reply", about(1, "reply")), saved);
    assert_eq!(call(&bridge, "publish", publish), receipt);
    assert_eq!(code(&bridge, "reply", about(3, "early")), "missing");

    // A late reply comes alone. Its place is still that of the first round,
    // where the file had another name, and every way to it says so.
    let late = json!({"kind":"replyDraft","current":{"reviewUid":uid,"number":2},
        "threadId":second["threadId"],"body":"And now?","key":"late"});
    let late = user.act(&host, &repo, 0, late).await["draft"].clone();
    let to = json!([{"kind":"agent","assignmentUuid":FIRST}]);
    let sent = user
        .act(&host, &repo, 0, send(uid, 2, &[&late], to, "ask"))
        .await;
    let alone = json!({"review":uid,"publication":sent["publication"]["id"]});
    let mut row = json!({"thread":second["threadId"],"message":late["message"]["messageId"],
        "author":"user","reply":true,"replies":2,"round":2,"status":"open","version":0,
        "path":"b-two","side":"after","lines":[0,1],"placeRound":1,"outdated":true,
        "body":"And now?"});
    let heard = updates(&moved["since"]);
    assert_eq!(heard["items"], json!([row]));
    let all = read(&second)[0]["items"].as_array().unwrap().clone();
    assert_eq!(all[2], row);
    for item in &all {
        assert_eq!(
            (&item["placeRound"], &item["outdated"]),
            (&json!(1), &json!(true))
        );
    }
    row["quote"] = json!("let limit = 40;\n");
    assert_eq!(call(&bridge, "open", alone)["items"], json!([row]));

    // Decisions show without a message.
    let decide = |version: u32, action: Value, key: &str| {
        json!({"kind":"transition","current":{"reviewUid":uid,"number":2},"assignmentEpoch":null,
            "threadId":first["threadId"],"expectedVersion":version,"action":action,"key":key})
    };
    user.act(&host, &repo, 0, decide(0, json!({"kind":"ready"}), "d1"))
        .await;
    let why = json!({"kind":"return","explanation":"Not yet"});
    user.act(&host, &repo, 0, decide(1, why, "d2")).await;
    let returned = updates(&heard["since"]);
    let event = |version: u32, action: &str, status: &str| {
        json!({"thread":first["threadId"],"version":version,"action":action,
            "author":"user","round":2,"status":status})
    };
    let mut reason = event(2, "return", "open");
    reason["explanation"] = json!("Not yet");
    assert_eq!(
        returned["items"],
        json!([event(1, "ready", "ready"), reason])
    );
    user.act(&host, &repo, 0, decide(2, json!({"kind":"ready"}), "d3"))
        .await;
    user.act(&host, &repo, 0, decide(3, json!({"kind":"accept"}), "d4"))
        .await;
    let closed = updates(&returned["since"]);
    assert_eq!(
        closed["items"],
        json!([event(3, "ready", "ready"), event(4, "accept", "closed")])
    );

    // The epoch comes and goes with the assignment, and never comes back.
    let assign = |epoch: &Value, who: Value| {
        json!({"kind":"assign","current":{"reviewUid":uid,"number":2},
            "expectedEpoch":epoch,"assignmentUuid":who})
    };
    let mut epoch = Value::Null;
    let mut seen = vec![];
    for who in [json!(FIRST), Value::Null, json!(FIRST)] {
        let act = user.act(&host, &repo, 0, assign(&epoch, who.clone())).await;
        epoch = act["assignment"]["epoch"].clone();
        let shown = updates(&closed["since"]);
        assert_eq!(
            shown.get("assignmentEpoch"),
            (!who.is_null()).then_some(&epoch)
        );
        seen.push(epoch.clone());
    }
    assert_ne!(seen[0], seen[2]);

    // A long reply is deleted when the agent has read a part of it.
    let say = |body: &str, key: &str| {
        json!({"kind":"replyDraft","current":{"reviewUid":uid,"number":2},
            "threadId":second["threadId"],"body":body,"key":key})
    };
    let long = say(&"long reply ".repeat(3000), "long");
    let long = user.act(&host, &repo, 0, long).await["draft"].clone();
    let last = user.act(&host, &repo, 0, say("The end.", "last")).await["draft"].clone();
    let both = send(uid, 2, &[&long, &last], json!([]), "both");
    user.act(&host, &repo, 0, both).await;
    let long = &long["message"];
    let mut part = call(
        &bridge,
        "thread",
        json!({"review":uid,"thread":second["threadId"]}),
    );
    loop {
        let item = part["items"].as_array().unwrap().last().unwrap();
        if item["message"] == long["messageId"] && item.get("cut").is_some() {
            break;
        }
        part = call(&bridge, "more", json!({"cursor":part["next"]}));
    }
    let delete = |message: &Value| json!({"kind":"deleteComment","message":message});
    let theirs = json!({"reviewUid":uid,"messageId":answered[1]["message"]});
    assert_eq!(
        user.stored(&host, delete(&theirs)).await,
        Err(Failure::Denied)
    );
    for _ in 0..2 {
        assert_eq!(
            user.stored(&host, delete(long)).await,
            Ok(json!({"kind":"commentDeleted"}))
        );
    }
    // The next part does not pass for the end of the text, and loses nothing.
    let rest = call(&bridge, "more", json!({"cursor":part["next"]}));
    let rest = rest["items"].as_array().unwrap();
    assert_eq!(
        (&rest[0]["message"], &rest[0]["deleted"], &rest[0]["body"]),
        (&long["messageId"], &json!(true), &json!(""))
    );
    assert_eq!(rest[1]["body"], "The end.");
    let again = read(&second);
    assert!(!json!(again).to_string().contains("long reply"));
    assert_eq!(again[0]["items"][0]["replies"], 3);
    assert_eq!(again[0]["items"][3]["deleted"], true);

    // Another agent of the checkout reads public threads, not this mail.
    drop((user, host, bridge));
    let (_host, bridge) = setup(temp.path(), &repo.dir, OTHER);
    assert_eq!(code(&bridge, "open", link), "missing");
    assert_eq!(code(&bridge, "open", question), "missing");
    let thread = call(
        &bridge,
        "thread",
        json!({"review":uid,"thread":second["threadId"]}),
    );
    assert_eq!(thread["items"][1]["author"], FIRST);
    assert_eq!(thread.get("assignmentEpoch"), None);
}

#[tokio::test]
async fn only_replies_are_published_without_the_code_they_are_about() {
    let temp = tempfile::tempdir().unwrap();
    let repo = Repo::new(temp.path(), 0);
    let (_host, bridge) = setup(temp.path(), &repo.dir, FIRST);
    let open = call(&bridge, "compare", json!({"base":"refs/heads/base"}));
    let file = call(
        &bridge,
        "diff",
        json!({"comparison":open["comparison"],"index":0}),
    );
    let create =
        |rest: Value| call(&bridge, "create", with(&file, rest))["result"]["draft"].clone();
    let note = |body: &str| json!({"side":"after","first":0,"end":1,"body":body,"key":body});
    let root = create(note("root"));
    let uid = &root["message"]["reviewUid"];
    let publish =
        |selected: String, key: &str| json!({"review":uid,"round":1,"selected":selected,"key":key});
    // No one else knows this review yet, so it has no round to rely on.
    assert_eq!(
        code(&bridge, "publish", publish(one(&root["message"]), "a")),
        "missing"
    );
    call(
        &bridge,
        "publish",
        with(&file, publish(one(&root["message"]), "b")),
    );
    let mut more = note("more");
    more["review"] = uid.clone();
    more["round"] = json!(1);
    let comment = create(more);
    let reply = json!({"review":uid,"round":1,"thread":root["threadId"],"body":"re","key":"re"});
    let reply = call(&bridge, "reply", reply);
    let both =
        json!([reply, {"messageId":comment["message"]["messageId"],"version":1}]).to_string();
    assert_eq!(
        code(&bridge, "publish", publish(one(&comment["message"]), "c")),
        "invalid"
    );
    assert_eq!(
        code(&bridge, "publish", publish(both.clone(), "d")),
        "invalid"
    );
    let wrong = json!([{"messageId":reply["messageId"],"version":2}]).to_string();
    assert_eq!(code(&bridge, "publish", publish(wrong, "e")), "conflict");
    let sent = call(&bridge, "publish", with(&file, publish(both, "f")));
    assert_eq!(sent["result"]["kind"], "publication", "{sent}");
    // A version that the agent does pass is still checked.
    let mut stale = json!({"review":uid,"round":1,"thread":root["threadId"],"body":"re","key":"g"});
    stale["file"] = file["file"].clone();
    stale["snapshot"] = json!("0".repeat(64));
    assert_eq!(code(&bridge, "reply", stale), "conflict");
}

#[test]
fn long_discussions_and_old_drafts_come_in_parts_that_lose_nothing() {
    let temp = tempfile::tempdir().unwrap();
    let repo = Repo::new(temp.path(), 0);
    let quote = format!("{}\n", "\"\u{1f600}\\".repeat(2700));
    repo.write(&quote);
    repo.commit("wide");
    let (host, bridge) = setup(temp.path(), &repo.dir, FIRST);
    let open = |bridge: &McpBridge| {
        let open = call(bridge, "compare", json!({"base":"refs/heads/base"}));
        call(
            bridge,
            "diff",
            json!({"comparison":open["comparison"],"index":0}),
        )
    };
    let file = open(&bridge);
    let bodies: Vec<String> = (0..19)
        .map(|n| {
            if n % 9 == 0 {
                format!("{n}é\n\u{1}").repeat(7000)
            } else {
                format!("note {n}")
            }
        })
        .collect();
    let mut drafts: Vec<Value> = vec![];
    for (n, body) in bodies.iter().enumerate() {
        let mut args = json!({"side":"after","first":0,"end":1,"body":body,"key":n.to_string()});
        if let Some(first) = drafts.first() {
            args["review"] = first["message"]["reviewUid"].clone();
            args["round"] = json!(1);
        }
        let draft = call(&bridge, "create", with(&file, args));
        drafts.push(draft["result"]["draft"].clone());
    }
    let uid = &drafts[0]["message"]["reviewUid"];
    let chosen: Vec<_> = (drafts.iter().take(1))
        .map(|d| json!({"messageId":d["message"]["messageId"],"version":1}))
        .collect();
    let publish = json!({"review":uid,"round":1,"selected":json!(chosen).to_string(),"key":"send"});
    call(&bridge, "publish", with(&file, publish));
    let whole = |from: &[Value], to: &[String]| -> Vec<_> {
        (from.iter().zip(to))
            .map(|(d, body)| {
                (
                    d["message"]["messageId"].clone(),
                    body.clone(),
                    quote.clone(),
                )
            })
            .collect()
    };
    let thread = json!({"review":uid,"thread":drafts[0]["threadId"]});
    let thread = parts(&bridge, "thread", thread);
    assert!(thread.len() > 2);
    assert_eq!(texts(&thread), whole(&drafts[..1], &bodies[..1]));
    let all = parts(&bridge, "updates", json!({"review":uid,"since":"1.0.0"}));
    assert_eq!(all[0]["items"], json!([]), "these are the reader's own");

    // None of them belongs to an earlier round until there is a later one.
    let old = |bridge: &McpBridge| parts(bridge, "drafts", json!({"review":uid}));
    assert_eq!(texts(&old(&bridge)), vec![]);
    let assign = |who: Option<String>| {
        let db = rusqlite::Connection::open(temp.path().join("discussions.sqlite")).unwrap();
        db.execute(
            "INSERT OR REPLACE INTO review_assignments VALUES(?1,?2,?3)",
            rusqlite::params![uid.as_str(), who, uuid::Uuid::new_v4().to_string()],
        )
        .unwrap();
    };
    assign(Some(FIRST.into()));
    repo.write("fixed\n");
    repo.commit("fixed");
    let next = open(&bridge);
    let epoch =
        call(&bridge, "updates", json!({"review":uid,"since":"1.0.0"}))["assignmentEpoch"].clone();
    let present = json!({"review":uid,"round":1,"assignmentEpoch":epoch,"key":"next"});
    let round = call(&bridge, "present", with(&next, present));
    assert_eq!(round["result"]["current"]["number"], 2, "{round}");

    // A later part of a divided quote still names the round it is from.
    let thread = json!({"review":uid,"thread":drafts[0]["threadId"]});
    let thread = parts(&bridge, "thread", thread);
    assert_eq!(texts(&thread), whole(&drafts[..1], &bodies[..1]));
    let quoting = |part: &&Value| part.get("offset").is_some() && part.get("quote").is_some();
    let mut rest = thread
        .iter()
        .flat_map(|part| part["items"].as_array().unwrap());
    let rest = rest.rfind(quoting).expect("a divided quote");
    assert_eq!(
        (&rest["placeRound"], &rest["outdated"]),
        (&json!(1), &json!(true))
    );

    let mut newest = whole(&drafts[1..], &bodies[1..]);
    newest.reverse();
    let list = old(&bridge);
    assert_eq!(texts(&list), newest);
    assert_eq!(list[0]["items"][0]["path"], "a");

    let target = &drafts[18]["message"]["messageId"];
    let discard = |bridge: &McpBridge, version: u32| {
        call(
            bridge,
            "discard",
            json!({"review":uid,"message":target,"version":version}),
        )
    };
    assert_eq!(discard(&bridge, 2)["code"], "conflict");
    // Another agent neither sees the drafts nor learns that one exists.
    drop((host, bridge));
    let (host, bridge) = setup(temp.path(), &repo.dir, OTHER);
    assert_eq!(old(&bridge)[0]["items"], json!([]));
    assert_eq!(discard(&bridge, 1)["code"], "missing");
    drop((host, bridge));

    let (host, bridge) = setup(temp.path(), &repo.dir, FIRST);
    let list = old(&bridge);
    let divided = list.iter().position(|part| {
        let last = part["items"].as_array().unwrap().last().unwrap();
        last["message"] == *target && last.get("cut").is_some()
    });
    let divided = list[divided.expect("a long draft is divided")]["next"].clone();
    for _ in 0..2 {
        assert_eq!(discard(&bridge, 1), json!({"discarded":true}));
    }
    assert_eq!(code(&bridge, "more", json!({"cursor":divided})), "conflict");
    newest.retain(|(id, ..)| id != target);
    assert_eq!(texts(&old(&bridge)), newest);

    // A grant that is gone takes the parts with it.
    let owner = &bridge.native.owner;
    assert!(owner.replace(host.page(), 2, vec![]));
    let late = line("updates", json!({"review":uid,"since":"1.0.0"})).to_string();
    assert!(bridge
        .review_test_line(late, || "live".into())
        .get("error")
        .is_some());
}
