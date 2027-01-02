//! An agent reads and answers on two exact commits through its MCP tools,
//! in a real repository that goes on changing under it.
use super::mcp::{call, line, setup};
use super::*;
use crate::discussions::mcp::fixture::Session;
use crate::mcp::bridge::McpBridge;
use serde_json::{json, Value};

pub(super) struct Repo {
    home: PathBuf,
    pub dir: PathBuf,
}

impl Repo {
    /// A branch of its own, one commit ahead of `refs/heads/base`.
    pub fn new(home: &Path, files: usize) -> Self {
        let dir = working_repo(home);
        let repo = Self {
            home: home.into(),
            dir,
        };
        repo.git(&["branch", "base"]);
        for n in 0..files {
            fs::write(repo.dir.join(format!("new-{n:03}")), format!("{n}\n")).unwrap();
        }
        repo.commit("fix");
        repo
    }

    pub fn git(&self, args: &[&str]) -> String {
        let out = Command::new("git")
            .current_dir(&self.dir)
            .env("HOME", &self.home)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .args(["-c", "user.name=test", "-c", "user.email=test@example.com"])
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    }

    pub fn commit(&self, message: &str) -> String {
        self.git(&["add", "-A"]);
        self.git(&["commit", "-qm", message]);
        self.git(&["rev-parse", "HEAD"])
    }

    pub fn write(&self, text: &str) {
        fs::write(self.dir.join("a"), text).unwrap();
    }
}

pub(super) fn code(bridge: &McpBridge, tool: &str, args: Value) -> Value {
    call(bridge, tool, args)["code"].clone()
}

pub(super) fn with(subject: &Value, rest: Value) -> Value {
    let mut args = rest;
    args["file"] = subject["file"].as_str().map_or_else(
        || subject["comparison"].clone(),
        |file| json!(file),
    );
    args["snapshot"] = subject["snapshot"].clone();
    args
}

pub(super) fn one(message: &Value) -> String {
    json!([{"messageId":message["messageId"],"version":1}]).to_string()
}

/// What the user does on the page, with one file of the branch open.
pub(super) fn page(
    host: &Host,
    repo: &Repo,
    scope: ReviewAccess,
    index: u32,
    snapshot: &Value,
    action: Value,
) -> Value {
    let checkout = Checkout::open(&repo.dir).unwrap();
    let state = keepdeck_git::snapshot::read_for_index(&checkout).unwrap();
    let base = repo.git(&["rev-parse", "base"]);
    let query = json!({"snapshot":snapshot,"action":action,"selection":{
        "kind":"range","graph":state.graph_version,"index":index,
        "choice":{"kind":"branch","left":base,"right":repo.git(&["rev-parse", "HEAD"]),
            "base":{"kind":"ref","name":"refs/heads/base","oid":base}}}});
    let query = serde_json::from_value(query).unwrap();
    let answer = review::run(&host.db, scope, host.page(), query, deadline());
    serde_json::to_value(answer.unwrap()).unwrap()
}

