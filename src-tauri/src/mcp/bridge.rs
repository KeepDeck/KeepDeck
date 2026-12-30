//! The socket→webview bridge: MCP requests cross into the webview, where the
//! command registry lives, and the reply crosses back.
//!
//! Reserved native tools take a separate admission-only path in `native`.
//! For ordinary tools the registry — the deck's single point of command
//! execution — is TypeScript in the webview. Executing in Rust would mean a
//! second command surface; forwarding keeps one executor, one validation,
//! one journal. Each socket line becomes one `deck://mcp/request` event; the
//! per-connection thread parks on a rendezvous channel under a correlation
//! id until the webview answers via `mcp_respond`. A webview that cannot
//! answer (closed, reloading, wedged) turns into a bounded JSON-RPC error
//! instead of a hang.

mod catalog;
mod native;
mod panel;

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, SyncSender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, Runtime};

use crate::mcp::connections::Library;
use crate::mcp::server::{LineHandler, Reply};
use crate::session_machine::SessionMachine;
use keepdeck_lifecycle_api::SessionId;
use keepdeck_mcp_connections::{echoable_id, BridgeRequest, ProtectedTools, RequestError};
use keepdeck_pty_sessions::domain::sessions::{CallerRefusal, Door, Named, Secret};

/// Mirrored by `MCP_REQUEST_EVENT` in src/ipc/mcpBridge.ts.
pub const MCP_REQUEST_EVENT: &str = "deck://mcp/request";

/// The transport id notifications cross under: nothing is parked for it,
/// and the webview pump keys "send no reply" on exactly this value.
/// [`McpBridge::begin`] allocates from 1 upward, so a parked request can
/// never collide with it — pinned by test.
pub(crate) const NOTIFICATION_ID: u64 = 0;

/// How long a request may wait for the webview. Commands are interactive
/// scale (the slowest, team.create, returns at pane creation, not task
/// delivery), so silence beyond this bound means the webview is gone or
/// wedged — the client then gets an error it can act on, not a dead wait.
const REPLY_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct McpRequest {
    id: u64,
    line: String,
    /// The pane the caller speaks for, as the sessions machine admitted it
    /// for this very line ([`SessionMachine::caller`]). A caller that is no
    /// pane's never gets here.
    pane: String,
    /// Taken from this line's admission, never resolved again by pane id.
    session: Option<SessionId>,
    via_service: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    challenge: Option<String>,
}

/// The JSON-RPC error code of a refused caller: one of the server's own
/// (-32000 to -32099), never -32603, which already means "try again later".
const CALLER_REFUSED: i64 = -32001;

/// How a refusal reads on the wire: the reason a client can tell apart, and
/// the sentence most clients show. A terminal the deck never registered reads
/// as outside one, since the remedy is the client's either way; the log says
/// which ([`log_reason`]).
fn wire_reason(refusal: CallerRefusal) -> (&'static str, &'static str) {
    match refusal {
        CallerRefusal::NoSecret => (
            "no-secret",
            "this connection did not name a KeepDeck pane; only agents started in KeepDeck panes can use this server",
        ),
        // A caller of this server names no process besides itself, so the
        // two refusals of a named one read as what they are, outside.
        CallerRefusal::OutsideTerminal
        | CallerRefusal::NeverRegistered
        | CallerRefusal::NamedNotAProcess
        | CallerRefusal::NamedOutside => (
            "outside-terminal",
            "this process does not run in a live KeepDeck pane's terminal, so it cannot use this server",
        ),
        CallerRefusal::WrongSecret => ("wrong-secret", "this connection's secret is not this KeepDeck pane's"),
    }
}

/// The reason in the log, where the deck's own fault stands apart.
fn log_reason(refusal: CallerRefusal) -> &'static str {
    match refusal {
        CallerRefusal::NeverRegistered => "its terminal was never registered",
        refusal => wire_reason(refusal).0,
    }
}

/// A refused caller's answer: the error code, the reason and its sentence.
fn refusal_reply(request_line: &str, refusal: CallerRefusal) -> String {
    let (reason, message) = wire_reason(refusal);
    error_line(
        request_line,
        serde_json::json!({ "code": CALLER_REFUSED, "message": message, "data": { "reason": reason } }),
    )
}

