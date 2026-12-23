use super::*;

fn entry(shared: bool, tag: &str) -> Definition {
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
        json!({"name":"memory","transport":"stdio","command":"/bin/sh",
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
        .attach("a", None, cwd, vec![entry(true, "one")])
        .unwrap();
    let b = pool
        .attach("b", None, cwd, vec![entry(true, "one")])
        .unwrap();
    let _c = pool
        .attach("c", None, cwd, vec![entry(false, "one")])
        .unwrap();
    let _d = pool
        .attach("d", None, cwd, vec![entry(false, "one")])
        .unwrap();
    let _e = pool
        .attach("e", None, cwd, vec![entry(true, "two")])
        .unwrap();
    let mut scoped = entry(true, "one");
    scoped.workspace = Some("private".into());
    let _f = pool.attach("f", None, cwd, vec![scoped]).unwrap();
    let _g = pool
        .attach("g", None, "/", vec![entry(true, "one")])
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
    assert!(pool.attach("a", None, cwd, vec![]).is_err());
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
        .attach("next", None, cwd, vec![entry(true, "one")])
        .unwrap();
    assert_ne!(identity(&pool, "next").await, first);
}

#[tokio::test]
async fn every_terminal_gets_the_instructions_of_the_server_it_shares() {
    let dir = tempfile::tempdir().unwrap();
    let cwd = dir.path().to_str().unwrap();
    let pool = Connections::new("test-host");
    let def = || introduced(true, "Ask me about zebras.");
    let _a = pool.attach("a", None, cwd, vec![def()]).unwrap();
    let _b = pool.attach("b", None, cwd, vec![def()]).unwrap();
    let _silent = pool
        .attach("c", None, cwd, vec![entry(true, "one")])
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
    let _a = pool.attach("a", None, cwd, vec![missing]).unwrap();
    let _b = pool
        .attach("b", None, cwd, vec![broken("/bin/sh", "exit 1")])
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
                    "*initialize*) touch starting; while [ ! -f ready ]; do sleep 0.02; done;",
                )
                .replace("*tools/call*)", "*tools/call*) echo called >> calls;");
        }
        def
    };
    let _a = pool.attach("a", None, cwd, vec![delayed()]).unwrap();
    let b = pool
        .attach("b", Some("bridge"), cwd, vec![delayed()])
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
        "bridge",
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
    let _replacement = pool.attach("b", Some("bridge"), cwd, vec![]).unwrap();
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
