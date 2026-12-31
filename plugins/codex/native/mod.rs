//! Built-in adapter for the stock Codex TUI. A control connection creates
//! the thread, then stays subscribed while the TUI resumes it. It never
//! answers an approval. A pane whose TUI would misread its folder's trust
//! reaches the server through a trust relay (`trust_relay`), which rewrites
//! the reply. A team pane also uses it to follow user starts after /new.
use crate::{
    bridge::{Inbound, AGENT_STATUS_EVENT},
    service_client::{Adapter, Connected, McpAdmission, Request},
};
use keepdeck_lifecycle_api::{ModelChoice, PaneId, SessionId};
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

/// Ask for a conversation on `choice`: Codex takes what is not named here from
/// the user's configuration.
fn choose(params: &mut Value, choice: &ModelChoice) {
    params["model"] = json!(choice.id);
    if let Some(effort) = &choice.effort {
        params["config"]["model_reasoning_effort"] = json!(effort);
    }
}

/// The model and the effort the server names for a conversation. None when it
/// names no model; no effort when the conversation leaves it to the
/// configuration.
fn named_pair(said: &Value) -> Result<Option<ModelChoice>, ()> {
    let text = |value: &Value| match value {
        Value::Null => Ok(None),
        Value::String(text) if !text.is_empty() => Ok(Some(text.clone())),
        _ => Err(()),
    };
    let effort = text(&said["reasoningEffort"])?;
    Ok(text(&said["model"])?.map(|id| ModelChoice { id, effort }))
}

/// The pair of a saved conversation. The server answers for one it has not
/// loaded too, and with a change made after the last turn. None when Codex has
/// saved no pair, as before the first message: its own resume then opens on the
/// configuration as well.
fn source_pair(socket: &mut Socket, id: &str) -> Result<Option<ModelChoice>, String> {
    const UNREAD: &str = "Cannot read the model settings of the source conversation";
    const UNREPORTED: &str = "This Codex does not report the model settings of a conversation";
    let params = json!({"threadId":id, "includeTurns":false});
    let read = rpc(socket, 8, "thread/read", params).map_err(|_| UNREAD)?;
    let thread = &read["thread"];
    if thread["id"] != id {
        return Err(UNREAD.into());
    }
    if thread.get("model").is_none() || thread.get("reasoningEffort").is_none() {
        return Err(UNREPORTED.into());
    }
    named_pair(thread).map_err(|()| UNREAD.into())
}

