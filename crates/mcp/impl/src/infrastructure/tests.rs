use super::*;

pub(super) mod http;
mod authorized;

/// Shell: hold until the test writes `ready`. The loop reads no stdin, so it
/// would not see a test that failed or was killed: it ends with its parent.
const UNTIL_READY: &str =
    "while [ ! -f ready ]; do kill -0 $PPID 2>/dev/null || exit; sleep 0.02; done;";

fn entry(shared: bool, tag: &str) -> Definition {
    server("memory", shared, tag)
}

fn server(name: &str, shared: bool, tag: &str) -> Definition {
    // Each process returns a stable session identity like a stateful MCP.
    let script = r#"
while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -nE 's/.*"id":([0-9]+).*/\1/p')
  [ -n "$id" ] || continue
  case "$line" in
    *server/discover*) echo "{\"jsonrpc\":\"2.0\",\"id\":$id,\"error\":{\"code\":-32601,\"message\":\"unknown\"}}"; continue;;
    *initialize*) result='{"protocolVersion":"2025-06-18","capabilities":{"tools":{}},"serverInfo":{"name":"fixture","version":"1"}}';;
    *tools/list*) result='{"tools":[{"name":"identity","inputSchema":{"type":"object"}}]}';;
    *tools/call*) result="{\"content\":[{\"type\":\"text\",\"text\":\"$TAG-$$\"}]}";;
    *) continue;;
  esac
  echo "{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":$result}"
done"#;
    serde_json::from_value(
        json!({"name":name,"transport":"stdio","command":"/bin/sh",
        "args":["-c",script],"env":{"TAG":tag},"shareConnection":shared}),
    )
    .unwrap()
}

