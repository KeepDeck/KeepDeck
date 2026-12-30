//! Built-in adapter for the stock Codex TUI. A control connection creates
//! the thread, then stays subscribed while the TUI resumes it. It never
//! answers an approval. A pane whose TUI would misread its folder's trust
//! reaches the server through a trust relay (`trust_relay`), which rewrites
//! the reply. A team pane also uses it to follow user starts after /new.
use crate::{
    bridge::{Inbound, AGENT_STATUS_EVENT},
    service_client::{Adapter, McpAdmission, Request},
};
use keepdeck_lifecycle_api::{PaneId, SessionId};
use keepdeck_pty::{parent_of, peer_pid, session_of};
use keepdeck_pty_sessions::domain::{sessions::Secret, wire::SpawnSpec};
use keepdeck_pty_sessions::infrastructure::client::Activation;
use serde_json::{json, Value};
mod subscription;
use semver::Version;
use serde::Deserialize;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};
use subscription::Control;
use tungstenite::{client::client_with_config, protocol::WebSocketConfig, Message, WebSocket};
use uuid::Uuid;

type Socket = WebSocket<UnixStream>;

fn server_version(initialized: &Value) -> Result<Version, String> {
    let version = initialized["userAgent"]
        .as_str()
        .and_then(|s| s.split_whitespace().next())
        .and_then(|s| s.rsplit_once('/'))
        .and_then(|(_, version)| Version::parse(version).ok())
        .ok_or("Cannot determine the Codex app-server version")?;
    let [major, minor, patch] = config::protocol().minimum_version;
    let minimum = Version::new(major, minor, patch);
    if version < minimum {
        return Err(format!("Shared Codex requires CLI {minimum} or later."));
    }
    Ok(version)
}

// The host test compares these schemas with the stock remote client.
fn remote_tools() -> Result<Value, String> {
    serde_json::from_str(include_str!("remote-tools-0.179.0.json"))
        .map_err(|_| "invalid Codex TUI schemas".into())
}
static REGISTRY: Mutex<Vec<Weak<Grant>>> = Mutex::new(Vec::new());

pub(crate) const ADAPTER: Adapter = Adapter {
    plugin: "keepdeck.codex",
    connect,
    mcp,
    report,
    role_installed,
};

fn role_installed(pane: PaneId, terminal: SessionId, conversation: &str) -> bool {
    lookup(|g| {
        g.activation.pane == pane
            && g.control.installed(conversation)
            && g.activation.live_session() == Some(terminal)
    })
    .is_some()
}

struct Grant {
    activation: Arc<Activation>,
    pid: u32,
    client: Secret,
    hook: Secret,
    library: Secret,
    control: Control,
}

struct Connection {
    grant: Arc<Grant>,
    subscription: Option<tokio::task::JoinHandle<()>>,
    /// The pane's trust relay, held as long as its client may connect.
    _relay: Option<trust_relay::Relay>,
}

impl Drop for Connection {
    fn drop(&mut self) {
        self.grant.control.revoke(&self.grant);
        if let Some(task) = self.subscription.take() {
            task.abort();
        }
        let weak = Arc::downgrade(&self.grant);
        REGISTRY.lock().unwrap().retain(|g| !g.ptr_eq(&weak));
    }
}

fn lookup(matches: impl Fn(&Grant) -> bool) -> Option<Arc<Grant>> {
    REGISTRY
        .lock()
        .unwrap()
        .iter()
        .filter_map(Weak::upgrade)
        .find(|g| matches(g))
}

fn mcp(
    peer: Option<u32>,
    token: &Secret,
    library: Option<&str>,
    line: &str,
) -> Option<McpAdmission> {
    let grant = lookup(|g| &g.client == token)?;
    if parent_of(peer?) != Some(grant.pid) {
        return None;
    }
    let request: Value = serde_json::from_str(line).ok()?;
    // Codex enumerates tools before thread/start returns.
    let session = match request["method"].as_str()? {
        "initialize" | "notifications/initialized" | "tools/list" | "server/discover" => {
            if grant.activation.pending() {
                None
            } else {
                Some(grant.activation.live_session()?)
            }
        }
        "tools/call" => {
            let session = grant.activation.live_session()?;
            if !grant.control.verify(
                &grant,
                library.unwrap_or("keepdeck"),
                &request["params"],
            ) || grant.activation.live_session() != Some(session)
            {
                return None;
            }
            Some(session)
        }
        _ => return None,
    };
    (!grant.activation.revoked()).then(|| McpAdmission {
        activation: Arc::downgrade(&grant.activation),
        pane: grant.activation.pane,
        session,
        library: grant.library.clone(),
    })
}

fn report(
    peer: Option<u32>,
    reporter: Option<&str>,
    token: &Secret,
    inbound: &Inbound,
) -> Option<(PaneId, SessionId)> {
    let thread = match inbound {
        Inbound::SessionBound { bound, .. } if bound.agent == "codex" => &bound.session_id,
        Inbound::Opaque { event, report, .. }
            if *event == AGENT_STATUS_EVENT && report.payload["agent"] == "codex" =>
        {
            report.payload["event"]["session_id"].as_str()?
        }
        _ => return None,
    };
    hook(peer, reporter, token, thread)
}