#[test]
fn two_commits_stay_the_same_when_the_branch_and_the_files_move_on() {
    let temp = tempfile::tempdir().unwrap();
    let repo = Repo::new(temp.path(), 150);
    let before = repo.git(&["rev-parse", "base"]);
    let after = repo.git(&["rev-parse", "HEAD"]);
    repo.write("local\n");
    let (host, bridge) = setup(temp.path(), &repo.dir, FIRST);

    let first = call(&bridge, "compare", json!({"base":"refs/heads/base"}));
    assert_eq!(first["source"]["before"], json!(before));
    assert_eq!(first["source"]["after"], json!(after));
    assert_eq!(first["source"]["base"]["reference"], "refs/heads/base");
    assert_eq!(first["files"][0], json!({"index":0,"change":"modified","path":"a"}));
    let open = json!({"comparison":first["comparison"],"index":0});
    let shown = call(&bridge, "diff", open.clone());
    assert_eq!(shown["blocks"][0]["text"], "-before\n+after\n");
    assert_eq!(shown["snapshot"], first["snapshot"]);

    // No branch leads to the second commit any more, and the file differs.
    repo.git(&["reset", "-q", "--hard", "base"]);
    repo.write("rewritten\n");
    assert_ne!(repo.commit("rewritten"), after);
    repo.write("local again\n");

    // Other comparisons take the place of this one. Its list still reads on,
    // and what it gives opens the files of the same two commits.
    let key = first["comparison"].as_str().unwrap();
    let session = Session::of(&bridge.native.owner);
    session.crowd_out(key);
    assert_eq!(code(&bridge, "diff", open.clone()), "denied");
    let rest = call(&bridge, "more", json!({"cursor":first["next"]}));
    let same = call(&bridge, "diff", json!({"comparison":rest["comparison"],"index":0}));
    assert_eq!(
        (&same["blocks"], &same["snapshot"]),
        (&shown["blocks"], &shown["snapshot"])
    );

    let (mut part, mut files) = (first.clone(), vec![]);
    loop {
        assert!(part.to_string().len() <= 16 * 1024);
        files.extend(part["files"].as_array().unwrap().clone());
        if part["next"].is_null() {
            break;
        }
        part = call(&bridge, "more", json!({"cursor":part["next"]}));
        assert_eq!(part["snapshot"], first["snapshot"]);
    }
    assert_eq!((files.len(), &first["total"]), (151, &json!(151)));
    assert!(files.iter().enumerate().all(|(n, row)| row["index"] == n));

    // More files than there are keys. The first one opens again.
    for index in 1..66 {
        let other = json!({"comparison":first["comparison"],"index":index});
        assert_eq!(call(&bridge, "diff", other)["diff"], "blocks");
    }
    let gone = json!({"file":shown["file"],"side":"after","first":0,"end":1});
    assert_eq!(code(&bridge, "lines", gone), "denied");
    let again = call(&bridge, "diff", open);
    assert_eq!(
        (&again["blocks"], &again["snapshot"]),
        (&shown["blocks"], &shown["snapshot"])
    );
    let out = json!({"comparison":first["comparison"],"index":151});
    assert_eq!(code(&bridge, "diff", out), "invalid");

    let note = json!({"side":"after","first":0,"end":1,"body":"why?","key":"note"});
    assert_eq!(code(&bridge, "create", with(&first, note.clone())), "invalid");
    // A shown file needs its list no more, for the comment or for a retry.
    session.list_no_more();
    let draft = call(&bridge, "create", with(&again, note.clone()))["result"]["draft"].clone();
    assert_eq!(draft["anchor"]["quote"], "after\n");
    let retry = call(&bridge, "create", with(&again, note));
    assert_eq!(retry["result"]["draft"]["message"], draft["message"]);
    let uid = &draft["message"]["reviewUid"];
    let listed = call(&bridge, "drafts", json!({"file":first["comparison"]}));
    assert_eq!(listed["result"]["items"][0]["message"], draft["message"]);
    let publish = json!({"review":uid,"round":1,"selected":one(&draft["message"]),"key":"publish"});
    let sent = call(&bridge, "publish", with(&first, publish));
    assert_eq!(sent["result"]["kind"], "publication", "{sent}");

    // Another assignment has the published round, not the keys of this one.
    let owner = &bridge.native.owner;
    assert!(owner.replace(host.page(), 2, vec![]));
    let late = line("more", json!({"cursor":first["next"]})).to_string();
    let refused = bridge.review_test_line(late, || "live".into());
    assert!(refused.get("error").is_some());
    drop((host, bridge));
    let (_host, bridge) = setup(temp.path(), &repo.dir, OTHER);
    assert_eq!(
        code(&bridge, "compare", json!({"comparison":first["comparison"]})),
        "denied"
    );
    let round = json!({"review":uid,"round":1});
    let found = call(&bridge, "compare", round.clone());
    assert_eq!(
        (&found["source"], &found["snapshot"]),
        (&first["source"], &first["snapshot"])
    );
    let reply = json!({"review":uid,"round":1,"thread":draft["threadId"],"body":"so","key":"reply"});
    let reply = call(&bridge, "reply", with(&found, reply));
    assert_eq!(reply["version"], 1, "{reply}");
    assert_eq!(code(&bridge, "compare", json!({"review":uid,"round":2})), "missing");

    // The discussion goes on without a look through the changed files, which
    // can no longer be listed here.
    let lose = |id: &str| {
        let (dir, name) = id.split_at(2);
        fs::remove_file(repo.dir.join(".git/objects").join(dir).join(name)).unwrap();
    };
    lose(&repo.git(&["rev-parse", &format!("{after}^{{tree}}")]));
    let threads = with(&found, json!({"review":uid,"page":"threads"}));
    assert_eq!(call(&bridge, "review", threads)["result"]["kind"], "review");
    let more = json!({"review":uid,"round":1,"thread":draft["threadId"],"body":"more","key":"more"});
    let more = call(&bridge, "reply", with(&found, more));
    assert_eq!(more["version"], 1, "{more}");

    // A lost commit is named. Nothing in the checkout takes its place.
    lose(&after);
    let lost = call(&bridge, "compare", round);
    assert_eq!(
        (&lost["comparison"], &lost["reason"], &lost["source"]),
        (&Value::Null, &json!("commitMissing"), &first["source"])
    );
    // Its quote stays, for any reader of this checkout.
    let now = call(&bridge, "compare", json!({"base":"refs/heads/base"}));
    let threads = with(&now, json!({"review":uid,"page":"threads"}));
    let threads = call(&bridge, "review", threads);
    let root = &threads["result"]["items"]["rows"][0]["root"]["revision"];
    assert_eq!(root["anchor"]["quote"], "after\n", "{threads}");
}