/// One line per connection and reason: a refusal said once is not news on
/// the next request, and an admitted one says nothing. The peer's pid tells a
/// background worker of a live pane from a leftover of a closed one.
fn log_refusal(peer: Option<u32>, refusal: CallerRefusal) {
    let pid = peer.map_or_else(|| "unknown".to_string(), |pid| pid.to_string());
    if refusal == CallerRefusal::NeverRegistered {
        log::warn!("mcp: refused a caller (pid {pid}): {}", log_reason(refusal));
    } else {
        log::info!("mcp: refused a caller (pid {pid}): {}", log_reason(refusal));
    }
}

struct Pending {
    request: BridgeRequest,
    sender: SyncSender<String>,
}

/// Managed state: replies in flight, keyed by correlation id.
pub struct McpBridge {
    pub(crate) connections: super::connections::Connections,
    next: AtomicU64,
    pub(crate) native: native::Native,
    protected: ProtectedTools,
    pending: Mutex<HashMap<u64, Pending>>,
}

impl Default for McpBridge {
    fn default() -> Self {
        Self {
            connections: super::connections::Connections::new(env!("CARGO_PKG_VERSION")),
            next: AtomicU64::default(),
            native: native::Native::default(),
            protected: ProtectedTools::default(),
            pending: Mutex::default(),
        }
    }
}

impl McpBridge {
    pub fn with_accounts(accounts: keepdeck_mcp_connections::Accounts) -> Self {
        let mut bridge = Self::default();
        bridge.connections = bridge.connections.with_accounts(accounts);
        bridge
    }

    /// Park a fresh request slot; the returned receiver rendezvouses with
    /// [`resolve`](Self::resolve).
    fn begin(&self, frame: &McpRequest, deadline: Instant) -> Result<(u64, Receiver<String>), RequestError> {
        let request = BridgeRequest::begin(
            &self.protected,
            &frame.line,
            &frame.pane,
            frame.session.map(|session| session.0),
            frame.via_service,
            deadline,
        )?;
        let id = self.next.fetch_add(1, Ordering::Relaxed) + 1;
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        self.pending
            .lock()
            .expect("mcp bridge poisoned")
            .insert(id, Pending { request, sender: tx });
        Ok((id, rx))
    }

    /// Hand off only after successful emission. Never hold the table lock
    /// while calling an owner, even one that completes synchronously.
    fn notify_owner(&self, id: u64) {
        let notify = self.pending.lock().expect("mcp bridge poisoned")
            .get_mut(&id).and_then(|pending| pending.request.take_owner(id));
        if let Some(notify) = notify {
            notify();
        }
    }

    /// Consume the slot before checking access. A refusal, like a timeout,
    /// leaves no slot for a subsequent reply to reuse.
    pub(crate) fn resolve(&self, id: u64, reply: String) -> bool {
        let pending = self
            .pending
            .lock()
            .expect("mcp bridge poisoned")
            .remove(&id);
        match pending {
            Some(Pending { request, sender }) => request.finish(|| sender.try_send(reply).is_ok()),
            None => false,
        }
    }

    fn abandon(&self, id: u64) {
        self.pending.lock().expect("mcp bridge poisoned").remove(&id);
    }
}

/// A JSON-RPC error reply that echoes the request's id when the line parses
/// — a conforming client correlates by id; garbage gets id null. The id
/// rule is [`echoable_id`], the exact mirror of `requestIdOf` in
/// src/domain/mcp/jsonrpc.ts, pinned by tests on the same inputs — chosen
/// to include the inputs the two PARSERS disagree on, not only the easy
/// rejects.
fn error_reply(request_line: &str, code: i64, message: &str) -> String {
    error_line(request_line, serde_json::json!({ "code": code, "message": message }))
}

/// Reserved routes never reach Request::begin. Apply its id check before
/// resolving a native call or requesting a decision from the page.
fn native_id(line: &str, message: &serde_json::Value) -> Result<serde_json::Value, Reply> {
    let id = message.get("id").ok_or(Reply::Nothing)?;
    echoable_id(id.clone())
        .ok_or_else(|| Reply::Line(request_failure(line, RequestError::InvalidRequest)))
}