fn hook(
    peer: Option<u32>,
    reporter: Option<&str>,
    token: &Secret,
    thread: &str,
) -> Option<(PaneId, SessionId)> {
    let grant = lookup(|g| &g.hook == token)?;
    if grant.activation.pending() {
        log::info!(
            "Codex hook before terminal registration pane={}",
            grant.activation.pane
        );
        return None;
    }
    let peer = peer?;
    let session = grant.activation.live_session()?;
    if !grant.control.holds(thread)
        || reporter.is_some_and(|sender| sender.parse::<u32>().ok() != Some(grant.pid))
    {
        return None;
    }
    (session_of(peer).and_then(parent_of) == Some(grant.pid) || parent_of(peer) == Some(grant.pid))
        .then_some((grant.activation.pane, session))
}

/// Codex's own remote client takes messages up to 128 MiB, and the server
/// sends each one as a single frame. The subscription shares this socket, so a
/// smaller limit would drop a large notification and revoke the pane's grant.
const MAX_MESSAGE: usize = 128 << 20;

fn socket_config() -> WebSocketConfig {
    WebSocketConfig::default()
        .max_frame_size(Some(MAX_MESSAGE))
        .max_message_size(Some(MAX_MESSAGE))
}

fn rpc(socket: &mut Socket, id: u64, method: &str, params: Value) -> Result<Value, String> {
    let end = Instant::now() + Duration::from_secs(15);
    let request = json!({"method":method, "id":id, "params":params});
    socket
        .send(Message::text(request.to_string()))
        .map_err(|_| "send failed")?;
    while Instant::now() < end {
        let frame = socket.read().map_err(|_| format!("no reply to {method}"))?;
        let Message::Text(text) = frame else { continue };
        let mut reply: Value = serde_json::from_str(&text).map_err(|_| "bad reply")?;
        if reply.get("method").is_none() && reply["id"].as_u64() == Some(id) {
            return reply
                .get_mut("result")
                .map(Value::take)
                .ok_or_else(|| format!("{method} refused"));
        }
    }
    Err(format!("{method} timed out"))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Settings {
    socket: String,
    library: Vec<String>,
    auto: bool,
    operation: Operation,
    role: Option<String>,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
enum Operation {
    Start,
    Resume { id: String },
    Fork { id: String },
}

mod config;
mod pane_threads;
mod trust_relay;

/// The configuration of the pane's folder, read as its TUI reads it.
fn folder_config(socket: &mut Socket, spec: &SpawnSpec) -> Option<Value> {
    let folder = json!({"cwd":spec.cwd, "includeLayers":true});
    rpc(socket, 7, "config/read", folder).ok()
}

/// The TUI of a pane goes through the trust relay (see `trust_relay`) when
/// that would rewrite `config`, the server's `config/read` result for its
/// folder, when it could not be read, or to carry team settings over /new.
fn relay(
    spec: &mut SpawnSpec,
    server: &str,
    profile: &Path,
    config: Option<Value>,
    pane: Option<Arc<pane_threads::Pane>>,
) -> Option<trust_relay::Relay> {
    let cwd = spec.cwd.as_deref()?;
    if pane.is_none() && config.is_some_and(|mut config| !trust_relay::rewrite(&mut config, cwd)) {
        return None;
    }
    let path = profile.join("codex.sock");
    let folder = Path::new(cwd).canonicalize().ok()?;
    let started = trust_relay::start(&path, Path::new(server), folder, pane);
    let relay = started
        .inspect_err(|error| log::warn!("Codex trust relay not started: {error}"))
        .ok()?;
    spec.service.as_mut()?.client_endpoint = Some(format!("unix://{}", path.display()));
    Some(relay)
}

// Codex restores persisted approval and sandbox settings on resume and fork.
// Ask the same server to resolve a fresh project's effective defaults (including
// trust and managed restrictions). config/read only reports explicit settings.
// No history, MCP clients, model turn or KeepDeck credentials for this probe.
fn fresh_permissions(
    socket: &mut Socket,
    params: &mut Value,
    version: &Version,
) -> Result<Value, String> {
    let isolated = *version >= Version::new(0, 179, 0);
    let mut probe = json!({
        "cwd": params["cwd"], "ephemeral": true,
        "baseInstructions": "", "developerInstructions": "", "environments": [],
        "config": {"thread_unload_delay_secs":0}
    });
    if isolated {
        probe["isolatedDynamicTools"] = json!(true);
    } else {
        // 0.177 and 0.178 ignore isolatedDynamicTools. An empty table
        // merges with user config, so disable each server by name. Never
        // copy transports, environment variables or headers into the probe.
        let current = rpc(socket, 6, "config/read", json!({"cwd":params["cwd"]}))?;
        let servers = current["config"]["mcp_servers"]
            .as_object()
            .ok_or("Cannot enumerate configured Codex MCP servers")?;
        let disabled = servers
            .keys()
            .map(|name| (name.clone(), json!({"enabled":false})))
            .collect();
        probe["config"]["mcp_servers"] = Value::Object(disabled);
        probe["config"]["features.plugins"] = json!(false);
        probe["config"]["features.apps"] = json!(false);
    }
    let fresh = rpc(socket, 4, "thread/start", probe)?;
    rpc(
        socket,
        5,
        "thread/unsubscribe",
        json!({"threadId":fresh["thread"]["id"]}),
    )?;
    if fresh["thread"]["ephemeral"] != true
        || (isolated && fresh["isolatedDynamicTools"] != true)
        || fresh["approvalPolicy"].is_null()
        || fresh["approvalsReviewer"].is_null()
    {
        return Err("Cannot determine Codex permission defaults".into());
    }
    params["approvalPolicy"] = fresh["approvalPolicy"].clone();
    params["approvalsReviewer"] = fresh["approvalsReviewer"].clone();
    if let Some(id) = fresh["activePermissionProfile"]["id"].as_str() {
        params["permissions"] = json!(id);
    } else {
        params["sandbox"] = json!(match fresh["sandbox"]["type"].as_str() {
            Some("readOnly") => "read-only",
            Some("workspaceWrite") => "workspace-write",
            Some("dangerFullAccess") => "danger-full-access",
            _ => return Err("Unsupported Codex permission profile".into()),
        });
    }
    Ok(fresh)
}

/// The model and the effort a conversation runs on.
struct Pair {
    model: String,
    /// None when the conversation leaves the effort to the configuration.
    effort: Option<String>,
}

/// The pair of a saved conversation. The server answers for one it has not
/// loaded too, and with a change made after the last turn. None for one with no
/// turns that is not loaded: Codex saved no pair for it, and its resume opens on
/// the configuration as well.
fn source_pair(socket: &mut Socket, id: &str) -> Result<Option<Pair>, String> {
    const UNREAD: &str = "Cannot read the model settings of the source conversation";
    const UNREPORTED: &str = "This Codex does not report the model settings of a conversation";
    let params = json!({"threadId":id, "includeTurns":false});
    let read = rpc(socket, 8, "thread/read", params).map_err(|_| UNREAD)?;
    let thread = &read["thread"];
    if thread["id"] != id {
        return Err(UNREAD.into());
    }
    let model = thread.get("model").ok_or(UNREPORTED)?;
    let effort = match thread.get("reasoningEffort").ok_or(UNREPORTED)? {
        Value::Null => None,
        Value::String(effort) => Some(effort.clone()),
        _ => return Err(UNREAD.into()),
    };
    match model {
        Value::String(model) if !model.is_empty() => Ok(Some(Pair { model: model.clone(), effort })),
        Value::Null => {
            let params = json!({"threadId":id, "limit":1});
            let turns = rpc(socket, 10, "thread/turns/list", params).map_err(|_| UNREAD)?;
            if turns["data"].as_array().is_some_and(Vec::is_empty) {
                Ok(None)
            } else {
                Err(UNREAD.into())
            }
        }
        _ => Err(UNREAD.into()),
    }
}

/// What the reply that opens a conversation must repeat.
struct Expected {
    /// The project's permissions, as `fresh_permissions` returned them.
    permissions: Option<Value>,
    /// The pair of the conversation a fork was made from, if it has one.
    pair: Option<Pair>,
}

impl Expected {
    fn check(&self, result: &Value) -> Result<(), String> {
        if self.permissions.as_ref().is_some_and(|fresh| {
            [
                "approvalPolicy",
                "approvalsReviewer",
                "sandbox",
                "activePermissionProfile",
            ]
            .iter()
            .any(|key| result[*key] != fresh[*key])
        }) {
            return Err("Codex did not restore the current project's permissions".into());
        }
        if self.pair.as_ref().is_some_and(|pair| {
            result["model"] != pair.model
                || pair
                    .effort
                    .as_ref()
                    .is_some_and(|effort| result["reasoningEffort"] != *effort)
        }) {
            return Err("The fork did not keep the source conversation's model settings".into());
        }
        Ok(())
    }
}

/// Put into `params` the permissions the conversation opens with and, for a
/// fork, the source's model and effort: Codex would take those two from the
/// user's configuration.
fn settle(
    socket: &mut Socket,
    operation: &Operation,
    auto: bool,
    params: &mut Value,
    version: &Version,
) -> Result<Expected, String> {
    let mut expected = Expected { permissions: None, pair: None };
    if auto {
        params["approvalPolicy"] = json!("never");
        params["sandbox"] = json!("danger-full-access");
    } else if !matches!(operation, Operation::Start) {
        expected.permissions = Some(fresh_permissions(socket, params, version)?);
    }
    if let Operation::Fork { id } = operation {
        expected.pair = source_pair(socket, id)?;
        if let Some(pair) = &expected.pair {
            params["model"] = json!(pair.model);
            if let Some(effort) = &pair.effort {
                params["config"]["model_reasoning_effort"] = json!(effort);
            }
        } else {
            log::info!("Codex fork of an empty conversation opens on the configured model");
        }
    }
    Ok(expected)
}

/// Read only effective settings, after Codex has selected the applicable
/// project layers. A missing result or malformed setting is not permission
/// to replace the user’s instructions.
fn instructions(read: &Value, role: &str) -> Option<String> {
    // A writable first start can establish project trust and reload a
    // previously disabled layer. Never mask instructions from that reload.
    if read["layers"].as_array().is_some_and(|layers| layers.iter().any(|layer| {
        layer["name"]["type"] == "project" && !layer["disabledReason"].is_null()
            && !layer["config"]["developer_instructions"].is_null()
    })) {
        return None;
    }
    let effective = read.get("config")?.as_object()?;
    match effective.get("developer_instructions") {
        Some(Value::Null) => Some(role.into()),
        Some(Value::String(base)) if base.is_empty() => Some(role.into()),
        Some(Value::String(base)) => Some(format!("{base}\n\n{role}")),
        _ => None,
    }
}

/// The request that opens the pane's conversation. Resume and fork skip the
/// history: the TUI loads its own, and Codex sends a long conversation's
/// turns as one frame, far past any socket limit (79 MiB for a 161 MB rollout).
fn open(operation: &Operation, params: &mut Value) -> Result<&'static str, String> {
    Ok(match operation {
        Operation::Start => {
            params["dynamicTools"] = remote_tools()?;
            "thread/start"
        }
        Operation::Resume { id } | Operation::Fork { id } => {
            params["threadId"] = json!(id);
            params["excludeTurns"] = json!(true);
            if matches!(operation, Operation::Resume { .. }) {
                "thread/resume"
            } else {
                "thread/fork"
            }
        }
    })
}

fn server_connection(server: &Path) -> Result<(Socket, u32, Version), String> {
    let stream = UnixStream::connect(server).map_err(|_| "connection failed")?;
    let pid = peer_pid(&stream).ok_or("no pid")?;
    stream
        .set_read_timeout(Some(Duration::from_secs(15)))
        .map_err(|_| "no timeout")?;
    stream
        .set_write_timeout(Some(Duration::from_secs(15)))
        .map_err(|_| "no timeout")?;
    let (mut socket, _) = client_with_config("ws://localhost/", stream, Some(socket_config()))
        .map_err(|_| "bad handshake")?;
    let initialized = rpc(
        &mut socket,
        1,
        "initialize",
        json!({
            "clientInfo":{"name":"keepdeck","version":"0.1.0","title":"KeepDeck"},
            "capabilities":{"experimentalApi":true}
        }),
    )?;
    let version = server_version(&initialized)?;
    socket
        .send(Message::text(r#"{"method":"initialized"}"#))
        .map_err(|_| "init failed")?;

    Ok((socket, pid, version))
}

/// A TUI can keep a former thread loaded after /new. Codex ignores the
/// new configuration on a warm resume. A fresh socket has no subscriptions,
/// so this checks only that socket while asynchronous unload finishes.
fn wait_for_unload(socket: &mut Socket, id: &str, patience: Duration) -> Result<(), String> {
    let end = Instant::now() + patience;
    loop {
        let reply = rpc(socket, 9, "thread/unsubscribe", json!({"threadId":id}))?;
        match reply["status"].as_str() {
            Some("notLoaded") => return Ok(()),
            Some("notSubscribed") if Instant::now() < end => {
                std::thread::sleep(Duration::from_millis(100));
            }
            _ => return Err("Codex still has this conversation loaded. Close the other client or retry after it unloads.".into()),
        }
    }
}

fn connect(request: Request<'_>) -> Result<Box<dyn Send>, String> {
    let Request {
        spec,
        config,
        address,
        profile,
        activation,
        status,
        table,
    } = request;
    let settings: Settings =
        serde_json::from_str(config).map_err(|_| "invalid Codex client plan")?;
    let server = address.strip_prefix("unix://").ok_or("invalid socket")?;
    let (mut socket, pid, version) = server_connection(Path::new(server))?;
    let grant = Arc::new(Grant {
        activation,
        pid,
        client: Secret::new(Uuid::new_v4().to_string()),
        hook: Secret::new(Uuid::new_v4().to_string()),
        library: spec.held_secret().ok_or("missing MCP identity")?,
        control: Control::reporting(pid, status),
    });
    let config = config::configure(spec, &settings, &grant, profile)?;
    let mut connection = Connection {
        subscription: None,
        grant,
        _relay: None,
    };
    // Reserve a resumed ID before the RPC. Two overlapping resumes must
    // never both reconfigure a running thread. Drop releases the reservation.
    {
        let mut registry = REGISTRY.lock().unwrap();
        if let Operation::Resume { id } = &settings.operation {
            if registry
                .iter()
                .filter_map(Weak::upgrade)
                .any(|g| g.control.reserves(id))
            {
                return Err("Close the other pane using this Codex conversation first.".into());
            }
            connection.grant.control.bind(id, false, None);
        }
        registry.push(Arc::downgrade(&connection.grant));
    }
    if let Operation::Resume { id } = &settings.operation {
        if version >= Version::new(0, 180, 0) {
            wait_for_unload(&mut socket, id, Duration::from_secs(3))?;
        }
    }
    let mut params = json!({"cwd":spec.cwd, "config":config});
    let expected = settle(&mut socket, &settings.operation, settings.auto, &mut params, &version)?;
    let starts = matches!(settings.operation, Operation::Start);
    let pane = || {
        let role = settings.role.as_deref().filter(|s| !s.is_empty())?;
        if version < Version::new(0, 180, 0) { return None; }
        Some(Arc::new(pane_threads::Pane {
            grant: connection.grant.clone(),
            table: table.clone(),
            config: config.clone(),
            role: role.to_owned(),
            server: Path::new(server).to_owned(),
        }))
    };
    if !starts {
        // A resumed or forked conversation may go on with a turn at once, and
        // `rpc` drops the notices that come while it waits: from here on ask
        // nothing before the subscription.
        let read = folder_config(&mut socket, spec);
        connection._relay = relay(spec, server, profile, read, pane());
    }
    // A resumed thread may carry its original developer message until
    // compaction. Keep the hook path for that history and its forks.
    let mut installed = false;
    if starts && version >= Version::new(0, 180, 0) {
        if let Some(role) = settings.role.as_deref().filter(|s| !s.is_empty()) {
            if let Some(text) =
                folder_config(&mut socket, spec).and_then(|read| instructions(&read, role))
            {
                params["developerInstructions"] = Value::String(text);
                installed = true;
            }
        }
    }
    let method = open(&settings.operation, &mut params)?;
    let result = rpc(&mut socket, 2, method, params)?;
    expected.check(&result)?;
    let id = result["thread"]["id"]
        .as_str()
        .filter(|id| !id.is_empty())
        .ok_or("missing Codex thread")?;
    match &settings.operation {
        Operation::Resume { id: expected } if expected != id => {
            return Err("resumed a different conversation".into())
        }
        Operation::Fork { id: source } if source == id => {
            return Err("Codex did not create a fork".into())
        }
        _ => {}
    }
    connection.grant.control.bind(id, installed, None);
    // A resumed thread can already be working when the RPC returns.
    // The control connection consumes any earlier notifications in rpc.
    if result["thread"]["status"]["type"] == "active" {
        connection.grant.control.observe(None, json!({
            "method":"thread/status/changed",
            "params":{"threadId":id, "status":result["thread"]["status"]}
        }));
    }
    if starts {
        // An empty thread has no rollout until it has a name or a first turn.
        rpc(
            &mut socket,
            3,
            "thread/name/set",
            json!({"threadId":id,"name":format!("KeepDeck · {}", id.rsplit('-').next().unwrap_or(id))}),
        )?;
        // Read only now: starting a conversation that may write makes the
        // server trust its main checkout.
        let read = folder_config(&mut socket, spec);
        connection._relay = relay(spec, server, profile, read, pane());
    }
    connection.subscription = Some(
        subscription::subscribe(connection.grant.clone(), socket)
            .map_err(|_| "cannot subscribe to Codex")?,
    );
    spec.args.extend(["resume".to_owned(), id.to_owned()]);
    Ok(Box::new(connection))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_quick_resume_waits_for_unload_but_never_takes_a_loaded_thread() {
        for free in [true, false] {
            let (client, server) = UnixStream::pair().unwrap();
            let peer = std::thread::spawn(move || {
                let mut socket = Socket::from_raw_socket(server, tungstenite::protocol::Role::Server, None);
                for status in ["notSubscribed", "notLoaded"] {
                    let request: Value = serde_json::from_str(socket.read().unwrap().to_text().unwrap()).unwrap();
                    assert_eq!(request["method"], "thread/unsubscribe");
                    assert_eq!(request["params"]["threadId"], "old");
                    socket.send(Message::text(json!({"id":9,"result":{"status":status}}).to_string())).unwrap();
                    if !free { break; }
                }
            });
            let mut socket = Socket::from_raw_socket(client, tungstenite::protocol::Role::Client, None);
            let patience = if free { Duration::from_secs(2) } else { Duration::ZERO };
            assert_eq!(wait_for_unload(&mut socket, "old", patience).is_ok(), free);
            peer.join().unwrap();
        }
    }

    #[test]
    fn only_effective_developer_instructions_are_extended() {
        let read = json!({"config": {"developer_instructions":"user\n"}, "layers":[{"developer_instructions":"ignored"}]});
        assert_eq!(instructions(&read, "role").unwrap(), "user\n\n\nrole");
        for config in [
            json!({"developer_instructions":null}),
            json!({"developer_instructions":""}),
        ] {
            assert_eq!(
                instructions(&json!({"config":config}), "role").unwrap(),
                "role"
            );
        }
        for read in [
            json!({}),
            json!({"config":null}),
            json!({"config":{"developer_instructions":42}}),
        ] {
            assert!(instructions(&read, "role").is_none());
        }
    }

    #[test]
    fn a_project_that_may_become_trusted_on_start_keeps_its_instructions() {
        let read = json!({"config":{"developer_instructions":"user"}, "layers":[
            {"name":{"type":"project"},"disabledReason":"untrusted","config":{"developer_instructions":"project"}}
        ]});
        assert!(instructions(&read,"role").is_none());
        assert!(instructions(&json!({"config":{}}), "role").is_none());
    }

    #[test]
    fn remote_tools_accept_upgrades_and_check_the_server_version() {
        let schemas = remote_tools().unwrap();
        assert_eq!(schemas[0]["name"], "codex_tui");
        assert_eq!(schemas[0]["tools"].as_array().unwrap().len(), 6);
        for version in [
            "0.177.0",
            "0.178.0",
            "0.179.0",
            "0.179.1",
            "0.180.0-alpha.8",
            "0.180.0",
            "1.0.0",
        ] {
            let init = json!({"userAgent": format!("keepdeck/{version} (macOS)")});
            assert_eq!(server_version(&init).unwrap().to_string(), version);
        }
        for agent in [
            "",
            "keepdeck/invalid",
            "keepdeck/0.99.0",
            "keepdeck/0.177.0-beta",
            "other/0.176.1 keepdeck/0.179.0",
        ] {
            assert!(server_version(&json!({"userAgent":agent})).is_err());
        }
        assert!(server_version(&Value::Null).is_err());
    }

    #[test]
    fn resume_and_fork_open_without_history_and_start_offers_the_remote_tools() {
        let mut params = json!({"cwd":"/w"});
        assert_eq!(open(&Operation::Start, &mut params).unwrap(), "thread/start");
        assert_eq!(params["dynamicTools"], remote_tools().unwrap());
        assert!(params.get("excludeTurns").is_none());
        assert!(params.get("threadId").is_none());
        for (operation, method) in [
            (Operation::Resume { id: "t".into() }, "thread/resume"),
            (Operation::Fork { id: "t".into() }, "thread/fork"),
        ] {
            let mut params = json!({"cwd":"/w"});
            assert_eq!(open(&operation, &mut params).unwrap(), method);
            assert_eq!(params, json!({"cwd":"/w","threadId":"t","excludeTurns":true}));
        }
    }

    // Codex sends a reply as one frame. A long conversation's frame is far
    // past tungstenite's 16 MiB default; the control socket must still read it.
    #[test]
    fn a_reply_in_one_frame_over_the_default_limit_is_read() {
        let (client, server) = UnixStream::pair().unwrap();
        let big = "a".repeat(20 << 20);
        let echo = big.clone();
        let peer = std::thread::spawn(move || {
            let mut socket = tungstenite::accept(server).unwrap();
            let request: Value = serde_json::from_str(socket.read().unwrap().to_text().unwrap()).unwrap();
            let reply = json!({"id":request["id"], "result":{"text":echo}});
            socket.send(Message::text(reply.to_string())).unwrap();
        });
        let (mut socket, _) =
            client_with_config("ws://localhost/", client, Some(socket_config())).unwrap();
        let result = rpc(&mut socket, 7, "thread/resume", json!({})).unwrap();
        assert_eq!(result["text"].as_str().map(str::len), Some(big.len()));
        peer.join().unwrap();
    }

    #[test]
    fn a_fork_reads_the_pair_of_its_source_or_refuses() {
        let unread = Err("Cannot read the model settings of the source conversation");
        let unreported = Err("This Codex does not report the model settings of a conversation");
        let unsaved = || json!({"id":"s","model":null,"reasoningEffort":null});
        // The turns are asked for only when the model is null.
        for (thread, turns, expected) in [
            (json!({"id":"s","model":"m","reasoningEffort":"high"}), None, Ok(Some(("m", Some("high"))))),
            (json!({"id":"s","model":"m","reasoningEffort":null}), None, Ok(Some(("m", None)))),
            (json!({"id":"s","model":"m"}), None, unreported),
            (json!({"id":"s","reasoningEffort":"high"}), None, unreported),
            (json!({"id":"s","model":"","reasoningEffort":"high"}), None, unread),
            (json!({"id":"other","model":"m","reasoningEffort":"high"}), None, unread),
            (unsaved(), Some(json!([])), Ok(None)),
            (unsaved(), Some(json!([{"id":"turn"}])), unread),
        ] {
            let (client, server) = UnixStream::pair().unwrap();
            let read = json!({"thread":thread});
            let peer = std::thread::spawn(move || {
                let role = tungstenite::protocol::Role::Server;
                let mut socket = Socket::from_raw_socket(server, role, None);
                let page = turns.map(|turns| ("thread/turns/list", json!({"data":turns})));
                for (method, result) in std::iter::once(("thread/read", read)).chain(page) {
                    let request: Value =
                        serde_json::from_str(socket.read().unwrap().to_text().unwrap()).unwrap();
                    assert_eq!(request["method"], method);
                    assert_eq!(request["params"]["threadId"], "s");
                    let reply = json!({"id":request["id"], "result":result});
                    socket.send(Message::text(reply.to_string())).unwrap();
                }
            });
            let role = tungstenite::protocol::Role::Client;
            let read = source_pair(&mut Socket::from_raw_socket(client, role, None), "s");
            peer.join().unwrap();
            let read = read.as_ref().map(|pair| {
                pair.as_ref().map(|pair| (pair.model.as_str(), pair.effort.as_deref()))
            });
            assert_eq!(read.map_err(String::as_str), expected, "{thread}");
        }
    }

    /// A stock app-server, the one KEEPDECK_TEST_CODEX names (0.177.0 or
    /// later), in a disposable CODEX_HOME holding `config`. No model is
    /// contacted. Stopped when dropped.
    pub(super) struct RealServer {
        pub home: tempfile::TempDir,
        pub socket: std::path::PathBuf,
        process: keepdeck_proc::Helper,
    }

    impl RealServer {
        /// None when the test has not opted in.
        pub fn start(config: &str) -> Option<Self> {
            let binary = std::env::var("KEEPDECK_TEST_CODEX").ok()?;
            let home = tempfile::tempdir_in("/tmp").unwrap();
            std::fs::write(home.path().join("config.toml"), config).unwrap();
            let socket = home.path().join("s");
            let process = Self::listen(&binary, home.path(), &socket);
            Some(Self { home, socket, process })
        }

        fn listen(binary: &str, home: &Path, socket: &Path) -> keepdeck_proc::Helper {
            let mut command = std::process::Command::new(binary);
            command
                .args(["app-server", "--listen", &format!("unix://{}", socket.display())])
                .env("CODEX_HOME", home)
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null());
            keepdeck_proc::spawn(&mut command).unwrap()
        }

        /// A new process on the same home, with no conversation loaded.
        fn restart(&mut self) {
            self.process.kill_tree();
            let _ = self.process.wait();
            let _ = std::fs::remove_file(&self.socket);
            let binary = std::env::var("KEEPDECK_TEST_CODEX").unwrap();
            self.process = Self::listen(&binary, self.home.path(), &self.socket);
        }
    }

    impl Drop for RealServer {
        fn drop(&mut self) {
            self.process.kill_tree();
            let _ = self.process.wait();
        }
    }

    /// An initialized client at `path`, once something listens there.
    pub(super) fn real_client(path: &Path) -> Socket {
        let end = Instant::now() + Duration::from_secs(20);
        let stream = loop {
            match UnixStream::connect(path) {
                Ok(stream) => break stream,
                Err(_) if Instant::now() < end => std::thread::sleep(Duration::from_millis(100)),
                Err(error) => panic!("no app-server socket: {error}"),
            }
        };
        stream.set_read_timeout(Some(Duration::from_secs(30))).unwrap();
        let (mut socket, _) =
            client_with_config("ws://localhost/", stream, Some(socket_config())).unwrap();
        let init = json!({"clientInfo":{"name":"keepdeck-test","version":"0"},
            "capabilities":{"experimentalApi":true}});
        rpc(&mut socket, 1, "initialize", init).unwrap();
        socket.send(Message::text(r#"{"method":"initialized"}"#)).unwrap();
        socket
    }

    /// A new conversation with one turn of history, recorded without a model.
    fn one_turn(socket: &mut Socket) -> String {
        let started = rpc(socket, 2, "thread/start", json!({"cwd":"/tmp"})).unwrap();
        let id = started["thread"]["id"].as_str().unwrap().to_owned();
        rpc(socket, 3, "thread/name/set", json!({"threadId":id,"name":"history"})).unwrap();
        rpc(socket, 4, "thread/shellCommand", json!({"threadId":id,"command":"echo history"}))
            .unwrap();
        loop {
            let Message::Text(text) = socket.read().unwrap() else { continue };
            if serde_json::from_str::<Value>(&text).unwrap()["method"] == "turn/completed" {
                return id;
            }
        }
    }

    #[test]
    fn a_real_codex_resumes_and_forks_a_conversation_without_its_history() {
        let Some(server) = RealServer::start("model = \"gpt-5\"\n") else {
            return;
        };
        let connect = || real_client(&server.socket);
        let id = one_turn(&mut connect());
        let read = rpc(&mut connect(), 2, "thread/read", json!({"threadId":id,"includeTurns":true}))
            .unwrap();
        assert_eq!(read["thread"]["turns"].as_array().map(Vec::len), Some(1));

        for (n, operation) in [Operation::Resume { id: id.clone() }, Operation::Fork { id: id.clone() }]
            .into_iter()
            .enumerate()
        {
            let mut socket = connect();
            let mut params = json!({"cwd":"/tmp"});
            let method = open(&operation, &mut params).unwrap();
            let opened = rpc(&mut socket, 10 + n as u64, method, params).unwrap();
            assert_eq!(opened["thread"]["turns"], json!([]), "{method}");
            let opened_id = opened["thread"]["id"].as_str().unwrap();
            assert_eq!(opened_id == id, matches!(operation, Operation::Resume { .. }), "{method}");
        }
    }

    #[test]
    fn a_real_codex_forks_a_conversation_on_its_own_model_and_effort() {
        let config = "model = \"gpt-6.3-sol\"\nmodel_reasoning_effort = \"low\"\n";
        let Some(mut server) = RealServer::start(config) else {
            return;
        };
        let mut socket = real_client(&server.socket);
        let empty = rpc(&mut socket, 2, "thread/start", json!({"cwd":"/tmp"})).unwrap();
        let empty = empty["thread"]["id"].as_str().unwrap().to_owned();
        rpc(&mut socket, 3, "thread/name/set", json!({"threadId":empty,"name":"empty"})).unwrap();
        let id = one_turn(&mut socket);
        // The user picks another pair and sends nothing after it.
        let picked = json!({"threadId":id,"model":"gpt-6.3-astra","effort":"high"});
        rpc(&mut socket, 10, "thread/settings/update", picked).unwrap();
        let path = server.socket.clone();
        let fork = |source: &str, auto: bool| {
            let (mut control, _, version) = server_connection(&path).unwrap();
            let operation = Operation::Fork { id: source.to_owned() };
            let mut params = json!({"cwd":"/tmp","config":{"thread_unload_delay_secs":0}});
            let expected = settle(&mut control, &operation, auto, &mut params, &version).unwrap();
            let method = open(&operation, &mut params).unwrap();
            let fork = rpc(&mut control, 2, method, params).unwrap();
            assert_eq!(fork["thread"]["turns"], json!([]));
            assert_ne!(fork["thread"]["id"], source);
            expected.check(&fork).unwrap();
            (fork["model"].clone(), fork["reasoningEffort"].clone())
        };
        let picked = (json!("gpt-6.3-astra"), json!("high"));
        for auto in [false, true] {
            assert_eq!(fork(&id, auto), picked, "loaded, auto: {auto}");
        }
        drop(socket);
        server.restart();
        drop(real_client(&server.socket));
        for auto in [false, true] {
            assert_eq!(fork(&id, auto), picked, "on disk, auto: {auto}");
        }
        // Codex saves no pair before the first turn.
        assert_eq!(fork(&empty, false), (json!("gpt-6.3-sol"), json!("low")));
    }

    /// A shared pane's spawn request in `cwd`, as the page sends it.
    fn shared_pane(cwd: &Path) -> SpawnSpec {
        serde_json::from_value(json!({
            "service": {"plugin": "keepdeck.codex", "key": "k", "command": "codex", "args": [],
                "env": [], "ready": {"kind": "unixSocket", "prefix": "s"}, "clientFlag": "--remote"},
            "command": "codex", "cwd": cwd, "cols": 80, "rows": 24,
        }))
        .unwrap()
    }

    #[tokio::test]
    async fn only_a_pane_whose_configuration_the_relay_rewrites_is_pointed_at_it() {
        let repo = trust_relay::checkout::tests::repo();
        let profile = tempfile::tempdir_in("/tmp").unwrap();
        let socket = profile.path().join("codex.sock");
        let root = repo.root.to_str().unwrap();
        // The main checkout, untrusted under its real path and trusted under
        // another spelling: the server asks the real path first.
        let linked = repo.linked.join("repo");
        let saved = json!({"config": {"projects": {
            root: {"trust_level": "untrusted"},
            linked.to_str().unwrap(): {"trust_level": "trusted"},
        }}});
        // A worktree, a folder outside any repository, that other spelling,
        // and a configuration that could not be read.
        for (cwd, config) in [
            (&repo.worktree, Some(saved.clone())),
            (&repo.parent, Some(saved.clone())),
            (&linked, Some(saved.clone())),
            (&repo.root, None),
        ] {
            let mut spec = shared_pane(cwd);
            let started = relay(&mut spec, "/nowhere/s", profile.path(), config, None);
            assert!(started.is_some(), "{cwd:?}");
            assert_eq!(
                spec.service.unwrap().client_endpoint,
                Some(format!("unix://{}", socket.display()))
            );
            assert!(UnixStream::connect(&socket).is_ok());
        }
        let mut spec = shared_pane(&repo.root);
        assert!(relay(&mut spec, "/nowhere/s", profile.path(), Some(saved), None).is_none());
        assert_eq!(spec.service.unwrap().client_endpoint, None);
    }

    #[tokio::test]
    async fn early_report_has_no_authority_until_the_terminal_is_registered() {
        let peer = std::process::id();
        let grant = Arc::new(Grant {
            activation: Arc::new(Activation::new(PaneId(1), |_| Some(PaneId(1)))),
            pid: parent_of(peer).unwrap(),
            client: Secret::new("client-early"),
            hook: Secret::new("hook-early"),
            library: Secret::new("library-early"),
            control: Control::default(),
        });
        let weak = Arc::downgrade(&grant);
        REGISTRY.lock().unwrap().push(weak.clone());
        let report = || hook(Some(peer), None, &grant.hook, "conversation");
        // Before the RPC response, then after the ID is known but before
        // PTY admission. Discovery alone may run during preparation.
        assert_eq!(report(), None);
        grant.control.bind("conversation", false, None);
        assert_eq!(report(), None);
        let request = |method| {
            mcp(
                Some(peer),
                &grant.client,
                None,
                &json!({"method":method}).to_string(),
            )
        };
        assert_eq!(request("tools/list").unwrap().session, None);
        assert!(request("tools/call").is_none());
        grant.activation.activate(SessionId(17));
        assert_eq!(request("tools/list").unwrap().session, Some(SessionId(17)));
        // A live terminal still needs a verified call from its own thread.
        assert!(request("tools/call").is_none());
        grant.control.revoke(&grant);
        assert!(request("tools/list").is_none());
        assert_eq!(report(), None);
        REGISTRY.lock().unwrap().retain(|g| !g.ptr_eq(&weak));
    }
}