#[test]
fn a_session_without_its_seat_can_list_nothing_more() {
    let temp = tempfile::tempdir().unwrap();
    let repo = Repo::new(temp.path(), 0);
    let (host, bridge) = setup(temp.path(), &repo.dir, FIRST);
    let first = call(&bridge, "compare", json!({"base":"refs/heads/base"}));
    assert_eq!(first["total"], 1);
    // As a call that still runs would hold it.
    let session = Session::of(&bridge.native.owner);
    assert!(bridge.native.owner.replace(host.page(), 2, vec![]));
    assert!(session.lists_no_more());
}

#[test]
fn a_base_or_a_source_that_cannot_be_compared_is_named() {
    let temp = tempfile::tempdir().unwrap();
    let repo = Repo::new(temp.path(), 0);
    let after = repo.git(&["rev-parse", "HEAD"]);
    repo.git(&["update-ref", "refs/remotes/origin/main", "base"]);
    repo.git(&["symbolic-ref", "refs/remotes/origin/HEAD", "refs/remotes/origin/main"]);
    let orphan = repo.git(&["commit-tree", "HEAD^{tree}", "-m", "orphan"]);
    repo.git(&["branch", "orphan", &orphan]);
    repo.write("local\n");
    let (_host, bridge) = setup(temp.path(), &repo.dir, FIRST);
    let reason = |base: &str| call(&bridge, "compare", json!({"base":base}))["reason"].clone();
    assert_eq!(reason("base"), "baseMissing");
    assert_eq!(reason(&"1".repeat(40)), "baseMissing");
    assert_eq!(reason("refs/heads/orphan"), "noCommonBase");
    let alias = call(&bridge, "compare", json!({"base":"refs/remotes/origin/HEAD"}));
    assert_eq!(alias["source"]["base"]["reference"], "refs/remotes/origin/main");
    let commit = call(&bridge, "compare", json!({"base":repo.git(&["rev-parse", "base"])}));
    assert_eq!(commit["source"]["base"]["reference"], Value::Null);
    assert_eq!(commit["source"]["after"], json!(after));

    // A round on local files has no commits to open.
    let changes = call(&bridge, "changes", json!({}));
    let file = call(
        &bridge,
        "diff",
        json!({"version":changes["version"],"index":0,"view":"working"}),
    );
    let note = json!({"side":"after","first":0,"end":1,"body":"local","key":"note"});
    let draft = call(&bridge, "create", with(&file, note))["result"]["draft"].clone();
    let uid = &draft["message"]["reviewUid"];
    let publish = json!({"review":uid,"round":1,"selected":one(&draft["message"]),"key":"publish"});
    call(&bridge, "publish", with(&file, publish));
    let local = call(&bridge, "compare", json!({"review":uid,"round":1}));
    assert_eq!((&local["comparison"], &local["reason"]), (&Value::Null, &json!("notCommits")));
}

