use super::*;
use crate::infrastructure::tests::http::Server;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use oauth2::url::form_urlencoded;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use tokio::{net::TcpListener, sync::oneshot};

impl Server {
    async fn respond(&self, route: &str, status: &str, body: Value) -> Vec<u8> {
        let request = self.request().await;
        assert_eq!(request.route, route);
        request.respond(status, body).await
    }

    async fn discovery(&self, cimd: bool) {
        let root = &self.issuer;
        self.respond(
            "GET /mcp",
            "307 Temporary Redirect\r\nLocation: /mcp/",
            Value::Null,
        )
        .await;
        self.respond("GET /mcp/", "401 Unauthorized\r\nWWW-Authenticate: Bearer scope=\"read\", resource_metadata=\"/resource\"", Value::Null).await;
        self.respond("GET /resource", "200 OK", json!({
            "resource": self.url, "authorization_servers":[root], "scopes_supported":["read","write"]
        })).await;
        self.respond("GET /.well-known/oauth-authorization-server", "200 OK", json!({
            "issuer":root, "authorization_endpoint":format!("{root}/auth"), "token_endpoint":format!("{root}/token"),
            "registration_endpoint":format!("{root}/register"), "revocation_endpoint":format!("{root}/revoke"),
            "authorization_response_iss_parameter_supported":true, "client_id_metadata_document_supported":cimd,
            "code_challenge_methods_supported":["S256"], "scopes_supported":["offline_access","admin"]
        })).await;
    }
}

fn form(data: &[u8]) -> BTreeMap<String, String> {
    form_urlencoded::parse(data).into_owned().collect()
}

#[tokio::test]
async fn selected_scopes_pkce_and_rotated_tokens_survive_a_round_trip() {
    rotated_grant(false).await;
}

#[tokio::test]
async fn reject_a_refresh_that_adds_an_unrequested_permission() {
    rotated_grant(true).await;
}

