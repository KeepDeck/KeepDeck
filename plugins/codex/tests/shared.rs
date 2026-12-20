//! Test-only adapter for the stock Codex TUI. A control connection creates
//! the thread, then stays subscribed while the TUI resumes it. It never
//! relays TUI messages or answers an approval.
use crate::session_machine::SessionMachine;
use keepdeck_lifecycle::domain::ids::PaneId;
use keepdeck_lifecycle_api::SessionId;
use keepdeck_pty::{parent_of, peer_pid, session_of};
use keepdeck_pty_sessions::domain::{sessions::Secret, wire::SpawnSpec};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
#[path = "launch.rs"]
mod launch;
#[path = "subscription.rs"]
mod subscription;
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::{Duration, Instant};
use subscription::Control;
use tungstenite::{Message, WebSocket};
use uuid::Uuid;

type Socket = WebSocket<UnixStream>;

// Remote TUI protocol snapshot. The integration test checks the entire
// declaration against the matching stock client, including input schemas.
fn remote_tools(initialized: &Value) -> Result<Value, String> {
    let version = initialized["userAgent"]
        .as_str()
        .and_then(|s| s.split_whitespace().next())
        .and_then(|s| s.rsplit_once('/'))
        .map(|(_, version)| version);
    match version {
        Some("0.179.0") => serde_json::from_str(include_str!("remote-tools-0.179.0.json"))
            .map_err(|_| "invalid Codex TUI schemas".into()),
        _ => Err("unsupported Codex version for the shared TUI trial".into()),
    }
}
static REGISTRY: Mutex<Vec<Weak<Grant>>> = Mutex::new(Vec::new());
static HARNESS: AtomicBool = AtomicBool::new(false);

pub(crate) fn enable() {
    launch::run_if_waiting();
    HARNESS.store(true, Ordering::Release);
}

pub(crate) struct Grant {
    pane: PaneId,
    pid: u32,
    client: Secret,
    hook: Secret,
    library: Secret,
    active: OnceLock<SessionId>,
    ready: tokio::sync::Notify,
    delay_activation: bool,
    revoked: AtomicBool,
    thread: OnceLock<String>,
    control: Control,
}

pub(crate) struct Trial {
    grant: Arc<Grant>,
    tasks: Vec<tokio::task::JoinHandle<()>>,
    profile: tempfile::TempDir,
    _lease: keepdeck_pty_sessions::infrastructure::ServiceLease,
}

impl Trial {
    pub fn activation(&self) -> Weak<Grant> {
        Arc::downgrade(&self.grant)
    }
}

impl Drop for Trial {
    fn drop(&mut self) {
        self.grant.control.revoke(&self.grant);
        for task in self.tasks.drain(..) {
            task.abort();
        }
        REGISTRY
            .lock()
            .unwrap()
            .retain(|g| !g.ptr_eq(&self.activation()));
    }
}