fn request_failure(line: &str, error: RequestError) -> String {
    match error {
        RequestError::Parse => error_reply(line, -32700, "Invalid JSON"),
        RequestError::InvalidRequest => error_reply(line, -32600, "Invalid request"),
        RequestError::InvalidParams => error_reply(line, -32602, "tools/call names no tool"),
        RequestError::Denied => error_reply(line, CALLER_REFUSED, "resource access denied"),
    }
}

/// A JSON-RPC error reply carrying `error` whole, under the request's id as
/// [`error_reply`] echoes it.
fn error_line(request_line: &str, error: serde_json::Value) -> String {
    let id = serde_json::from_str::<serde_json::Value>(request_line)
        .ok()
        .and_then(|v| v.get("id").cloned())
        .and_then(echoable_id)
        .unwrap_or(serde_json::Value::Null);
    serde_json::json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": error,
    })
    .to_string()
}

/// A JSON-RPC notification: parses to an object that carries no `id`. Only
/// these forgo a reply — garbage stays a (failed) request, because its
/// sender clearly wanted an answer and silence would cost it the transport
/// timeout. The webview projection derives the same split from the same
/// line, so neither side needs to trust the other's classification.
fn is_notification(line: &str) -> bool {
    match serde_json::from_str::<serde_json::Value>(line) {
        Ok(serde_json::Value::Object(map)) => !map.contains_key("id"),
        _ => false,
    }
}

/// The private notification a KeepDeck-injected client opens with, naming
/// itself: `{"jsonrpc":"2.0","method":"deck/client","params":{"token":"…"}}` —
/// and, for the library, `"library":"<name>"` or `"joined":true`.
/// It is CONSUMED here and never reaches the projection: the secret is what
/// the sessions machine judges the caller by, and the webview receives the
/// pane it was judged to be. A connection that sends none is refused, a
/// server the user wired up by hand included.
const CLIENT_PREAMBLE: &str = "deck/client";

fn client_preamble(line: &str) -> Option<(String, Option<Library>)> {
    let value: serde_json::Value = serde_json::from_str(line).ok()?;
    if value.get("method")?.as_str()? != CLIENT_PREAMBLE {
        return None;
    }
    let params = value.get("params")?;
    let token = params.get("token")?.as_str()?.to_owned();
    let library = match params.get("library").and_then(|v| v.as_str()) {
        Some(name) => Some(Library::Server(name.to_owned())),
        None => (params.get("joined") == Some(&true.into())).then_some(Library::Joined),
    };
    Some((token, library))
}