#[tokio::test]
async fn an_implementer_presents_a_committed_fix_from_a_clean_checkout() {
    let temp = tempfile::tempdir().unwrap();
    let repo = Repo::new(temp.path(), 1);
    let (host, bridge) = setup(temp.path(), &repo.dir, FIRST);
    let (git, owner, key) = pinned::select(&host, temp.path()).await;
    let page = |scope, snapshot: &Value, action| page(&host, &repo, scope, 0, snapshot, action);
    let scope = || git.review_access(owner.clone(), key.clone());
    let user = scope().await.unwrap();
    let start = page(user, &Value::Null, json!({"kind":"list","before":null}));
    let first = call(&bridge, "compare", json!({"base":"refs/heads/base"}));
    assert_eq!(first["snapshot"], start["snapshot"], "one comparison for the page and the agent");

    let file = call(&bridge, "diff", json!({"comparison":first["comparison"],"index":0}));
    let note = json!({"side":"after","first":0,"end":1,"body":"fix this","key":"n"});
    let draft = call(&bridge, "create", with(&file, note))["result"]["draft"].clone();
    let uid = &draft["message"]["reviewUid"];
    let publish = json!({"review":uid,"round":1,"key":"p","selected":one(&draft["message"])});
    let sent = call(&bridge, "publish", with(&first, publish));
    assert_eq!(sent["result"]["kind"], "publication");
    let assign = |epoch: &Value, who: Value| {
        json!({"kind":"assign","current":{"reviewUid":uid,"number":1},
            "expectedEpoch":epoch,"assignmentUuid":who})
    };
    let user = scope().await.unwrap();
    let assigned = page(user, &start["snapshot"], assign(&Value::Null, json!(FIRST)));
    let old = &assigned["result"]["assignment"]["epoch"];
    let user = scope().await.unwrap();
    let revoked = page(user, &start["snapshot"], assign(old, Value::Null));
    let user = scope().await.unwrap();
    let none = &revoked["result"]["assignment"]["epoch"];
    let assigned = page(user, &start["snapshot"], assign(none, json!(FIRST)));
    let epoch = &assigned["result"]["assignment"]["epoch"];

    repo.write("fixed\n");
    let fixed = repo.commit("address the review");
    assert_eq!(repo.git(&["status", "--porcelain"]), "");
    let round = call(&bridge, "compare", json!({"review":uid,"round":1}));
    assert_eq!(round["snapshot"], start["snapshot"]);
    let base = &round["source"]["base"]["reference"];
    let next = call(&bridge, "compare", json!({"base":base}));
    assert_eq!(next["source"]["after"], json!(fixed));
    let present = |epoch: &Value| json!({"review":uid,"round":1,"assignmentEpoch":epoch,"key":"next"});
    // The code of round one is not news, and an earlier grant stays void.
    assert_eq!(code(&bridge, "present", with(&round, present(epoch))), "conflict");
    let void = line("present", with(&next, present(old))).to_string();
    let void = bridge.review_test_line(void, || "live".into());
    assert!(void.get("error").is_some(), "{void}");

    repo.write("fixed again\n");
    repo.commit("one more");
    assert_eq!(code(&bridge, "present", with(&next, present(epoch))), "conflict");
    let next = call(&bridge, "compare", json!({"base":base}));
    let shown = call(&bridge, "present", with(&next, present(epoch)));
    assert_eq!(shown["result"]["current"]["number"], 2, "{shown}");
    let ready = json!({"review":uid,"round":2,"thread":draft["threadId"],"version":0,
        "action":"ready","assignmentEpoch":epoch,"key":"ready"});
    let ready = call(&bridge, "transition", with(&next, ready));
    assert_eq!(ready["result"]["kind"], "decision", "{ready}");

    let user = scope().await.unwrap();
    let threads = json!({"kind":"review","reviewUid":uid,"page":{"kind":"threads","after":0}});
    let seen = page(user, &next["snapshot"], threads);
    let thread = &seen["result"]["items"]["rows"][0];
    assert_eq!(thread["status"], "ready", "{seen}");
    assert_eq!(thread["root"]["revision"]["anchor"]["quote"], "after\n");

    // Both refs move. The page can still open and decide on the exact
    // published code, with the original writer preserved.
    repo.write("later\n");
    let head = repo.commit("another change");
    repo.git(&["branch", "-f", "base", &head]);
    let recorded = review::recorded::run;
    let deliver = review::recorded::deliver;
    let user = scope().await.unwrap();
    let run = |query| {
        let query = serde_json::from_value(query).unwrap();
        recorded(&host.db, &user, key.clone(), host.page(), deadline(), query)
    };
    let ask = |query| {
        let completion = run(query)?;
        deliver(&host.db, &user, host.page(), deadline(), completion)
            .map(|body| serde_json::to_value(body).unwrap())
    };
    let current = &shown["result"]["current"];
    let open = |current: &Value, attempt| json!({"kind":"open","version":"later",
        "current":current,"attempt":attempt});
    assert_eq!(
        ask(open(&json!({"reviewUid":uid,"number":1}), 1)),
        Err(Failure::Conflict)
    );
    let opened = ask(open(current, 2)).unwrap();
    assert_eq!(opened["snapshot"], next["snapshot"]);
    assert_eq!(opened["range"]["parent"], next["source"]["before"]);
    assert_eq!(opened["range"]["commit"], next["source"]["after"]);
    let compare = |attempt| json!({"kind":"compare","version":"later",
        "selection":opened["selection"],"index":0,"attempt":attempt});
    assert_eq!(ask(compare(3)).unwrap()["after"]["content"]["text"], "fixed again\n");
    let review = |action| json!({"kind":"review","version":"later",
        "selection":opened["selection"],"snapshot":opened["snapshot"],"action":action});
    let threads = review(json!({"kind":"review","reviewUid":uid,"page":{"kind":"threads","after":0}}));
    let ready = ask(threads.clone()).unwrap();
    let thread = &ready["result"]["items"]["rows"][0];
    assert_eq!(thread["canDecide"], true);
    assert_eq!(thread["root"]["author"]["kind"], "agent");
    assert_eq!(ask(review(json!({"kind":"list"}))), Err(Failure::Denied));
    assert_eq!(ask(review(json!({"kind":"present","current":current,"key":"forbidden"}))),
        Err(Failure::Denied));
    let accept = review(json!({"kind":"transition","current":current,"threadId":draft["threadId"],
        "expectedVersion":thread["version"],"action":{"kind":"accept"},"key":"accept"}));
    let accepted = ask(accept.clone()).unwrap();
    assert_eq!(accepted["result"]["decision"]["author"]["kind"], "user");
    assert_eq!(accepted["result"]["decision"]["current"], *current);
    assert_eq!(accepted, ask(accept).unwrap());
    assert_eq!(repo.git(&["rev-parse","HEAD"]), head);

    let pending = run(threads).unwrap();
    let old = next["source"]["after"].as_str().unwrap();
    let (fanout, name) = old.split_at(2);
    fs::remove_file(repo.dir.join(".git/objects").join(fanout).join(name)).unwrap();
    assert_eq!(ask(open(current, 4)), Err(Failure::Missing));
    git.revoke(owner);
    assert!(matches!(deliver(&host.db, &user, host.page(), deadline(), pending), Err(Failure::Denied)));
}