/// What the reply that opens a conversation must repeat.
struct Expected {
    /// The project's permissions, as `fresh_permissions` returned them.
    permissions: Option<Value>,
    /// The pair of the conversation a fork was made from, if it has one.
    pair: Option<ModelChoice>,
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
            result["model"] != pair.id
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
            choose(params, pair);
        } else {
            log::info!("Codex saved no model for the source conversation, so its fork opens on the configured one");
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

/// Save a new conversation, with the pair it was started on when that was
/// chosen. Codex keeps an empty conversation only once it has a name, and
/// saves a pair only for one it keeps: asked before, it agrees and saves
/// nothing, and the next server resumes on the user's configuration.
fn save(socket: &mut Socket, id: &str, chosen: Option<&ModelChoice>) -> Result<(), String> {
    let name = format!("KeepDeck · {}", id.rsplit('-').next().unwrap_or(id));
    rpc(socket, 3, "thread/name/set", json!({"threadId":id,"name":name}))?;
    if let Some(pair) = chosen {
        let mut params = json!({"threadId":id,"model":pair.id});
        if let Some(effort) = &pair.effort {
            params["effort"] = json!(effort);
        }
        rpc(socket, 10, "thread/settings/update", params)?;
    }
    Ok(())
}

fn connect(request: Request<'_>) -> Result<Connected, String> {
    let Request {
        spec,
        config,
        address,
        profile,
        activation,
        publish,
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
        control: Control::reporting(pid, publish),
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
    // A resume and a fork go on with the pair of their conversation.
    let choice = spec.model_choice.as_ref().filter(|_| starts);
    if let Some(choice) = choice {
        choose(&mut params, choice);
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
    // What Codex says the chosen conversation runs on.
    let held = match choice {
        Some(_) => named_pair(&result)
            .map_err(|()| "Cannot read the model settings of the new conversation")?,
        None => None,
    };
    // An effort nobody chose is the configuration's, and nobody's to confirm.
    let applied = held.clone().map(|held| ModelChoice {
        effort: held.effort.filter(|_| choice.is_some_and(|choice| choice.effort.is_some())),
        ..held
    });
    connection.grant.control.bind(id, installed, None);
    connection.grant.control.runs_on(None, id, &result["model"], &result["reasoningEffort"]);
    // A resumed thread can already be working when the RPC returns.
    // The control connection consumes any earlier notifications in rpc.
    if result["thread"]["status"]["type"] == "active" {
        connection.grant.control.observe(None, json!({
            "method":"thread/status/changed",
            "params":{"threadId":id, "status":result["thread"]["status"]}
        }));
    }
    if starts {
        save(&mut socket, id, held.as_ref())?;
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
    Ok(Connected { client: Box::new(connection), applied })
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
        for (thread, expected) in [
            (json!({"id":"s","model":"m","reasoningEffort":"high"}), Ok(Some(("m", Some("high"))))),
            (json!({"id":"s","model":"m","reasoningEffort":null}), Ok(Some(("m", None)))),
            (json!({"id":"s","model":"m"}), unreported),
            (json!({"id":"s","reasoningEffort":"high"}), unreported),
            (json!({"id":"s","model":"","reasoningEffort":"high"}), unread),
            (json!({"id":"s","model":"m","reasoningEffort":""}), unread),
            (json!({"id":"other","model":"m","reasoningEffort":"high"}), unread),
            (json!({"id":"s","model":null,"reasoningEffort":null}), Ok(None)),
        ] {
            let (client, server) = UnixStream::pair().unwrap();
            let result = json!({"thread":thread});
            // Answers one request and hangs up: a second one would fail.
            let peer = std::thread::spawn(move || {
                let role = tungstenite::protocol::Role::Server;
                let mut socket = Socket::from_raw_socket(server, role, None);
                let request: Value =
                    serde_json::from_str(socket.read().unwrap().to_text().unwrap()).unwrap();
                assert_eq!(request["method"], "thread/read");
                assert_eq!(request["params"]["threadId"], "s");
                let reply = json!({"id":request["id"], "result":result});
                socket.send(Message::text(reply.to_string())).unwrap();
            });
            let role = tungstenite::protocol::Role::Client;
            let read = source_pair(&mut Socket::from_raw_socket(client, role, None), "s");
            peer.join().unwrap();
            let read = read.as_ref().map(|pair| {
                pair.as_ref().map(|pair| (pair.id.as_str(), pair.effort.as_deref()))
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
        let shell_only = one_turn(&mut socket);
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
            let id = fork["thread"]["id"].as_str().expect("the fork has an id");
            assert!(!id.is_empty() && id != source, "{id:?}");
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
        // Codex saves no pair before the first message.
        for source in [&empty, &shell_only] {
            assert_eq!(fork(source, false), (json!("gpt-6.3-sol"), json!("low")));
        }
    }

    fn connected(
        path: &Path,
        folder: &Path,
        operation: Value,
        choice: Option<&ModelChoice>,
    ) -> Result<(Connected, String), String> {
        connected_telling(path, folder, operation, choice, Box::new(|_, _, _| {}))
    }

    /// Connect a pane in `folder` to the server at `path`, as the host does for
    /// `operation` with `choice`; the conversation its terminal resumes too.
    fn connected_telling(
        path: &Path,
        folder: &Path,
        operation: Value,
        choice: Option<&ModelChoice>,
        publish: crate::service_client::Publish,
    ) -> Result<(Connected, String), String> {
        let pane = PaneId(1);
        let profile = tempfile::tempdir_in("/tmp").unwrap();
        let mut spec = shared_pane(folder);
        spec.model_choice = choice.cloned();
        spec.secret = Some("made-up".into());
        let bridge = json!({"pane":pane.to_string(), "token":"made-up"}).to_string();
        spec.env = vec![("KEEPDECK_BRIDGE".into(), bridge)];
        let config = json!({"socket":"/nowhere", "library":["notes"], "auto":true,
            "operation":operation, "role":null});
        let connected = connect(Request {
            spec: &mut spec,
            config: &config.to_string(),
            address: &format!("unix://{}", path.display()),
            profile: profile.path(),
            activation: Arc::new(Activation::new(pane, |_| None)),
            publish,
            table: Weak::new(),
        })?;
        let [.., resume, id] = &spec.args[..] else { panic!("{:?}", spec.args) };
        assert_eq!(resume, "resume");
        Ok((connected, id.clone()))
    }

    fn pair(id: &str, effort: Option<&str>) -> ModelChoice {
        ModelChoice { id: id.into(), effort: effort.map(Into::into) }
    }

    /// A server for one connection at `path` that opens every conversation
    /// with `opened` and refuses the method `refuses`. Answers what it was
    /// asked, once the client is gone.
    fn scripted(
        path: &Path,
        opened: Value,
        refuses: &'static str,
    ) -> std::thread::JoinHandle<Vec<(String, Value)>> {
        let listener = std::os::unix::net::UnixListener::bind(path).unwrap();
        std::thread::spawn(move || {
            let mut socket = tungstenite::accept(listener.accept().unwrap().0).unwrap();
            let mut asked = Vec::new();
            while let Ok(message) = socket.read() {
                let Message::Text(text) = message else { continue };
                let request: Value = serde_json::from_str(&text).unwrap();
                let method = request["method"].as_str().unwrap().to_owned();
                let result = match method.as_str() {
                    "initialize" => json!({"userAgent":"keepdeck/0.180.0 (test)"}),
                    "thread/start" | "thread/resume" => opened.clone(),
                    "thread/unsubscribe" => json!({"status":"notLoaded"}),
                    "config/read" => json!({"config":{}}),
                    _ => json!({}),
                };
                if !request["id"].is_null() {
                    let kind = if method == refuses { "error" } else { "result" };
                    let reply = json!({"id":request["id"], kind:result});
                    socket.send(Message::text(reply.to_string())).unwrap();
                }
                asked.push((method, request["params"].clone()));
            }
            asked
        })
    }

    #[tokio::test]
    async fn a_start_asks_for_the_chosen_pair_and_answers_with_the_one_codex_names() {
        let said = |model: Value, effort: Value| json!({"thread":{"id":"t-1"},"model":model,"reasoningEffort":effort});
        let (high, plain) = (pair("m", Some("high")), pair("m", None));
        for (choice, opened, saved, applied) in [
            (None, said(json!("sol"), json!("low")), None, None),
            (Some(&high), said(json!("m"), json!("high")), Some(json!({"threadId":"t-1","model":"m","effort":"high"})), Some(high.clone())),
            // The effort of the configuration is saved, and not compared.
            (Some(&plain), said(json!("m"), json!("low")), Some(json!({"threadId":"t-1","model":"m","effort":"low"})), Some(plain.clone())),
            (Some(&plain), said(json!("m"), Value::Null), Some(json!({"threadId":"t-1","model":"m"})), Some(plain.clone())),
            (Some(&high), said(json!("sol"), json!("low")), Some(json!({"threadId":"t-1","model":"sol","effort":"low"})), Some(pair("sol", Some("low")))),
            (Some(&high), said(json!("m"), Value::Null), Some(json!({"threadId":"t-1","model":"m"})), Some(plain.clone())),
            (Some(&high), said(Value::Null, Value::Null), None, None),
        ] {
            let folder = tempfile::tempdir_in("/tmp").unwrap();
            let path = folder.path().join("s");
            let server = scripted(&path, opened.clone(), "");
            let (connection, id) = connected(&path, folder.path(), json!({"kind":"start"}), choice).unwrap();
            assert_eq!(id, "t-1");
            assert_eq!(connection.applied, applied, "{choice:?} {opened}");
            drop(connection);
            let asked = tokio::task::spawn_blocking(|| server.join().unwrap()).await.unwrap();
            let methods: Vec<_> = asked.iter().map(|(method, _)| method.as_str()).collect();
            let update = saved.is_some().then_some("thread/settings/update");
            let expected: Vec<_> = ["initialize", "initialized", "thread/start", "thread/name/set"]
                .into_iter().chain(update).chain(["config/read"]).collect();
            assert_eq!(methods, expected, "{choice:?} {opened}");
            let start = &asked[2].1;
            assert_eq!(start["config"][config::LIST_CHANGED], true);
            // Only the deck's own server skips Codex's approval check.
            let approval = |name| start["config"][name].get("default_tools_approval_mode");
            assert_eq!(approval("mcp_servers.keepdeck"), Some(&json!("approve")));
            assert_eq!(approval("mcp_servers.notes"), None);
            assert_eq!(start.get("model"), choice.map(|choice| json!(choice.id)).as_ref());
            let effort = choice.and_then(|choice| choice.effort.as_ref());
            assert_eq!(start["config"].get("model_reasoning_effort"), effort.map(|effort| json!(effort)).as_ref());
            if let Some(saved) = saved {
                assert_eq!(asked[4].1, saved);
            }
        }
    }

    #[tokio::test]
    async fn a_pair_codex_misreports_or_does_not_save_starts_nothing() {
        for (effort, refuses, why) in [
            (json!(""), "", "Cannot read the model settings of the new conversation"),
            (json!("high"), "thread/settings/update", "thread/settings/update refused"),
        ] {
            let folder = tempfile::tempdir_in("/tmp").unwrap();
            let path = folder.path().join("s");
            let _server = scripted(&path, json!({"thread":{"id":"t-1"},"model":"m","reasoningEffort":effort}), refuses);
            let start = connected(&path, folder.path(), json!({"kind":"start"}), Some(&pair("m", Some("high"))));
            assert_eq!(start.err().as_deref(), Some(why));
        }
    }

    #[tokio::test]
    async fn a_resume_goes_on_with_its_own_pair_and_confirms_none() {
        let folder = tempfile::tempdir_in("/tmp").unwrap();
        let path = folder.path().join("s");
        let server = scripted(&path, json!({"thread":{"id":"t-2"},"model":"m","reasoningEffort":"high"}), "");
        let resume = json!({"kind":"resume","id":"t-2"});
        let (connection, _) = connected(&path, folder.path(), resume, Some(&pair("m", Some("high")))).unwrap();
        assert_eq!(connection.applied, None);
        drop(connection);
        let asked = tokio::task::spawn_blocking(|| server.join().unwrap()).await.unwrap();
        assert!(asked.iter().all(|(method, params)| {
            method != "thread/settings/update" && params.get("model").is_none()
        }), "{asked:?}");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_real_codex_starts_on_the_chosen_pair_and_keeps_it_over_a_restart() {
        let config = "model = \"gpt-6.3-sol\"\nmodel_reasoning_effort = \"low\"\n";
        let Some(mut server) = RealServer::start(config) else {
            return;
        };
        drop(real_client(&server.socket));
        let folder = tempfile::tempdir_in("/tmp").unwrap();
        let start = |choice: Option<ModelChoice>| {
            let (connection, id) =
                connected(&server.socket, folder.path(), json!({"kind":"start"}), choice.as_ref()).unwrap();
            assert_eq!(connection.applied, choice);
            id
        };
        let started = [
            (start(Some(pair("gpt-6.3-astra", Some("high")))), pair("gpt-6.3-astra", Some("high"))),
            (start(Some(pair("gpt-6.3-astra", None))), pair("gpt-6.3-astra", Some("low"))),
        ];
        let plain = start(None);
        let mut socket = real_client(&server.socket);
        assert_eq!(source_pair(&mut socket, &plain), Ok(Some(pair("gpt-6.3-sol", Some("low")))));
        drop(socket);
        server.restart();
        let mut socket = real_client(&server.socket);
        for (n, (id, kept)) in started.into_iter().enumerate() {
            let resumed = rpc(&mut socket, 20 + n as u64, "thread/resume", json!({"threadId":id})).unwrap();
            assert_eq!(named_pair(&resumed), Ok(Some(kept)));
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_real_codex_tells_what_the_conversation_runs_on_at_its_opening_and_at_each_change() {
        let Some(server) = RealServer::start("model = \"gpt-6.3-sol\"\nmodel_reasoning_effort = \"low\"\n") else {
            return;
        };
        drop(real_client(&server.socket));
        let folder = tempfile::tempdir_in("/tmp").unwrap();
        let chosen = pair("gpt-6.3-sol", Some("low"));
        // The effort of the configuration is not saved, so a resume names none.
        for (before, effort) in [(None, json!("low")), (Some(Some(&chosen)), json!("low")), (Some(None), Value::Null)] {
            let mut operation = json!({"kind":"start"});
            if let Some(choice) = before {
                let (_, id) = connected(&server.socket, folder.path(), operation, choice).unwrap();
                operation = json!({"kind":"resume","id":id});
            }
            let (send, received) = std::sync::mpsc::channel();
            let publish = move |event: &'static str, _, report: Value| {
                if event == crate::bridge::AGENT_REPORT_EVENT {
                    let _ = send.send(json!([report["threadId"], report["model"], report["effort"]]));
                }
            };
            let (_connection, id) =
                connected_telling(&server.socket, folder.path(), operation, None, Box::new(publish)).unwrap();
            let next = || received.recv_timeout(Duration::from_secs(10)).unwrap();
            assert_eq!(next(), json!([id, "gpt-6.3-sol", effort]), "{before:?}");
            // The terminal is another client of the server.
            let mut terminal = real_client(&server.socket);
            rpc(&mut terminal, 2, "thread/resume", json!({"threadId":id,"excludeTurns":true})).unwrap();
            let plan = json!({"mode":"plan","settings":{"model":"gpt-6.3-astra","reasoning_effort":"medium","developer_instructions":null}});
            for (n, (change, model, effort)) in [
                (json!({"model":"gpt-6.3-astra","effort":"high"}), "gpt-6.3-astra", "high"),
                (json!({"effort":"low"}), "gpt-6.3-astra", "low"),
                (json!({"collaborationMode":plan}), "gpt-6.3-astra", "medium"),
            ]
            .into_iter()
            .enumerate()
            {
                let mut params = change;
                params["threadId"] = json!(id);
                rpc(&mut terminal, 10 + n as u64, "thread/settings/update", params).unwrap();
                assert_eq!(next(), json!([id, model, effort]), "{before:?}");
            }
        }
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