/// The [`LineHandler`] `mcp_enable` wires: one socket line in, one webview
/// event out, and — for requests — one parked wait for the answer.
/// Notifications cross fire-and-forget under the reserved id 0: nothing is
/// parked, so a reply the pump might send anyway lands in `resolve`'s
/// unknown-id drop.
///
/// Every line is asked of the sessions machine first: who the caller is,
/// decided anew each time, so a connection whose pane has closed is refused
/// from then on. A refused request is answered with the refusal and never
/// reaches the webview; a refused notification is dropped, and the
/// connection stays, so a client does not reconnect in a loop.
///
/// One handler per connection, because the client's own name arrives ON that
/// connection and must not be read into anyone else's requests.
pub(crate) fn webview_handler<R: Runtime>(app: AppHandle<R>) -> LineHandler {
    Arc::new(move |peer| {
        let app = app.clone();
        let mut client: Option<Secret> = None;
        let mut library = None;
        let mut discovery = catalog::Discovery::default();
        let mut refused: HashSet<CallerRefusal> = HashSet::new();
        Box::new(move |line: &str| {
        if let Some((token, server)) = client_preamble(line) {
            discovery = catalog::Discovery::default();
            library = server;
            client = Some(Secret::new(token));
            return Reply::Nothing;
        }
        let sessions = app.state::<SessionMachine>().inner().clone();
        let caller = || tauri::async_runtime::block_on(sessions.caller(peer, client.as_ref(), Named::None, Door::Mcp))
            .map(|(pane, session)| (pane, Some(session), client.as_ref()));
        let service = match &library {
            // A managed service names each server; none is served them joined.
            Some(Library::Joined) => None,
            Some(Library::Server(name)) => crate::service_client::mcp(peer, client.as_ref(), Some(name), line),
            None => crate::service_client::mcp(peer, client.as_ref(), None, line),
        };
        let caller = || {
            service.as_ref().map_or_else(caller, |grant| Ok((grant.pane, grant.session, Some(&grant.library))))
        };
        let (pane, session, authorized) = match caller() {
            Ok((pane, session, token)) => (pane.to_string(), session, token),
            Err(refusal) => {
                if refused.insert(refusal) {
                    log_refusal(peer, refusal);
                }
                return if is_notification(line) { Reply::Nothing } else { Reply::Line(refusal_reply(line, refusal)) };
            }
        };
        if let (Some(library), Some(token)) = (&library, authorized) {
            let (app, token, library, line) = (app.clone(), token.clone(), library.clone(), line.to_owned());
            return Reply::Later(Box::new(move || {
                let bridge = app.state::<McpBridge>();
                tauri::async_runtime::block_on(library_reply(&bridge, &token, &library, &line))
            }));
        }
        let bridge = app.state::<McpBridge>();
        let listing = service.as_ref().and_then(|grant| {
            discovery.begin(line, &grant.activation, session, bridge.native.owner.versions())
        });
        let mut request = McpRequest {
            id: NOTIFICATION_ID,
            line: line.to_string(),
            pane,
            session,
            via_service: service.is_some(),
            challenge: None,
        };
        let deadline = Instant::now() + REPLY_TIMEOUT;
        if let Some(reply) = bridge.panel(&app, &request, peer, &sessions, deadline) {
            return reply;
        }
        if let Some(reply) = bridge.native_reply(&mut request, deadline, Arc::default(), None, |r| {
            app.emit_to(crate::window_frame::MAIN, MCP_REQUEST_EVENT, r).is_ok()
        }) {
            return reply;
        }
        if is_notification(line) {
            if let Err(e) = app.emit(MCP_REQUEST_EVENT, &request) {
                log::warn!("mcp: emitting notification failed: {e}");
            }
            return Reply::Nothing;
        }
        let (id, reply) = match bridge.begin(&request, deadline) {
            Ok(slot) => slot,
            Err(error) => return Reply::Line(request_failure(line, error)),
        };
        request.id = id;
        if let Err(e) = app.emit(MCP_REQUEST_EVENT, &request) {
            bridge.abandon(id);
            log::warn!("mcp: emitting request {id} failed: {e}");
            return Reply::Line(error_reply(
                line,
                -32603,
                "the deck could not receive the request",
            ));
        }
        bridge.notify_owner(id);
        match reply.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            Ok(reply) => discovery.reply(listing, reply),
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) if Instant::now() < deadline => {
                Reply::Line(request_failure(line, RequestError::Denied))
            }
            Err(_) => {
                bridge.abandon(id);
                Reply::Line(error_reply(
                    line,
                    -32603,
                    "the deck did not answer (webview closed or busy)",
                ))
            }
        }
        })
    })
}

