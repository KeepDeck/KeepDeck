use super::{http::Server, initialize, logged};
use crate::{directory, domain::account::Original, Access, Accounts, Connections, Failure, Lease};
use serde_json::{json, Value};
use std::time::Duration;
use tempfile::TempDir;
use tokio::time::timeout;

const BEARER: &str = "private-access-token";

fn attached(server: &Server) -> (TempDir, Connections, Lease, Access) {
    let home = tempfile::tempdir().unwrap();
    let dir = directory(home.path(), None).unwrap();
    let accounts = Accounts::new(Some(home.path().into()));
    let credentials = serde_json::from_value(json!({
        "server":server.url, "resource":server.url,
        "metadata":{"issuer":server.issuer, "authorization_endpoint":format!("{}/auth", server.issuer),
            "token_endpoint":format!("{}/token", server.issuer)},
        "stored":{"issuer":server.issuer, "client_id":"test",
            "token_response":{"access_token":BEARER, "token_type":"Bearer", "refresh_token":"refresh"}}
    })).unwrap();
    let id = accounts
        .stage_from(None, server.url.clone(), None, credentials, Original::New)
        .unwrap();
    let row = json!({"name":"memory","transport":"http","url":server.url,"oauth":id,"headers":{}});
    let body = row.to_string();
    accounts
        .commit(&dir, "memory", Some(&body), false, || {
            std::fs::write(dir.join("memory.json"), &body)
        })
        .unwrap();
    let access = accounts
        .access(None, "memory", &server.url, &id, &Default::default())
        .unwrap();
    let pool = Connections::new("test-host").with_accounts(accounts);
    let lease = pool
        .attach("a", "/", vec![serde_json::from_value(row).unwrap()])
        .unwrap();
    (home, pool, lease, access)
}

#[tokio::test]
async fn an_unchallenged_401_during_initialize_expires_the_grant_without_logging_the_body() {
    let lines = logged();
    let server = Server::new().await;
    let (_home, pool, _lease, access) = attached(&server);
    let provider = async {
        let request = server.request().await;
        assert_eq!(
            request.authorization.as_deref(),
            Some("Bearer private-access-token")
        );
        request
            .respond("401 Unauthorized", json!({"message":BEARER}))
            .await;
    };
    let (result, _) = timeout(Duration::from_secs(5), async {
        tokio::join!(initialize(&pool, "a"), provider)
    })
    .await
    .unwrap();
    assert_eq!(result, Err(Failure::SignInRequired));
    assert!(access.closed().is_cancelled());
    assert!(!lines
        .lock()
        .unwrap()
        .iter()
        .any(|line| line.contains(BEARER)));
}

#[tokio::test]
async fn tool_calls_report_scope_and_session_failures_without_replay() {
    let server = Server::new().await;
    let (_home, pool, _lease, access) = attached(&server);
    let call = |name: &str| {
        pool.request(
            "a",
            "memory",
            "tools/call",
            json!({"name":name,"arguments":{}}),
        )
    };
    let caller = async {
        assert_eq!(call("write").await, Err(Failure::Call));
        assert_eq!(access.additional_scopes(), ["write", "list"]);
        assert!(!access.closed().is_cancelled());
        assert!(matches!(
            call("expired").await,
            Err(Failure::Call | Failure::Lost)
        ));
        assert!(!access.closed().is_cancelled());
        assert!(call("fresh").await.is_ok());
        assert_eq!(call("revoked").await, Err(Failure::SignInRequired));
        assert!(access.closed().is_cancelled());
    };
    let provider = async {
        for (method, tool, status) in [
            ("initialize", None, "200 OK\r\nMcp-Session-Id: session"),
            ("notifications/initialized", None, "202 Accepted"),
            ("tools/call", Some("write"), "403 Forbidden\r\nWWW-Authenticate: Bearer error=\"insufficient_scope\", scope=\"write list\""),
            ("tools/call", Some("expired"), "404 Not Found"),
            ("initialize", None, "200 OK\r\nMcp-Session-Id: replacement"),
            ("notifications/initialized", None, "202 Accepted"),
            ("tools/call", Some("fresh"), "200 OK"),
            ("tools/call", Some("revoked"), "401 Unauthorized\r\nWWW-Authenticate: Bearer error=\"invalid_token\""),
        ] {
            let mut request = server.request().await;
            if request.route == "GET /mcp" {
                assert_eq!(request.authorization.as_deref(), Some("Bearer private-access-token"));
                request.respond("405 Method Not Allowed", Value::Null).await;
                request = server.request().await;
            }
            assert_eq!(request.route, "POST /mcp");
            assert_eq!(
                request.authorization.as_deref(),
                Some("Bearer private-access-token")
            );
            let message: Value = serde_json::from_slice(&request.body).unwrap();
            assert_eq!(message["method"], method);
            assert_eq!(message["params"]["name"].as_str(), tool);
            let body = if method == "initialize" {
                json!({"jsonrpc":"2.0","id":message["id"],
                    "result":{"protocolVersion":"2025-06-18","capabilities":{"tools":{}},
                    "serverInfo":{"name":"fixture","version":"1"}}})
            } else if tool == Some("fresh") {
                json!({"jsonrpc":"2.0","id":message["id"],"result":{"content":[]}})
            } else {
                Value::Null
            };
            request.respond(status, body).await;
        }
    };
    timeout(Duration::from_secs(5), async {
        tokio::join!(caller, provider)
    })
    .await
    .unwrap();
}
