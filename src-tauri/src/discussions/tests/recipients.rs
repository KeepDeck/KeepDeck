//! An agent names a teammate it has never written to by role alone.
use super::compare::{code, one, with, Repo};
use super::mcp::{call, line};
use super::*;
use crate::{
    discussions::mcp::Seat,
    mcp::{bridge::McpBridge, git::Intent},
};
use keepdeck_discussions_api::{PublicationLookup, Slice};
use serde_json::{json, Value};

const LATER: &str = "33333333-3333-4333-8333-333333333333";

fn seat(pane: u64, session: u64, team: &str, role: &str, assignment: &str) -> Seat {
    serde_json::from_value(
        json!({"pane":format!("pane-{pane}"),"session":session,"assignment":assignment,
        "project":test_project_id().0,"instance":"ws-a#1","team":team,"role":role,
        "roleId":null,"shared":true,"epoch":"live"}),
    )
    .unwrap()
}

fn reviewer() -> Seat {
    seat(1, 7, "team-r", "reviewer-1", FIRST)
}

fn implementer(assignment: &str) -> Seat {
    seat(2, 8, "team-r", "impl-1", assignment)
}

fn setup(home: &Path, repo: &Repo, assignment: &str) -> (Host, McpBridge) {
    let members = [(1, 7, FIRST), (2, 8, assignment)];
    let gate = Forget::default().gate();
    let host = Host::with_members(home, gate, repo.dir.to_str().unwrap(), &members);
    let bridge = McpBridge::default();
    let owner = &bridge.native.owner;
    owner.connect(host.db.clone());
    assert!(owner.replace(host.page(), 1, vec![reviewer(), implementer(assignment)]));
    owner.refresh();
    (host, bridge)
}

/// The publications waiting in the mail of one agent.
fn inbox(host: &Host, assignment: &str) -> Vec<Value> {
    let items = waiting(host, assignment);
    items.iter().map(|i| i["publication"].clone()).collect()
}

/// What waits in the mail of one agent.
pub(super) fn waiting(host: &Host, assignment: &str) -> Vec<Value> {
    let collect = |action| mail::collect(&host.db, action, deadline()).unwrap();
    let mail::Response::Routes(routes) = collect(mail::Action::Routes) else {
        panic!()
    };
    let boxes: Vec<Value> = routes
        .into_iter()
        .map(|route| json!(collect(mail::Action::Inbox { route })))
        .filter(|inbox| inbox["assignmentUuid"] == assignment)
        .collect();
    assert_eq!(boxes.len(), 1);
    boxes[0]["items"].as_array().unwrap().clone()
}

/// What the implementer reads by the link in its mail.
fn opened(bridge: &McpBridge, review: &Value, publication: &Value) -> Value {
    let intent = Intent::Talk {
        review_uid: review.as_str().unwrap().into(),
        slice: Slice::Publication {
            publication_id: publication.as_str().unwrap().into(),
        },
    };
    let owner = &bridge.native.owner;
    let call = owner.begin("pane-2", Some(8), true, intent, deadline());
    let mut answer = None;
    let encode = |result: Result<Value, Failure>| {
        answer = Some(result.unwrap());
        String::new()
    };
    assert!(call
        .unwrap()
        .run("live", &Default::default(), encode, |_| true));
    answer.unwrap()
}