async fn library_reply(bridge: &McpBridge, token: &Secret, library: &Library, line: &str) -> Option<String> {
    let Ok(mut request) = serde_json::from_str::<serde_json::Value>(line) else {
        return Some(error_reply(line, -32700, "Invalid JSON"));
    };
    let Some(id) = echoable_id(request.get("id")?.clone()) else {
        return Some(error_reply(line, -32600, "Invalid request id"));
    };
    let params = request.get_mut("params").map(serde_json::Value::take).unwrap_or_default();
    let method = request["method"].as_str().unwrap_or_default();
    let result = match library {
        Library::Server(name) => bridge.connections.request(token.expose(), name, method, params).await,
        Library::Joined => bridge.connections.request_joined(token.expose(), method, params).await,
    };
    Some(match result {
        Ok(result) => serde_json::json!({"jsonrpc":"2.0", "id":id, "result":result}).to_string(),
        Err(failure) => {
            let code = match failure {
                super::connections::Failure::Unsupported => -32601,
                _ => -32603,
            };
            error_reply(line, code, super::connections::message(failure))
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn library_replies_preserve_the_host_version_and_rpc_errors() {
        let bridge = McpBridge::default();
        let token = Secret::new("terminal");
        // The handshake opens the server, so it has to be a real one. It
        // knows `initialize` alone: the SDK's probe before it is refused.
        let script = r#"while read -r line; do
            id=$(printf '%s' "$line" | sed -nE 's/.*"id":([0-9]+).*/\1/p')
            case "$line" in
                *'"initialize"'*) echo "{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{\"protocolVersion\":\"2025-06-18\",\"capabilities\":{},\"serverInfo\":{\"name\":\"fixture\",\"version\":\"1\"}}}";;
                *'"id"'*) echo "{\"jsonrpc\":\"2.0\",\"id\":$id,\"error\":{\"code\":-32601,\"message\":\"unknown\"}}";;
            esac
        done"#;
        let entry = serde_json::from_value(serde_json::json!({
            "name": "test", "transport": "stdio", "command": "/bin/sh", "args": ["-c", script], "env": {},
        })).unwrap();
        let lease = bridge.connections.attach(token.expose(), "/", vec![entry]).unwrap();
        let server = Library::Server("test".into());
        let reply = |request| library_reply(&bridge, &token, &server, request);
        let init = r#"{"id":1,"method":"initialize","params":{"protocolVersion":"client"}}"#;
        let result: serde_json::Value = serde_json::from_str(&reply(init).await.unwrap()).unwrap();
        assert_eq!(result["result"]["serverInfo"]["version"], env!("CARGO_PKG_VERSION"));
        assert_eq!(result["result"]["protocolVersion"], "client");
        let unknown = r#"{"id":2,"method":"unknown"}"#;
        let error: serde_json::Value = serde_json::from_str(&reply(unknown).await.unwrap()).unwrap();
        assert_eq!(error["error"]["code"], -32601);
        let joined = library_reply(&bridge, &token, &Library::Joined, init).await.unwrap();
        let joined: serde_json::Value = serde_json::from_str(&joined).unwrap();
        assert_eq!(joined["result"]["serverInfo"]["name"], "library");
        drop(lease);
        let closed: serde_json::Value = serde_json::from_str(&reply(init).await.unwrap()).unwrap();
        assert_eq!(closed["error"]["code"], -32603);
        assert_eq!(closed["error"]["message"], "MCP terminal closed");
    }

    #[test]
    fn the_client_preamble_is_recognised_and_nothing_else_is() {
        assert_eq!(
            client_preamble(
                r#"{"jsonrpc":"2.0","method":"deck/client","params":{"token":"5f3c"}}"#
            ),
            Some(("5f3c".into(), None)),
        );
        assert_eq!(
            client_preamble(r#"{"method":"deck/client","params":{"token":"t","library":"memory"}}"#),
            Some(("t".into(), Some(Library::Server("memory".into())))),
        );
        // What the shim writes for the joined library is read back as it.
        assert_eq!(
            client_preamble(&crate::mcp::shim::greeting("t", Some(&Library::Joined))),
            Some(("t".into(), Some(Library::Joined))),
        );
        // Everything else is ordinary traffic and must reach the projection:
        // a request that named itself `deck/client` without a token, another
        // notification, a real request, and garbage.
        for line in [
            r#"{"jsonrpc":"2.0","method":"deck/client","params":{}}"#,
            r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
            r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#,
            "not json",
        ] {
            assert_eq!(client_preamble(line), None, "{line}");
        }
    }

    #[test]
    fn a_refusal_answers_under_the_requests_id_with_its_code_reason_and_sentence() {
        let line = r#"{"jsonrpc":"2.0","id":7,"method":"initialize"}"#;
        for (refusal, reason) in [
            (CallerRefusal::NoSecret, "no-secret"),
            (CallerRefusal::OutsideTerminal, "outside-terminal"),
            (CallerRefusal::WrongSecret, "wrong-secret"),
            // The deck's own fault reads on the wire as the client's remedy.
            (CallerRefusal::NeverRegistered, "outside-terminal"),
        ] {
            let reply: serde_json::Value = serde_json::from_str(&refusal_reply(line, refusal)).unwrap();
            assert_eq!(reply["id"], 7, "{refusal:?}");
            assert_eq!(reply["error"]["code"], CALLER_REFUSED, "{refusal:?}");
            assert_ne!(reply["error"]["code"], -32603, "not 'try again later'");
            assert_eq!(reply["error"]["data"]["reason"], reason, "{refusal:?}");
            assert_eq!(reply["error"]["message"], wire_reason(refusal).1, "{refusal:?}");
        }
    }

    #[test]
    fn the_refusal_code_is_the_one_the_page_refuses_with() {
        // src/domain/mcp/protocol.test.ts asserts its constant against the
        // same file: a bump on either side alone fails both suites.
        let codes: serde_json::Value =
            serde_json::from_str(include_str!("../../../src/domain/mcp/codes.json")).expect("codes.json parses");
        assert_eq!(codes["CALLER_REFUSED"], CALLER_REFUSED);
    }

    #[test]
    fn the_log_tells_a_terminal_never_registered_from_one_outside() {
        assert_ne!(log_reason(CallerRefusal::NeverRegistered), log_reason(CallerRefusal::OutsideTerminal));
        assert_eq!(log_reason(CallerRefusal::WrongSecret), "wrong-secret");
    }

    #[test]
    fn the_shared_greeting_names_its_token() {
        // The line the shim and the opencode plugin both write (shim.rs,
        // deck-socket.js), read the way a connection's first line is read.
        let shared: serde_json::Value = serde_json::from_str(include_str!("client-greeting.json"))
            .expect("the shared greeting parses");
        assert_eq!(
            client_preamble(shared["line"].as_str().expect("a line")).map(|(token, _)| token).as_deref(),
            shared["token"].as_str(),
        );
    }

    fn frame(line: &str) -> McpRequest {
        McpRequest {
            id: NOTIFICATION_ID,
            line: line.into(),
            pane: "caller".into(),
            session: Some(SessionId(4)),
            via_service: false,
            challenge: None,
        }
    }

    #[test]
    fn registration_preserves_protocol_errors_and_never_parks_bad_frames() {
        let mut bridge = McpBridge::default();
        for protected in [false, true] {
            if protected {
                bridge.protected.insert("read".into(), Box::new(|_, _, _| None));
            }
            for (line, id, code) in [
                ("{", serde_json::Value::Null, -32700),
                (r#"{"id":true,"method":"tools/call","params":{"name":"read"}}"#, serde_json::Value::Null, -32600),
                (r#"{"id":1,"method":"tools/call"}"#, 1.into(), -32602),
                (r#"{"id":"a","method":"tools/call","params":{"name":1}}"#, "a".into(), -32602),
            ] {
                let error = bridge.begin(&frame(line), Instant::now() + REPLY_TIMEOUT).unwrap_err();
                let reply: serde_json::Value = serde_json::from_str(&request_failure(line, error)).unwrap();
                assert_eq!(reply["id"], id);
                assert_eq!(reply["error"]["code"], code);
            }
            assert!(bridge.pending.lock().unwrap().is_empty());
        }
    }

    fn parked(bridge: &McpBridge) -> (u64, Receiver<String>) {
        let request = frame(r#"{"id":1,"method":"tools/list"}"#);
        bridge.begin(&request, Instant::now() + REPLY_TIMEOUT).unwrap()
    }

    #[test]
    fn regranting_the_same_role_does_not_restore_an_earlier_request() {
        let mut bridge = McpBridge::default();
        let mut grant = keepdeck_mcp_connections::ResourceGrant {
            pane: "caller".into(),
            session: 4,
            workspace: "workspace".into(),
            instance: "instance".into(),
            team: "team".into(),
            role: "member".into(),
            role_id: None,
            resource: "file".into(),
            generation: 1,
        };
        let owner = Arc::new(Mutex::new(Some(grant.clone())));
        let access = owner.clone();
        let (ready, actions) = std::sync::mpsc::channel();
        let calls = Arc::new(AtomicU64::new(0));
        let counter = calls.clone();
        bridge.protected.insert("read".into(), Box::new(move |pane, service, args| {
            let target = args["target"].as_str()?.to_owned();
            let ready = ready.clone();
            let counter = counter.clone();
            (pane == "caller" && !service && target == "file").then(|| keepdeck_mcp_connections::ProtectedCall {
                authority: access.clone(),
                action: Box::new(move |subject| {
                    assert_eq!(subject.resource, target);
                    assert_eq!(subject.session, 4);
                    counter.fetch_add(1, Ordering::Relaxed);
                }),
                ready: Box::new(move |id, execute| ready.send((id, execute)).unwrap()),
            })
        }));
        let request = frame(r#"{"id":2,"method":"tools/call","params":{"name":"read","arguments":{"target":"file"}}}"#);
        let begin = || bridge.begin(&request, Instant::now() + REPLY_TIMEOUT);
        let trigger = |id| {
            bridge.notify_owner(id);
            let (original, execute) = actions.try_recv().unwrap();
            assert_eq!(original, id);
            execute
        };
        let (early, not_ready) = begin().unwrap();
        let unused = trigger(early);
        assert!(!bridge.resolve(early, "premature".into()));
        assert!(matches!(not_ready.try_recv(), Err(std::sync::mpsc::TryRecvError::Disconnected)));
        assert!(!unused());
        let (cancelled, _) = begin().unwrap();
        let abandoned = trigger(cancelled);
        bridge.abandon(cancelled);
        assert!(!abandoned());

        let (old, pending) = begin().unwrap();
        let stale = trigger(old);
        *owner.lock().unwrap() = None;
        assert!(matches!(begin(), Err(RequestError::Denied)));
        grant.generation += 1;
        *owner.lock().unwrap() = Some(grant.clone());
        assert!(!stale());
        assert_eq!(calls.load(Ordering::Relaxed), 0);
        assert!(!bridge.resolve(old, "protected".into()));
        assert!(matches!(pending.try_recv(), Err(std::sync::mpsc::TryRecvError::Disconnected)));
        assert!(!bridge.resolve(old, "retry".into()));

        let (read, blocked) = begin().unwrap();
        assert!(trigger(read)());
        assert_eq!(calls.load(Ordering::Relaxed), 1);
        *owner.lock().unwrap() = None;
        assert!(!bridge.resolve(read, "revoked".into()));
        assert!(blocked.try_recv().is_err());

        grant.generation += 1;
        *owner.lock().unwrap() = Some(grant);
        let (new, reply) = begin().unwrap();
        assert!(trigger(new)());
        bridge.notify_owner(new);
        assert!(actions.try_recv().is_err());
        assert_eq!(calls.load(Ordering::Relaxed), 2);
        assert!(bridge.resolve(new, "fresh".into()));
        assert_eq!(reply.try_recv().unwrap(), "fresh");
        assert!(!bridge.resolve(new, "duplicate".into()));
    }

    #[test]
    fn resolve_delivers_to_the_parked_receiver() {
        let bridge = McpBridge::default();
        let (id, rx) = parked(&bridge);
        assert!(bridge.resolve(id, "reply".into()));
        assert_eq!(rx.recv_timeout(Duration::from_secs(1)).unwrap(), "reply");
    }

    #[test]
    fn ids_are_distinct_and_never_the_notification_sentinel() {
        let bridge = McpBridge::default();
        let (a, _rx_a) = parked(&bridge);
        let (b, _rx_b) = parked(&bridge);
        assert_ne!(a, b);
        // The webview pump keys "no reply expected" on this exact value; a
        // parked request must never receive it.
        assert_ne!(a, NOTIFICATION_ID);
        assert_ne!(b, NOTIFICATION_ID);
    }

    #[test]
    fn resolve_after_abandon_reports_the_drop() {
        let bridge = McpBridge::default();
        let (id, rx) = parked(&bridge);
        bridge.abandon(id);
        assert!(!bridge.resolve(id, "late".into()));
        assert!(rx.recv_timeout(Duration::from_millis(10)).is_err());
    }

    #[test]
    fn resolve_of_an_unknown_id_is_refused() {
        let bridge = McpBridge::default();
        assert!(!bridge.resolve(42, "ghost".into()));
    }

    #[test]
    fn error_reply_echoes_the_request_id() {
        let reply = error_reply(r#"{"jsonrpc":"2.0","id":7,"method":"x"}"#, -32603, "down");
        let parsed: serde_json::Value = serde_json::from_str(&reply).unwrap();
        assert_eq!(parsed["id"], 7);
        assert_eq!(parsed["error"]["code"], -32603);

        let string_id = error_reply(r#"{"id":"abc"}"#, -32603, "down");
        let parsed: serde_json::Value = serde_json::from_str(&string_id).unwrap();
        assert_eq!(parsed["id"], "abc");
    }

    #[test]
    fn error_reply_for_garbage_gets_a_null_id() {
        let reply = error_reply("not json at all", -32700, "parse");
        let parsed: serde_json::Value = serde_json::from_str(&reply).unwrap();
        assert!(parsed["id"].is_null());
    }

    #[test]
    fn error_reply_rejects_unroutable_id_types_like_the_webview_does() {
        // Mirrors jsonrpc.test.ts (same inputs, same nulls): booleans,
        // fractions, objects and beyond-2^53 integers are unroutable —
        // echoing one would break correlation (or lie, once a JS parser
        // has rounded it).
        for line in [
            r#"{"id":true}"#,
            r#"{"id":1.5}"#,
            r#"{"id":{}}"#,
            r#"{"id":9007199254740993}"#,
        ] {
            let parsed: serde_json::Value =
                serde_json::from_str(&error_reply(line, -32603, "x")).unwrap();
            assert!(parsed["id"].is_null(), "id must be null for {line}");
        }
    }

    #[test]
    fn error_reply_echoes_integer_valued_floats_as_integers_like_the_webview() {
        // Mirrors jsonrpc.test.ts: serde parses these as FLOATS, JSON.parse
        // as integers — the shared rule tests the value, not the token, so
        // both sides answer 100 and 1.
        for (line, want) in [
            (r#"{"id":1e2}"#, 100i64),
            (r#"{"id":1.0}"#, 1),
            // The parser's own precision is part of the mirror: without
            // float_roundtrip these land one ULP off what JSON.parse gives.
            (r#"{"id":9007199254740991.0}"#, 9_007_199_254_740_991),
            (r#"{"id":9007199254740991.4}"#, 9_007_199_254_740_991),
        ] {
            let parsed: serde_json::Value =
                serde_json::from_str(&error_reply(line, -32603, "x")).unwrap();
            assert_eq!(parsed["id"], want, "for {line}");
        }
    }

    #[test]
    fn only_id_less_objects_are_notifications() {
        assert!(is_notification(r#"{"method":"notifications/initialized"}"#));
        assert!(!is_notification(r#"{"id":1,"method":"tools/list"}"#));
        // Garbage and non-objects stay requests: their senders expect SOME
        // answer, and the projection replies with a parse/invalid error.
        assert!(!is_notification("garbage"));
        assert!(!is_notification("[1,2]"));
        assert!(!is_notification("42"));
    }

    /// A role's create waits for the catalog's answer, then for the page to
    /// hold the new role: both within this bridge's wait for the page, so
    /// an agent hears the catalog's own answer — not known whether it was
    /// made, at worst — rather than a page that seems gone.
    #[test]
    fn a_role_create_s_waits_end_before_the_bridge_stops_waiting_for_the_page() {
        use keepdeck_roles::infrastructure::{ASK_PATIENCE, TOLD_PATIENCE};
        assert!(ASK_PATIENCE + TOLD_PATIENCE < REPLY_TIMEOUT, "{ASK_PATIENCE:?} + {TOLD_PATIENCE:?} against {REPLY_TIMEOUT:?}");
    }
}