/// The same server, introducing itself to the model.
fn introduced(shared: bool, instructions: &str) -> Definition {
    let mut def = entry(shared, "one");
    if let Target::Stdio { args, .. } = &mut def.target {
        let field = format!(r#""instructions":"{instructions}","serverInfo""#);
        args[1] = args[1].replace(r#""serverInfo""#, &field);
    }
    def
}

async fn initialize(pool: &Connections, token: &str) -> Result<Value, Failure> {
    let params = json!({"protocolVersion":"2025-11-25"});
    pool.request(token, "memory", "initialize", params).await
}

async fn identity(pool: &Connections, token: &str) -> String {
    pool.request(
        token,
        "memory",
        "tools/call",
        json!({"name":"identity","arguments":{}}),
    )
    .await
    .unwrap()["content"][0]["text"]
        .as_str()
        .unwrap()
        .into()
}

#[tokio::test]
async fn separate_by_default_and_shared_only_for_the_same_entry_and_configuration() {
    let dir = tempfile::tempdir().unwrap();
    let cwd = dir.path().to_str().unwrap();
    let pool = Connections::new("test-host");
    let a = pool
        .attach("a", cwd, vec![entry(true, "one")])
        .unwrap();
    let b = pool
        .attach("b", cwd, vec![entry(true, "one")])
        .unwrap();
    let _c = pool
        .attach("c", cwd, vec![entry(false, "one")])
        .unwrap();
    let _d = pool
        .attach("d", cwd, vec![entry(false, "one")])
        .unwrap();
    let _e = pool
        .attach("e", cwd, vec![entry(true, "two")])
        .unwrap();
    let mut scoped = entry(true, "one");
    scoped.workspace = Some("private".into());
    let _f = pool.attach("f", cwd, vec![scoped]).unwrap();
    let _g = pool
        .attach("g", "/", vec![entry(true, "one")])
        .unwrap();
    let (first, second) = tokio::join!(identity(&pool, "a"), identity(&pool, "b"));
    assert_eq!(first, second);
    assert!(first.starts_with("one-"));
    let private = identity(&pool, "c").await;
    assert_ne!(private, first);
    assert_ne!(private, identity(&pool, "d").await);
    assert_eq!(private, identity(&pool, "c").await);
    assert!(identity(&pool, "e").await.starts_with("two-"));
    assert_ne!(identity(&pool, "f").await, first);
    assert_ne!(identity(&pool, "g").await, first);
    assert!(pool.attach("a", cwd, vec![]).is_err());
    assert!(pool
        .request("b", "unknown", "tools/list", json!({}))
        .await
        .is_err());
    // A replacement always gets a fresh ID. Check the original slot
    // directly so a leaked client cannot hide behind that fresh ID.
    let original = {
        let pool = pool.pool.lock().unwrap();
        let (_, binding) = pool.state.resolve("a", "memory").unwrap();
        Arc::downgrade(&pool.clients[&binding.id])
    };
    drop(a);
    assert!(original.upgrade().is_some());
    assert!(pool
        .request("a", "memory", "tools/list", json!({}))
        .await
        .is_err());
    assert_eq!(identity(&pool, "b").await, first);
    assert_eq!(
        pool.request("b", "memory", "tools/list", json!({}))
            .await
            .unwrap()["tools"][0]["name"],
        "identity"
    );
    drop(b);
    assert!(original.upgrade().is_none());
    let _next = pool
        .attach("next", cwd, vec![entry(true, "one")])
        .unwrap();
    assert_ne!(identity(&pool, "next").await, first);
}

#[tokio::test]
async fn every_terminal_gets_the_instructions_of_the_server_it_shares() {
    let dir = tempfile::tempdir().unwrap();
    let cwd = dir.path().to_str().unwrap();
    let pool = Connections::new("test-host");
    let def = || introduced(true, "Ask me about zebras.");
    let _a = pool.attach("a", cwd, vec![def()]).unwrap();
    let _b = pool.attach("b", cwd, vec![def()]).unwrap();
    let _silent = pool
        .attach("c", cwd, vec![entry(true, "one")])
        .unwrap();
    let expected = json!({
        "protocolVersion": "2025-11-25",
        "capabilities": {"tools": {}},
        "serverInfo": {"name": "memory", "version": "test-host"},
        "instructions": "Ask me about zebras.",
    });
    let (first, second) = tokio::join!(initialize(&pool, "a"), initialize(&pool, "b"));
    assert_eq!(first.unwrap(), expected);
    assert_eq!(second.unwrap(), expected);
    assert_eq!(identity(&pool, "a").await, identity(&pool, "b").await);
    let silent = initialize(&pool, "c").await.unwrap();
    assert!(silent.get("instructions").is_none(), "{silent}");
}

#[tokio::test]
async fn a_server_that_does_not_open_fails_the_handshake() {
    let dir = tempfile::tempdir().unwrap();
    let cwd = dir.path().to_str().unwrap();
    let pool = Connections::new("test-host");
    let broken = |program: &str, script: &str| {
        let mut def = entry(true, "one");
        if let Target::Stdio { command, args, .. } = &mut def.target {
            *command = program.into();
            args[1] = script.into();
        }
        def
    };
    let missing = dir.path().join("missing");
    let missing = broken(missing.to_str().unwrap(), "");
    let _a = pool.attach("a", cwd, vec![missing]).unwrap();
    let _b = pool
        .attach("b", cwd, vec![broken("/bin/sh", "exit 1")])
        .unwrap();
    assert_eq!(initialize(&pool, "a").await, Err(Failure::Launch));
    assert_eq!(initialize(&pool, "b").await, Err(Failure::Initialize));
}

#[tokio::test]
async fn closing_a_terminal_during_initialize_cancels_only_its_request() {
    let dir = tempfile::tempdir().unwrap();
    let cwd = dir.path().to_str().unwrap();
    let pool = Connections::new("test-host");
    let delayed = || {
        let mut def = entry(true, "active");
        if let Target::Stdio { args, .. } = &mut def.target {
            args[1] = args[1]
                .replace(
                    "*initialize*)",
                    &format!("*initialize*) touch starting; {UNTIL_READY}"),
                )
                .replace("*tools/call*)", "*tools/call*) echo called >> calls;");
        }
        def
    };
    let _a = pool.attach("a", cwd, vec![delayed()]).unwrap();
    let b = pool
        .attach("b", cwd, vec![delayed()])
        .unwrap();
    let client = pool.clone();
    let first = tokio::spawn(async move { identity(&client, "a").await });
    timeout(Duration::from_secs(8), async {
        while !dir.path().join("starting").exists() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();

    let pending = pool.request(
        "b",
        "memory",
        "tools/call",
        json!({"name":"identity","arguments":{}}),
    );
    let handshake = initialize(&pool, "b");
    tokio::pin!(pending, handshake);
    assert!(timeout(Duration::from_millis(50), &mut pending)
        .await
        .is_err());
    assert!(timeout(Duration::from_millis(50), &mut handshake)
        .await
        .is_err());
    drop(b);
    let _replacement = pool.attach("b", cwd, vec![]).unwrap();
    assert_eq!(
        timeout(Duration::from_secs(1), pending).await.unwrap(),
        Err(Failure::Closed)
    );
    assert_eq!(
        timeout(Duration::from_secs(1), handshake).await.unwrap(),
        Err(Failure::Closed)
    );
    std::fs::write(dir.path().join("ready"), "").unwrap();
    assert!(first.await.unwrap().starts_with("active-"));
    assert_eq!(
        std::fs::read_to_string(dir.path().join("calls")).unwrap(),
        "called\n"
    );
}

/// A server of this name, tagged with it, its shell script changed.
fn named(name: &str, script: impl Fn(&str) -> String) -> Definition {
    let mut def = server(name, false, name);
    if let Target::Stdio { args, .. } = &mut def.target {
        args[1] = script(&args[1]);
    }
    def
}

async fn joined_names(pool: &Connections, token: &str) -> Vec<String> {
    let list = pool.request_joined(token, "tools/list", json!({})).await.unwrap();
    let tools = list["tools"].as_array().unwrap();
    tools.iter().map(|tool| tool["name"].as_str().unwrap().to_owned()).collect()
}

async fn joined_call(pool: &Connections, token: &str, name: &str) -> Result<Value, Failure> {
    pool.request_joined(token, "tools/call", json!({"name": name, "arguments": {}})).await
}

#[tokio::test]
async fn joined_servers_answer_as_one_and_each_call_reaches_its_own() {
    let dir = tempfile::tempdir().unwrap();
    let cwd = dir.path().to_str().unwrap();
    let pool = Connections::new("test-host");
    let plain = |script: &str| script.to_owned();
    // Another terminal's server of the same name is another server.
    let _a = pool.attach("a", cwd, vec![named("one", plain), named("one_two", plain)]).unwrap();
    let mut other = named("one", plain);
    if let Target::Stdio { env, .. } = &mut other.target {
        env.insert("TAG".into(), "theirs".into());
    }
    let _b = pool.attach("b", cwd, vec![other]).unwrap();

    let intro = pool.request_joined("a", "initialize", json!({"protocolVersion": "2025-11-25"})).await;
    assert_eq!(
        intro.unwrap(),
        json!({
            "protocolVersion": "2025-11-25",
            "capabilities": {"tools": {}},
            "serverInfo": {"name": "library", "version": "test-host"},
        })
    );
    assert_eq!(joined_names(&pool, "a").await, ["one.identity", "one_two.identity"]);
    assert_eq!(joined_names(&pool, "b").await, ["one.identity"]);
    for (token, name, tag) in [
        ("a", "one.identity", "one-"),
        ("a", "one_two.identity", "one_two-"),
        ("b", "one.identity", "theirs-"),
    ] {
        let answer = joined_call(&pool, token, name).await.unwrap();
        let text = answer["content"][0]["text"].as_str().unwrap();
        assert!(text.starts_with(tag), "{token} {name}: {text}");
    }
    assert_eq!(joined_call(&pool, "b", "one_two.identity").await, Err(Failure::Unavailable));
    assert_eq!(joined_call(&pool, "a", "identity").await, Err(Failure::InvalidRequest));
    assert_eq!(pool.request_joined("a", "resources/list", json!({})).await, Err(Failure::Unsupported));
    assert_eq!(pool.request_joined("gone", "tools/list", json!({})).await, Err(Failure::Closed));
}

#[tokio::test]
async fn a_failed_or_slow_server_costs_the_joined_list_only_itself_and_goes_on_starting() {
    let dir = tempfile::tempdir().unwrap();
    let cwd = dir.path().to_str().unwrap();
    let pool = Connections::new("test-host");
    let slow = |script: &str| {
        script.replace(
            "*initialize*)",
            &format!("*initialize*) echo started >> starts; {UNTIL_READY}"),
        )
    };
    let servers = vec![
        named("broken", |_| "exit 1".into()),
        named("good", str::to_owned),
        named("slow", slow),
    ];
    let lease = pool.attach("a", cwd, servers).unwrap();
    let asked = Instant::now();
    assert_eq!(joined_names(&pool, "a").await, ["good.identity"]);
    assert!(asked.elapsed() < JOINED_LIST + Duration::from_millis(500), "{:?}", asked.elapsed());

    std::fs::write(dir.path().join("ready"), "").unwrap();
    assert_eq!(joined_names(&pool, "a").await, ["good.identity", "slow.identity"]);
    let starts = std::fs::read_to_string(dir.path().join("starts")).unwrap();
    assert_eq!(starts, "started\n", "the start the first list gave up on was kept");

    drop(lease);
    assert_eq!(joined_call(&pool, "a", "good.identity").await, Err(Failure::Closed));
}

#[tokio::test]
async fn closing_a_terminal_ends_its_joined_list_at_once() {
    let dir = tempfile::tempdir().unwrap();
    let pool = Connections::new("test-host");
    let hung = named("hung", |_| "touch starting; sleep 60".into());
    let lease = pool.attach("a", dir.path().to_str().unwrap(), vec![hung]).unwrap();
    let client = pool.clone();
    let list = tokio::spawn(async move { client.request_joined("a", "tools/list", json!({})).await });
    timeout(Duration::from_secs(4), async {
        while !dir.path().join("starting").exists() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    drop(lease);
    let ended = timeout(Duration::from_secs(1), list).await.expect("ends with the terminal").unwrap();
    assert_eq!(ended, Err(Failure::Closed));
}

/// The pids `script` wrote to `file`, once `count` of them are there.
async fn pids_in(file: &std::path::Path, count: usize) -> Vec<String> {
    timeout(Duration::from_secs(8), async {
        loop {
            let said = std::fs::read_to_string(file).unwrap_or_default();
            if said.lines().count() == count {
                return said.lines().map(str::to_owned).collect();
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("the servers wrote their pids")
}

fn lives(pid: &str) -> bool {
    let mut look = std::process::Command::new("/bin/kill");
    look.args(["-0", pid]).stderr(std::process::Stdio::null());
    look.status().unwrap().success()
}

#[tokio::test]
async fn a_server_that_outlives_its_stdin_is_stopped_with_what_it_started() {
    let dir = tempfile::tempdir().unwrap();
    let cwd = dir.path().to_str().unwrap();
    let pool = Connections::new("test-host");
    // Neither ends as its stdin closes. One is connected, the other never
    // answers the handshake.
    let pids = "sleep 60 & echo $! >> pids; echo $$ >> pids;";
    let open = named("open", |script| format!("{pids}{script}\nwait"));
    let stuck = named("stuck", |_| format!("{pids} wait"));
    let lease = pool.attach("a", cwd, vec![open, stuck]).unwrap();
    let params = json!({"name":"identity","arguments":{}});
    pool.request("a", "open", "tools/call", params).await.unwrap();
    let client = pool.clone();
    let starting =
        tokio::spawn(async move { client.request("a", "stuck", "tools/list", json!({})).await });
    let pids = pids_in(&dir.path().join("pids"), 4).await;
    assert!(pids.iter().all(|pid| lives(pid)));

    drop(lease);
    assert_eq!(starting.await.unwrap(), Err(Failure::Closed));
    let stopped = timeout(Duration::from_secs(8), async {
        while pids.iter().any(|pid| lives(pid)) {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    });
    stopped.await.expect("a server or its child outlived the connection");
}

/// Once a pid is gone its connection's end has been seen: only then is the
/// process waited for.
async fn gone(pid: &str) {
    let gone = timeout(Duration::from_secs(8), async {
        while lives(pid) {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    });
    gone.await.expect("the server ended");
}

#[tokio::test]
async fn a_server_that_ended_is_started_again_for_every_terminal_that_shares_it() {
    let dir = tempfile::tempdir().unwrap();
    let cwd = dir.path().to_str().unwrap();
    let pool = Connections::new("test-host");
    let _a = pool.attach("a", cwd, vec![entry(true, "one")]).unwrap();
    let _b = pool.attach("b", cwd, vec![entry(true, "one")]).unwrap();
    let first = identity(&pool, "a").await;
    let pid = first.strip_prefix("one-").unwrap();
    let mut kill = std::process::Command::new("/bin/kill");
    assert!(kill.args(["-9", pid]).status().unwrap().success());
    gone(pid).await;

    initialize(&pool, "a").await.expect("a reconnect opens it");
    let list = pool.request("a", "memory", "tools/list", json!({})).await.unwrap();
    assert_eq!(list["tools"][0]["name"], "identity");
    let second = identity(&pool, "b").await;
    assert_ne!(second, first);
    assert_eq!(second, identity(&pool, "a").await, "one new process for both");
}

/// Every line this process logged. Tests run at once: look for a name only
/// one of them uses.
pub(super) fn logged() -> &'static Mutex<Vec<String>> {
    struct Lines(Mutex<Vec<String>>);
    impl log::Log for Lines {
        fn enabled(&self, _: &log::Metadata) -> bool {
            true
        }
        fn log(&self, record: &log::Record) {
            self.0.lock().unwrap().push(format!("{} {}", record.level(), record.args()));
        }
        fn flush(&self) {}
    }
    static LINES: Lines = Lines(Mutex::new(Vec::new()));
    static SET: std::sync::Once = std::sync::Once::new();
    SET.call_once(|| {
        log::set_logger(&LINES).unwrap();
        log::set_max_level(log::LevelFilter::Info);
    });
    &LINES.0
}

async fn logged_line(all_of: &[&str]) -> String {
    let find = || {
        let lines = logged().lock().unwrap();
        lines.iter().find(|line| all_of.iter().all(|part| line.contains(part))).cloned()
    };
    let line = timeout(Duration::from_secs(8), async {
        loop {
            if let Some(line) = find() {
                return line;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    });
    line.await.unwrap_or_else(|_| panic!("no line with {all_of:?} in {:?}", logged().lock().unwrap()))
}

#[tokio::test]
async fn a_server_that_ends_during_a_call_fails_it_as_lost_and_the_log_says_why() {
    logged();
    let dir = tempfile::tempdir().unwrap();
    let pool = Connections::new("test-host");
    let brittle = named("brittle", |script| {
        script.replace("*tools/call*)", "*tools/call*) echo out of luck >&2; exit 7;")
    });
    let quiet = named("quiet", |script| format!("echo private >&2; {script}"));
    let lease = pool.attach("a", dir.path().to_str().unwrap(), vec![brittle, quiet]).unwrap();
    let params = json!({"name":"identity","arguments":{}});
    let call = pool.request("a", "brittle", "tools/call", params).await;
    assert_eq!(call, Err(Failure::Lost));
    logged_line(&["INFO", "brittle", "started"]).await;
    logged_line(&["WARN", "brittle", "exit status: 7", "out of luck"]).await;
    logged_line(&["WARN", "brittle", "Lost"]).await;
    pool.request("a", "brittle", "tools/list", json!({})).await.expect("started again");

    // One KeepDeck lets go of is no fault, and what it said stays its own.
    pool.request("a", "quiet", "tools/list", json!({})).await.unwrap();
    drop(lease);
    let line = logged_line(&["INFO", "quiet", "closed", "exit status: 0"]).await;
    assert!(!line.contains("private"), "{line}");
}

#[tokio::test]
async fn a_restart_ends_a_stuck_call_and_gives_every_terminal_one_new_server() {
    let dir = tempfile::tempdir().unwrap();
    let cwd = dir.path().to_str().unwrap();
    let pool = Connections::new("test-host");
    // Stuck in its first call for good; it does not end with its stdin.
    let stuck = || {
        let mut def = entry(true, "one");
        if let Target::Stdio { args, .. } = &mut def.target {
            let call = "*tools/call*) if mkdir stuck 2>/dev/null; then echo $$ > pid; sleep 60; fi;";
            args[1] = args[1].replace("*tools/call*)", call);
        }
        def
    };
    let mut elsewhere = entry(true, "one");
    elsewhere.workspace = Some("private".into());
    let _a = pool.attach("a", cwd, vec![stuck()]).unwrap();
    let _b = pool.attach("b", cwd, vec![stuck()]).unwrap();
    let _c = pool.attach("c", cwd, vec![elsewhere]).unwrap();
    assert_eq!(pool.restart("memory", None).await, Ok(0), "none was asked for yet");
    let other = identity(&pool, "c").await;

    let client = pool.clone();
    let params = json!({"name":"identity","arguments":{}});
    let call =
        tokio::spawn(async move { client.request("a", "memory", "tools/call", params).await });
    let old = pids_in(&dir.path().join("pid"), 1).await.remove(0);
    assert_eq!(pool.restart("memory", None).await, Ok(1), "both share one");
    assert!(!lives(&old), "the old one is gone before the new one starts");
    assert_eq!(call.await.unwrap(), Err(Failure::Lost));
    let new = identity(&pool, "a").await;
    assert_ne!(new, format!("one-{old}"));
    assert_eq!(new, identity(&pool, "b").await);
    assert_eq!(other, identity(&pool, "c").await, "another workspace's is another server");
}

#[tokio::test]
async fn a_server_that_ended_is_started_again_though_its_child_holds_the_pipes() {
    let dir = tempfile::tempdir().unwrap();
    let pool = Connections::new("test-host");
    let survived = named("survived", |script| {
        let script = script.replace(
            "*tools/call*)",
            "*tools/call*) if mkdir once 2>/dev/null; then kill -9 $$; fi;",
        );
        format!("exec 3<&0; sleep 60 <&3 & echo $! >> pids; {script}")
    });
    let _a = pool.attach("a", dir.path().to_str().unwrap(), vec![survived]).unwrap();
    let call = || {
        let params = json!({"name":"identity","arguments":{}});
        timeout(Duration::from_secs(8), pool.request("a", "survived", "tools/call", params))
    };
    assert_eq!(call().await.expect("does not hang"), Err(Failure::Lost));
    call().await.expect("does not hang").expect("started again");
    let child = pids_in(&dir.path().join("pids"), 2).await.remove(0);
    assert!(!lives(&child), "what the first server left went with it");
}

#[tokio::test]
async fn a_server_let_go_during_its_handshake_is_not_logged_as_one_that_ended() {
    logged();
    let dir = tempfile::tempdir().unwrap();
    let pool = Connections::new("test-host");
    let early = named("early", |_| format!("echo private >&2; touch starting; {UNTIL_READY}"));
    let lease = pool.attach("a", dir.path().to_str().unwrap(), vec![early]).unwrap();
    let client = pool.clone();
    let list = tokio::spawn(async move { client.request("a", "early", "tools/list", json!({})).await });
    timeout(Duration::from_secs(8), async {
        while !dir.path().join("starting").exists() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    drop(lease);
    assert_eq!(list.await.unwrap(), Err(Failure::Closed));
    let line = logged_line(&["early", "pid", "signal"]).await;
    assert!(line.starts_with("INFO") && line.contains("closed"), "{line}");
}

#[tokio::test]
async fn the_log_says_why_a_server_did_not_start_and_names_its_secrets_without_showing_them() {
    logged();
    let dir = tempfile::tempdir().unwrap();
    let pool = Connections::new("test-host");
    let mut absent = named("absent", str::to_owned);
    if let Target::Stdio { command, .. } = &mut absent.target {
        *command = dir.path().join("nothing").to_str().unwrap().into();
    }
    // Enough before it that the tail is cut, inside a line and the key in it.
    let mut leaky = named("leaky", |_| {
        "i=0; while [ $i -lt 400 ]; do echo \"$KEY $i\" >&2; i=$((i+1)); done; exit 3".into()
    });
    if let Target::Stdio { env, .. } = &mut leaky.target {
        env.insert("KEY".into(), "tok-12345678".into());
    }
    let _a = pool.attach("a", dir.path().to_str().unwrap(), vec![absent, leaky]).unwrap();
    let list = |server| pool.request("a", server, "tools/list", json!({}));
    assert_eq!(list("absent").await, Err(Failure::Launch));
    logged_line(&["WARN", "absent did not start", "No such file"]).await;
    assert_eq!(list("leaky").await, Err(Failure::Initialize));
    logged_line(&["WARN", "leaky did not initialize"]).await;
    let line = logged_line(&["leaky", "exit status: 3", "<KEY> 399"]).await;
    let (_, said) = line.split_once("stderr: ").unwrap();
    assert!(said.starts_with('…') && !said.contains("5678"), "{said}");
}

#[tokio::test]
async fn a_restart_that_failed_can_be_asked_for_again() {
    let dir = tempfile::tempdir().unwrap();
    let pool = Connections::new("test-host");
    let repaired = named("repaired", |script| format!("[ -e fixed ] || exit 1; {script}"));
    let _a = pool.attach("a", dir.path().to_str().unwrap(), vec![repaired]).unwrap();
    let first = pool.request("a", "repaired", "tools/list", json!({})).await;
    assert_eq!(first, Err(Failure::Initialize));
    assert_eq!(pool.restart("repaired", None).await, Err(Failure::Initialize));
    assert_eq!(pool.restart("repaired", None).await, Err(Failure::Initialize));
    std::fs::write(dir.path().join("fixed"), "").unwrap();
    assert_eq!(pool.restart("repaired", None).await, Ok(1));
}

#[tokio::test]
async fn a_server_given_up_on_during_its_handshake_is_gone_before_the_next_starts() {
    let dir = tempfile::tempdir().unwrap();
    let cwd = dir.path().to_str().unwrap();
    let pool = Connections::new("test-host");
    // The first to start hangs and does not end with its stdin; the next one
    // notes whether it met it.
    let hung = || {
        let mut def = entry(true, "one");
        if let Target::Stdio { args, .. } = &mut def.target {
            args[1] = format!(
                "if mkdir once 2>/dev/null; then echo $$ > pid; sleep 60; fi;
                 kill -0 $(cat pid) 2>/dev/null && touch met; {}",
                args[1]
            );
        }
        def
    };
    let a = pool.attach("a", cwd, vec![hung()]).unwrap();
    let _b = pool.attach("b", cwd, vec![hung()]).unwrap();
    let client = pool.clone();
    let starting = tokio::spawn(async move { initialize(&client, "a").await });
    pids_in(&dir.path().join("pid"), 1).await;
    drop(a);
    assert_eq!(starting.await.unwrap(), Err(Failure::Closed));
    identity(&pool, "b").await;
    assert!(!dir.path().join("met").exists(), "two ran at once");
}

#[tokio::test]
async fn a_server_found_dead_by_a_call_is_logged_as_one_that_ended() {
    logged();
    let dir = tempfile::tempdir().unwrap();
    let pool = Connections::new("test-host");
    // Its child keeps its output open and its input closed, so a call right
    // after its end is the first to notice.
    let sudden = named("sudden", |script| {
        format!("echo last words >&2; sleep 60 </dev/null 2>/dev/null & {script}")
    });
    let _a = pool.attach("a", dir.path().to_str().unwrap(), vec![sudden]).unwrap();
    let params = || json!({"name":"identity","arguments":{}});
    let reply = pool.request("a", "sudden", "tools/call", params()).await.unwrap();
    let pid = reply["content"][0]["text"].as_str().unwrap().strip_prefix("sudden-").unwrap();
    let mut kill = std::process::Command::new("/bin/kill");
    assert!(kill.args(["-9", pid]).status().unwrap().success());
    tokio::time::sleep(Duration::from_millis(5)).await;
    let _ = pool.request("a", "sudden", "tools/call", params()).await;
    let line = logged_line(&["sudden", pid, "signal"]).await;
    assert!(line.starts_with("WARN") && line.contains("last words"), "{line}");
}

#[test]
fn what_the_log_shows_of_a_server_keeps_its_end_and_none_of_its_secrets() {
    let secrets = |env: Value| {
        let target = json!({"transport": "stdio", "command": "", "args": [], "env": env});
        transport::Secrets::of(&serde_json::from_value(target).unwrap())
    };
    let url = "postgres://u:hunter2secret@localhost/db";
    let nested = secrets(json!({"API_HOST": "localhost", "DATABASE_URL": url, "FLAG": "1"}));
    assert_eq!(nested.mask(&format!("1: no {url} at localhost\n")), "1: no <DATABASE_URL> at <API_HOST>");

    let one = secrets(json!({"KEY": "tok-12345678"}));
    for begins in ["345678 x", "tok-12345678 x", "k-12345678tok-12345678 x"] {
        let kept = format!("{begins}{}FATAL reason\n", "y".repeat(40)).into_bytes();
        let said = one.mask_tail(&transport::Tail { kept, cut: true });
        assert!(said.starts_with('…') && said.ends_with("FATAL reason"), "{said}");
        assert!(!said.contains("5678"), "{said}");
    }
}

#[tokio::test]
async fn the_log_tells_an_address_nobody_serves_from_one_that_refuses() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    logged();
    let refusing = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let closed = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = |listener: &tokio::net::TcpListener| listener.local_addr().unwrap().port();
    let remote = |name, port| -> Definition {
        serde_json::from_value(json!({"name": name, "transport": "http",
            "url": format!("http://127.0.0.1:{port}/mcp?key=k3y-in-the-address"),
            "headers": {"x-key": "k3y-in-a-header"}, "bearerToken": "k3y-of-the-bearer"}))
        .unwrap()
    };
    let servers = vec![remote("refusing", port(&refusing)), remote("deserted", port(&closed))];
    drop(closed);
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = refusing.accept().await {
            let _ = stream.read(&mut [0; 4096]).await;
            let reply = "HTTP/1.1 401 Unauthorized\r\ncontent-length: 0\r\nconnection: close\r\n\r\n";
            let _ = stream.write_all(reply.as_bytes()).await;
        }
    });
    let pool = Connections::new("test-host");
    let _a = pool.attach("a", "/", servers).unwrap();
    for name in ["refusing", "deserted"] {
        let list = pool.request("a", name, "tools/list", json!({})).await;
        assert_eq!(list, Err(Failure::HttpInitialize));
    }
    let refused = logged_line(&["refusing did not initialize"]).await;
    let deserted = logged_line(&["deserted did not initialize"]).await;
    assert!(refused.contains("401"), "{refused}");
    assert!(deserted.contains("refused"), "{deserted}");
    assert!(!format!("{refused}{deserted}").contains("k3y"), "{refused}\n{deserted}");
}