async fn rotated_grant(expanded: bool) {
    let server = Server::new().await;
    let (send, opened) = oneshot::channel();
    let flow = async {
        let discovered = discover(&server.url).await.unwrap();
        assert_eq!(discovered.required, ["read"]);
        assert_eq!(discovered.supported, ["read", "write"]);
        let grant = login(&server.url, discovered.required, |auth| {
            send.send(auth).unwrap();
            Ok(())
        })
        .await
        .unwrap();
        let mut saved: Credentials =
            serde_json::from_slice(&serde_json::to_vec(&grant).unwrap()).unwrap();
        assert_eq!(saved.scopes(), ["read"]);
        assert_eq!(
            token(&format!("{}/other", server.issuer), &mut saved).await,
            Err(Error::Expired)
        );
        if expanded {
            assert_eq!(token(&server.url, &mut saved).await, Err(Error::Expired));
            return;
        }
        assert_eq!(token(&server.url, &mut saved).await.unwrap(), "new");
        assert_eq!(token(&server.url, &mut saved).await.unwrap(), "new");
        revoke(&server.url, saved).await;
    };
    let provider = async {
        server.discovery(true).await;
        server.discovery(true).await;
        let authorize = Url::parse(&opened.await.unwrap()).unwrap();
        let query = form(authorize.query().unwrap().as_bytes());
        assert_eq!(query["client_id"], CLIENT);
        assert_eq!(query["resource"], server.url);
        assert_eq!(query["scope"], "read");
        assert_eq!(query["code_challenge_method"], "S256");
        let redirect = &query["redirect_uri"];
        let browser = reqwest::Client::builder().no_proxy().build().unwrap();
        let forged = format!("{redirect}?state=wrong&code=other");
        assert_eq!(browser.get(forged).send().await.unwrap().status(), 400);
        let mut callback = Url::parse(redirect).unwrap();
        callback
            .query_pairs_mut()
            .append_pair("state", &query["state"])
            .append_pair("code", "one")
            .append_pair("iss", &server.issuer);
        assert_eq!(browser.get(callback).send().await.unwrap().status(), 200);
        let exchange = form(&server.respond("POST /token", "200 OK", json!({
            "access_token":"old", "token_type":"Bearer", "refresh_token":"first", "expires_in":0
        })).await);
        assert_eq!(exchange["code"], "one");
        assert_eq!(exchange["redirect_uri"], *redirect);
        assert_eq!(exchange["resource"], server.url);
        assert_eq!(
            URL_SAFE_NO_PAD.encode(Sha256::digest(exchange["code_verifier"].as_bytes())),
            query["code_challenge"]
        );
        let mut response = json!({
            "access_token":"new", "token_type":"Bearer", "refresh_token":"second", "expires_in":3600
        });
        if expanded {
            response["scope"] = json!("read write");
        }
        let refresh = form(&server.respond("POST /token", "200 OK", response).await);
        assert_eq!(refresh["refresh_token"], "first");
        assert_eq!(refresh["resource"], server.url);
        for value in ["second", "new"] {
            let revoke = form(&server.respond("POST /revoke", "200 OK", Value::Null).await);
            assert_eq!(revoke["token"], value);
        }
    };
    timeout(Duration::from_secs(10), async {
        tokio::join!(flow, provider)
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn dynamic_registration_keeps_an_empty_selection_and_rejects_another_issuer() {
    let server = Server::new().await;
    let (send, opened) = oneshot::channel();
    let attempt = login(&server.url, vec![], |auth| {
        send.send(auth).unwrap();
        Ok(())
    });
    let provider = async {
        server.discovery(false).await;
        let registration: Value = serde_json::from_slice(
            &server
                .respond(
                    "POST /register",
                    "201 Created",
                    json!({"client_id":"test", "redirect_uris":[]}),
                )
                .await,
        )
        .unwrap();
        let authorize = Url::parse(&opened.await.unwrap()).unwrap();
        let query = form(authorize.query().unwrap().as_bytes());
        assert!(!query.contains_key("scope"));
        assert_eq!(query["client_id"], "test");
        assert_eq!(registration["redirect_uris"][0], query["redirect_uri"]);
        let mut callback = Url::parse(&query["redirect_uri"]).unwrap();
        callback
            .query_pairs_mut()
            .append_pair("state", &query["state"])
            .append_pair("code", "other")
            .append_pair("iss", "https://other.invalid");
        let browser = reqwest::Client::builder().no_proxy().build().unwrap();
        assert_eq!(browser.get(callback).send().await.unwrap().status(), 400);
    };
    let (result, _) = timeout(Duration::from_secs(10), async {
        tokio::join!(attempt, provider)
    })
    .await
    .unwrap();
    assert!(matches!(result, Err(Error::Invalid)));
}

#[tokio::test]
async fn dropping_a_pending_login_releases_the_callback_port() {
    let server = Server::new().await;
    let (send, opened) = oneshot::channel();
    let address = {
        let attempt = login(&server.url, vec![], |auth| {
            send.send(auth).unwrap();
            Ok(())
        });
        tokio::select! {
            _ = attempt => panic!("login ended before the callback"),
            auth = async { server.discovery(true).await; opened.await.unwrap() } => {
                let uri = parameter(&Url::parse(&auth).unwrap(), "redirect_uri").unwrap();
                Url::parse(&uri).unwrap().socket_addrs(|| None).unwrap()[0]
            }
        }
    };
    TcpListener::bind(address).await.unwrap();
}

#[tokio::test]
async fn provider_cannot_silently_expand_a_limited_login() {
    let server = Server::new().await;
    let (send, opened) = oneshot::channel();
    let attempt = login(&server.url, vec!["read".into()], |auth| {
        send.send(auth).unwrap();
        Ok(())
    });
    let provider = async {
        server.discovery(true).await;
        let authorize = Url::parse(&opened.await.unwrap()).unwrap();
        let query = form(authorize.query().unwrap().as_bytes());
        let mut callback = Url::parse(&query["redirect_uri"]).unwrap();
        callback
            .query_pairs_mut()
            .append_pair("state", &query["state"])
            .append_pair("code", "one")
            .append_pair("iss", &server.issuer);
        let browser = reqwest::Client::builder().no_proxy().build().unwrap();
        assert_eq!(browser.get(callback).send().await.unwrap().status(), 200);
        server
            .respond(
                "POST /token",
                "200 OK",
                json!({
                    "access_token":"too-wide", "token_type":"Bearer", "scope":"read write"
                }),
            )
            .await;
        let revoked = form(&server.respond("POST /revoke", "200 OK", Value::Null).await);
        assert_eq!(revoked["token"], "too-wide");
    };
    let (result, _) = timeout(Duration::from_secs(10), async {
        tokio::join!(attempt, provider)
    })
    .await
    .unwrap();
    assert!(matches!(result, Err(Error::Invalid)));
}