#[test]
fn a_role_notifies_its_holder_of_the_moment_and_never_a_later_one() {
    let temp = tempfile::tempdir().unwrap();
    let repo = Repo::new(temp.path(), 0);
    let (host, bridge) = setup(temp.path(), &repo, OTHER);
    let pair = call(&bridge, "compare", json!({"base":"refs/heads/base"}));
    let file = json!({"comparison":pair["comparison"],"index":0});
    let file = call(&bridge, "diff", file);
    let root = json!({"side":"after","first":0,"end":1,"body":"root","key":"root"});
    let root = call(&bridge, "create", with(&file, root))["result"]["draft"].clone();
    let uid = &root["message"]["reviewUid"];
    let first = json!({"review":uid,"round":1,"selected":one(&root["message"]),"key":"first"});
    let silent = call(&bridge, "publish", with(&file, first));
    let silent_id = &silent["result"]["publication"]["id"];
    let silent_report = call(
        &bridge,
        "deliveries",
        json!({"review":uid,"publication":silent_id}),
    );
    assert_eq!(silent_report["notices"], silent["notices"]);
    assert_eq!(
        silent_report["notices"],
        json!({
            "counts":{"pending":0,"stopped":0,"refused":0,"delivered":0}, "items":[], "next":null
        })
    );
    assert_eq!(
        code(
            &bridge,
            "deliveries",
            json!({"review":uid,"publication":"unknown"})
        ),
        "missing"
    );
    assert_eq!(inbox(&host, OTHER), Vec::<Value>::new());

    let draft = |body: &str| {
        let reply =
            json!({"review":uid,"round":1,"thread":root["threadId"],"body":body,"key":body});
        call(&bridge, "reply", reply)
    };
    let publish = |draft: &Value, who: Value, key: &str| {
        json!({"review":uid,"round":1,"key":key,"selected":json!([draft]).to_string(),
            "recipients":json!([who]).to_string()})
    };
    let holder = json!({"kind":"agent","role":"impl-1"});
    let asked = publish(&draft("Please look"), holder.clone(), "ask");
    // Discard the first response as if it were lost after commit.
    call(&bridge, "publish", asked.clone());
    let lookup = json!({"review":uid,"key":"ask"});
    let receipt = call(&bridge, "deliveries", lookup.clone());
    assert_eq!(call(&bridge, "publish", asked.clone()), receipt);
    assert_eq!(receipt["notices"]["counts"]["pending"], 1);
    assert_eq!(
        receipt["notices"]["items"],
        json!([{
            "recipient":{"kind":"agent","assignmentUuid":OTHER}, "status":"pending"
        }])
    );
    assert_eq!(inbox(&host, OTHER), [receipt["publication"].clone()]);
    let read = opened(&bridge, uid, &receipt["publication"]);
    assert_eq!(
        (&read["items"][0]["thread"], &read["items"][0]["body"]),
        (&root["threadId"], &json!("Please look"))
    );

    // It stops, and the page has not said so yet. The seat is still its own,
    // so the publication is saved and the notice waits for it.
    let mut stopped = None;
    (host.sessions).send_modify(|at| stopped = at.value.rows.remove(&8));
    let waiting = publish(&draft("When you are back"), holder.clone(), "waiting");
    let waiting = call(&bridge, "publish", waiting);
    assert_eq!(waiting["notices"]["counts"]["stopped"], 1);
    let status = json!({"publication":waiting["publication"]});
    let status = call(&bridge, "deliveries", with(&file, status));
    assert!(status.to_string().contains(r#""stopped""#), "{status}");
    host.sessions.send_modify(|at| {
        at.value.rows.insert(8, stopped.unwrap());
    });

    // A role is refused when its holder is withdrawn, is in another team or
    // is not the only one.
    let next = draft("And this");
    let again = publish(&next, holder.clone(), "again");
    let owner = &bridge.native.owner;
    let mut sequence = 1;
    let mut refused = |seats: Vec<Seat>| {
        sequence += 1;
        assert!(owner.replace(host.page(), sequence, seats));
        let request = line("publish", again.clone()).to_string();
        let answer = bridge.review_test_line(request, || panic!("asked the page"));
        assert_eq!(answer["error"]["message"], "denied", "{answer}");
    };
    refused(vec![reviewer()]);
    assert_eq!(call(&bridge, "deliveries", lookup.clone()), receipt);
    assert_eq!(
        code(
            &bridge,
            "deliveries",
            json!({"review":"another","key":"ask"})
        ),
        "missing"
    );
    let stranger = seat(3, 9, "team-x", "impl-1", LATER);
    refused(vec![reviewer(), stranger]);
    let second = seat(3, 9, "team-r", "impl-1", LATER);
    refused(vec![reviewer(), implementer(OTHER), second]);

    let both = json!({"kind":"agent","role":"impl-1","assignmentUuid":OTHER});
    let request = line("publish", publish(&next, both, "again")).to_string();
    let answer = bridge.review_test_line(request, || panic!("asked the page"));
    assert_eq!(
        answer["error"],
        json!({"code":-32602,"message":"invalid arguments"}),
        "{answer}"
    );
    assert_eq!(
        code(&bridge, "deliveries", json!({"review":uid,"key":"again"})),
        "missing"
    );

    // One pane listed twice is still one holder. It is replaced once the
    // role has been resolved.
    let twice = vec![reviewer(), implementer(OTHER), implementer(OTHER)];
    assert!(owner.replace(host.page(), sequence + 1, twice));
    let late = bridge.review_test_line(line("publish", again.clone()).to_string(), || {
        host.lifecycle.send_modify(|at| {
            let facts = at.value.starts.facts.as_mut().unwrap();
            facts.panes.get_mut(&PaneId(2)).unwrap().assignment_uuid = Some(LATER.into());
        });
        "live".into()
    });
    let text = late["result"]["content"][0]["text"].as_str().unwrap();
    assert_eq!(text, r#"{"code":"denied"}"#);

    // The new holder gets what is sent from now on, and not what was sent.
    drop((host, bridge));
    let (host, bridge) = setup(temp.path(), &repo, LATER);
    assert_eq!(code(&bridge, "publish", asked), "conflict");
    assert_eq!(inbox(&host, LATER), Vec::<Value>::new());
    assert_eq!(call(&bridge, "deliveries", lookup), receipt);
    assert_eq!(inbox(&host, LATER), Vec::<Value>::new());
    let later = call(&bridge, "publish", again);
    assert_eq!(inbox(&host, LATER), [later["publication"].clone()]);

    let request = || {
        Intent::Stored(Request::PublicationReceipt {
            review_uid: uid.as_str().unwrap().into(),
            lookup: PublicationLookup::Key("ask".into()),
        })
    };
    let owner = &bridge.native.owner;
    let other = owner
        .begin("pane-2", Some(8), true, request(), deadline())
        .unwrap();
    assert!(other.run(
        "live",
        &Default::default(),
        |result| {
            assert_eq!(result, Err(Failure::Missing));
            String::new()
        },
        |_| true
    ));

    let unrelated = tempfile::tempdir().unwrap();
    let repo = Repo::new(unrelated.path(), 0);
    let (_host, bridge) = setup(temp.path(), &repo, LATER);
    assert_eq!(
        code(&bridge, "deliveries", json!({"review":uid,"key":"ask"})),
        "missing"
    );
}