impl Grant {
    pub fn activate(self: &Arc<Self>, id: SessionId) {
        if self.delay_activation {
            let grant = Arc::downgrade(self);
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_secs(6)).await;
                if let Some(grant) = grant.upgrade() {
                    grant.register(id);
                }
            });
        } else {
            self.register(id);
        }
    }

    fn register(&self, id: SessionId) {
        if self.active.set(id).is_ok() {
            self.ready.notify_one();
        }
    }

    fn live(&self, sessions: &SessionMachine) -> bool {
        !self.revoked.load(Ordering::Acquire)
            && self.active.get().is_some_and(|id| {
                sessions
                    .machine
                    .state()
                    .borrow()
                    .value
                    .rows
                    .get(&id.0)
                    .is_some_and(|row| row.live() && row.tag.owner.pane() == Some(self.pane))
            })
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

pub(crate) fn mcp(
    sessions: &SessionMachine,
    peer: Option<u32>,
    client: Option<&Secret>,
    library: Option<&str>,
    line: &str,
) -> Option<(PaneId, Secret)> {
    let token = client?;
    let grant = lookup(|g| &g.client == token)?;
    if parent_of(peer?) != Some(grant.pid) {
        return None;
    }
    let request: Value = serde_json::from_str(line).ok()?;
    // Codex enumerates tools before thread/start returns.
    match request["method"].as_str()? {
        "initialize" | "notifications/initialized" | "tools/list" | "server/discover"
            if grant.active.get().is_none() || grant.live(sessions) => {}
        "tools/call"
            if grant.live(sessions)
                && grant.control.verify(
                    &grant,
                    grant.thread.get()?,
                    library.unwrap_or("keepdeck"),
                    &request["params"],
                )
                && grant.live(sessions) => {}
        _ => return None,
    }
    (!grant.revoked.load(Ordering::Acquire)).then(|| (grant.pane, grant.library.clone()))
}

pub(crate) fn hook(
    sessions: &SessionMachine,
    peer: Option<u32>,
    reporter: Option<&str>,
    token: &Secret,
    thread: &str,
) -> Option<PaneId> {
    let grant = lookup(|g| &g.hook == token)?;
    if grant.active.get().is_none() {
        log::info!(
            "trial hook before terminal registration pane={}",
            grant.pane
        );
        return None;
    }
    let peer = peer?;
    if !grant.live(sessions)
        || grant.thread.get()?.as_str() != thread
        || reporter.is_some_and(|sender| sender.parse::<u32>().ok() != Some(grant.pid))
    {
        return None;
    }
    (session_of(peer).and_then(parent_of) == Some(grant.pid) || parent_of(peer) == Some(grant.pid))
        .then_some(grant.pane)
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

fn configure(
    spec: &SpawnSpec,
    servers: Vec<Value>,
    grant: &Grant,
    profile: &std::path::Path,
) -> Result<Value, String> {
    let mut config = json!({});
    for entry in servers {
        let name = entry["name"].as_str().ok_or("missing name")?;
        let socket = entry["args"][1].as_str().ok_or("expected shim")?;
        let mut args = vec!["--mcp-shim", socket];
        if entry["libraryToolServer"] == true {
            args.extend(["--library", name]);
        } else if name != "keepdeck" {
            return Err("unmanaged MCP".into());
        }
        let env = json!({"token": grant.client.expose()}).to_string();
        config[format!("mcp_servers.{name}")] = json!({
            "command": entry["command"], "args": args, "env":{"KEEPDECK_BRIDGE":env}
        });
    }
    let raw = &spec
        .env
        .iter()
        .find(|(k, _)| k == "KEEPDECK_BRIDGE")
        .ok_or("missing bridge")?
        .1;
    let mut bridge: Value = serde_json::from_str(raw).map_err(|_| "invalid bridge")?;
    bridge["token"] = grant.hook.expose().into();
    let file = profile.join("hook");
    std::fs::write(&file, bridge.to_string()).map_err(|_| "fixture write failed")?;
    let mut trust = json!({});
    for (event, key, script, ask, index) in [
        ("SessionStart", "session_start", "session", "", 0),
        ("SessionStart", "session_start", "status", " --ask", 1),
        (
            "UserPromptSubmit",
            "user_prompt_submit",
            "status",
            " --ask",
            0,
        ),
        ("Stop", "stop", "status", " --ask", 0),
    ] {
        let reporter = concat!(env!("CARGO_MANIFEST_DIR"), "/../plugins/codex/resources");
        let command = format!(
            "KEEPDECK_BRIDGE=$(cat '{}') exec /bin/sh '{reporter}/kd-{script}-hook.sh' codex{ask}",
            file.display()
        );
        let fingerprint = json!({"event_name":key,"hooks":[{"async":false,"command":command,"timeout":600,"type":"command"}]});
        let hash = format!(
            "sha256:{:x}",
            Sha256::digest(serde_json::to_vec(&fingerprint).unwrap())
        );
        trust[format!("/<session-flags>/config.toml:{key}:0:{index}")] =
            json!({"trusted_hash":hash});
        let group = &mut config[format!("hooks.{event}")];
        if index == 0 {
            *group = json!([{"hooks":[]}]);
        }
        group[0]["hooks"]
            .as_array_mut()
            .unwrap()
            .push(json!({"type":"command","command":command}));
    }
    config["hooks.state"] = trust;
    Ok(config)
}

pub(crate) async fn prepare(
    sessions: &SessionMachine,
    pane: Option<PaneId>,
    mut spec: SpawnSpec,
) -> Result<(SpawnSpec, Option<Trial>), String> {
    if !HARNESS.load(Ordering::Acquire) {
        return Ok((spec, None));
    }
    let Some(index) = spec
        .env
        .iter()
        .position(|(key, _)| key == "KD_TRIAL_SERVERS")
    else {
        return Ok((spec, None));
    };
    let servers: Vec<Value> =
        serde_json::from_str(&spec.env.remove(index).1).map_err(|_| "invalid trial")?;
    let plan = spec.service.as_ref().ok_or("missing shared recipe")?;
    if plan.plugin != "keepdeck.codex" || plan.command != "node" {
        return Err("expected isolated fixture".into());
    }
    let lease = sessions.acquire_service(plan).await?;
    let sessions = sessions.clone();
    tokio::task::spawn_blocking(move || {
        let address = lease.address()?;
        let stream = UnixStream::connect(address.strip_prefix("unix://").ok_or("invalid socket")?)
            .map_err(|_| "connection failed")?;
        let pid = peer_pid(&stream).ok_or("no pid")?;
        stream
            .set_read_timeout(Some(Duration::from_secs(15)))
            .map_err(|_| "no timeout")?;
        stream
            .set_write_timeout(Some(Duration::from_secs(15)))
            .map_err(|_| "no timeout")?;
        let (mut socket, _) =
            tungstenite::client("ws://localhost/", stream).map_err(|_| "bad handshake")?;
        let initialized = rpc(
            &mut socket,
            1,
            "initialize",
            json!({
                "clientInfo":{"name":"keepdeck","version":"0.1.0","title":"KeepDeck"},
                "capabilities":{"experimentalApi":true}
            }),
        )?;
        let tools = remote_tools(&initialized)?;
        socket
            .send(Message::text(r#"{"method":"initialized"}"#))
            .map_err(|_| "init failed")?;
        let delay_activation = spec
            .env
            .iter()
            .position(|(key, _)| key == "KD_TRIAL_DELAY")
            .is_some_and(|i| spec.env.remove(i).1 == "1");
        let grant = Arc::new(Grant {
            pane: pane.ok_or("no pane")?,
            pid,
            client: Secret::new(Uuid::new_v4().to_string()),
            hook: Secret::new(Uuid::new_v4().to_string()),
            library: Secret::new(spec.secrets.mcp.as_deref().ok_or("no library")?),
            active: OnceLock::new(),
            ready: Default::default(),
            delay_activation,
            thread: OnceLock::new(),
            revoked: AtomicBool::new(false),
            control: Control::default(),
        });
        let profile = tempfile::tempdir_in("/tmp").map_err(|_| "cannot prepare fixture")?;
        let config = configure(&spec, servers, &grant, profile.path())?;
        let mut trial = Trial {
            tasks: Vec::new(),
            grant,
            profile,
            _lease: lease,
        };
        REGISTRY.lock().unwrap().push(trial.activation());
        let auto = spec
            .env
            .iter()
            .any(|(key, value)| key == "KD_TRIAL_AUTO" && value == "true");

        let mut params = json!({
            "cwd":spec.cwd, "config":config,
            "approvalPolicy": if auto {"never"} else {"on-request"},
            "sandbox": if auto {"danger-full-access"} else {"workspace-write"}
        });
        let resume = spec
            .env
            .iter()
            .position(|(key, _)| key == "KD_TRIAL_RESUME")
            .map(|i| spec.env.remove(i).1);
        let method = if let Some(id) = &resume {
            if lookup(|g| g.thread.get() == Some(id)).is_some() {
                return Err("conversation still in use".into());
            }
            params["threadId"] = json!(id);
            "thread/resume"
        } else {
            params["dynamicTools"] = tools;
            "thread/start"
        };
        let result = rpc(&mut socket, 2, method, params)?;
        let id = result["thread"]["id"].as_str().ok_or("missing thread")?;
        if resume.as_deref().is_some_and(|expected| expected != id) {
            return Err("resumed a different conversation".into());
        }
        let _ = trial.grant.thread.set(id.into());
        if resume.is_none() {
            rpc(
                &mut socket,
                3,
                "thread/name/set",
                json!({"threadId":id,"name":"KeepDeck test"}),
            )?;
        }
        trial.tasks.push(
            subscription::subscribe(trial.grant.clone(), socket).map_err(|_| "cannot subscribe")?,
        );
        spec.args.extend(["resume".to_owned(), id.to_owned()]);
        trial.tasks.push(launch::stage(
            &mut spec,
            trial.profile.path(),
            sessions,
            trial.grant.clone(),
        )?);
        Ok((spec, Some(trial)))
    })
    .await
    .map_err(|_| "preparation failed")?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_verified_server_version_gets_remote_tool_schemas() {
        let schemas = remote_tools(&json!({"userAgent":"keepdeck/0.179.0 (macOS)"})).unwrap();
        assert_eq!(schemas[0]["name"], "codex_tui");
        assert_eq!(schemas[0]["tools"].as_array().unwrap().len(), 6);
        for agent in [
            "",
            "keepdeck/0.179.0-beta",
            "other/0.180.0 keepdeck/0.179.0",
        ] {
            assert!(remote_tools(&json!({"userAgent":agent})).is_err());
        }
        assert!(remote_tools(&Value::Null).is_err());
    }

    #[tokio::test]
    async fn early_report_has_no_authority_until_the_terminal_is_registered() {
        let sessions = SessionMachine::start();
        let peer = std::process::id();
        let grant = Arc::new(Grant {
            pane: PaneId(1),
            pid: parent_of(peer).unwrap(),
            client: Secret::new("client-early"),
            hook: Secret::new("hook-early"),
            library: Secret::new("library-early"),
            active: OnceLock::new(),
            ready: Default::default(),
            delay_activation: false,
            thread: OnceLock::new(),
            revoked: AtomicBool::new(false),
            control: Control::default(),
        });
        let weak = Arc::downgrade(&grant);
        REGISTRY.lock().unwrap().push(weak.clone());
        let report = || hook(&sessions, Some(peer), None, &grant.hook, "conversation");
        // Before the RPC response, then after the ID is known but before
        // PTY admission. Discovery alone may run during preparation.
        assert_eq!(report(), None);
        grant.thread.set("conversation".to_owned()).unwrap();
        assert_eq!(report(), None);
        let request = |method| {
            mcp(
                &sessions,
                Some(peer),
                Some(&grant.client),
                None,
                &json!({"method":method}).to_string(),
            )
        };
        assert!(request("tools/list").is_some());
        assert!(request("tools/call").is_none());
        grant.control.revoke(&grant);
        assert!(request("tools/list").is_none());
        assert_eq!(report(), None);
        REGISTRY.lock().unwrap().retain(|g| !g.ptr_eq(&weak));
    }
}
