//! On /new the TUI starts a thread on its own socket. Its request omits
//! the pane's reporters and MCP servers. Associate the reply with this
//! socket's request before admitting hooks or observing any tool calls.
use super::{config::LIST_CHANGED, instructions, Grant, REGISTRY};
use keepdeck_pty_sessions::domain::sessions::{CallerPlace, Standing};
use keepdeck_pty_sessions::infrastructure::table::Table;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex, Weak};
use uuid::Uuid;

pub(super) struct Pane {
    pub grant: Arc<Grant>,
    pub table: Weak<Table>,
    pub config: Value,
    pub role: String,
    pub server: std::path::PathBuf,
}

impl Pane {
    /// A private socket path alone does not identify a terminal.
    pub fn link(self: &Arc<Self>, pid: u32) -> Option<Link> {
        let session = self.grant.activation.live_session()?;
        let CallerPlace::Terminal {
            id,
            pane,
            standing: Standing::InTerminal,
        } = self.table.upgrade()?.locate(pid)
        else {
            return None;
        };
        (id == session.0 && pane == self.grant.activation.pane).then(|| Link {
            pane: self.clone(),
            id: Uuid::new_v4(),
            starts: Mutex::default(),
        })
    }
}

pub(super) struct Link {
    pane: Arc<Pane>,
    id: Uuid,
    starts: Mutex<HashMap<String, bool>>,
}

impl Drop for Link {
    fn drop(&mut self) {
        self.pane.grant.control.disconnected(self.id);
    }
}

fn from_folder(cwd: &Value, folder: &Path) -> bool {
    cwd.as_str()
        .and_then(|path| Path::new(path).canonicalize().ok())
        .as_deref()
        == Some(folder)
}

fn for_pane(request: &Value, folder: &Path) -> bool {
    let params = &request["params"];
    request["method"] == "thread/start"
        && params["threadSource"] == "user"
        && params["ephemeral"] == false
        && from_folder(&params["cwd"], folder)
}

fn patch(
    request: &mut Value,
    folder: &Path,
    config: &Value,
    role: &str,
    merged: Option<&str>,
) -> Option<bool> {
    if !for_pane(request, folder) {
        return None;
    }
    let params = &mut request["params"];
    let mut overrides = match &params["config"] {
        Value::Null => json!({}),
        Value::Object(o) => Value::Object(o.clone()),
        _ => return None,
    };
    for (name, value) in config.as_object()? {
        if name.starts_with("hooks.") || name.starts_with("mcp_servers.") {
            // Avoid overwriting an explicit client override or a nested
            // configuration whose merge rules only the server knows.
            if overrides.get(name).is_some() || overrides.get(name.split('.').next()?).is_some() {
                return None;
            }
            overrides[name] = value.clone();
        }
    }
    if overrides.get("thread_unload_delay_secs").is_none() {
        overrides["thread_unload_delay_secs"] = json!(0);
    }
    if overrides.get(LIST_CHANGED).is_none() && overrides.get("features").is_none() {
        if let Some(value) = config.get(LIST_CHANGED) {
            overrides[LIST_CHANGED] = value.clone();
        }
    }
    let text = match &params["developerInstructions"] {
        Value::Null
            if overrides.get("developer_instructions").is_none()
                && overrides.get("profile").is_none() =>
        {
            merged.map(str::to_owned)
        }
        Value::String(base) => {
            instructions(&json!({"config":{"developer_instructions":base}}), role)
        }
        _ => None,
    };
    params["config"] = overrides;
    if let Some(text) = text {
        params["developerInstructions"] = text.into();
        Some(true)
    } else {
        Some(false)
    }
}

impl Link {
    // A user may have changed developer instructions since this terminal
    // was opened. Read the folder on a separate socket so notifications
    // on either subscription keep flowing, even when the read fails.
    async fn fresh(&self, cwd: Value) -> Option<String> {
        let pane = self.pane.clone();
        let read = tokio::task::spawn_blocking(move || {
            let (mut socket, pid, _) = super::server_connection(&pane.server).ok()?;
            if pid != pane.grant.pid || !pane.grant.activation.live() {
                return None;
            }
            let read = super::rpc(
                &mut socket,
                7,
                "config/read",
                json!({"cwd":cwd,"includeLayers":true}),
            )
            .ok()?;
            instructions(&read, &pane.role)
        });
        tokio::time::timeout(std::time::Duration::from_secs(3), read)
            .await
            .ok()?
            .ok()?
    }

    pub async fn request(&self, payload: &[u8], folder: &Path) -> Option<Vec<u8>> {
        if !payload.windows(12).any(|s| s == b"thread/start") {
            return None;
        }
        let mut request: Value = serde_json::from_slice(payload).ok()?;
        let id = request.get("id")?;
        if !(id.is_string() || id.is_number()) || !self.pane.grant.activation.live() {
            return None;
        }
        let key = id.to_string();
        if !for_pane(&request, folder) {
            return None;
        }
        let params = &request["params"];
        let merged = if params["developerInstructions"].is_null() {
            self.fresh(params["cwd"].clone()).await
        } else {
            None
        };
        if !self.pane.grant.activation.live() {
            return None;
        }
        let mut starts = self.starts.lock().unwrap();
        if starts.len() >= 16 || starts.contains_key(&key) {
            return None;
        }
        let installed = patch(
            &mut request,
            folder,
            &self.pane.config,
            &self.pane.role,
            merged.as_deref(),
        )?;
        starts.insert(key, installed);
        Some(request.to_string().into_bytes())
    }

    pub fn response(&self, payload: &[u8], folder: &Path) {
        if super::subscription::text_delta(payload) {
            return;
        }
        let Ok(message) = serde_json::from_slice::<Value>(payload) else {
            return;
        };
        let grant = &self.pane.grant;
        if let Some(method) = message.get("method") {
            if message.get("id").is_none()
                && matches!(
                    method.as_str(),
                    Some(
                        "turn/started"
                            | "turn/completed"
                            | "item/started"
                            | "item/completed"
                            | "thread/settings/updated"
                    )
                )
            {
                grant.control.observe(Some(self.id), message);
            }
            return;
        }
        let Some(key) = message.get("id") else { return };
        let Some(installed) = self.starts.lock().unwrap().remove(&key.to_string()) else {
            return;
        };
        let result = &message["result"];
        let Some(id) = result["thread"]["id"].as_str().filter(|s| !s.is_empty()) else {
            return;
        };
        if message.get("error").is_some()
            || !from_folder(&result["cwd"], folder)
            || !grant.activation.live()
        {
            return;
        }
        let registry = REGISTRY.lock().unwrap();
        if registry
            .iter()
            .filter_map(Weak::upgrade)
            .any(|g| g.control.reserves(id))
        {
            return;
        }
        grant.control.bind(id, installed, Some(self.id));
        grant.control.runs_on(Some(self.id), id, &result["model"], &result["reasoningEffort"]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn link() -> Link {
        use keepdeck_lifecycle_api::{PaneId, SessionId};
        use keepdeck_pty_sessions::domain::sessions::Secret;
        use keepdeck_pty_sessions::infrastructure::client::Activation;
        let activation = Arc::new(Activation::new(PaneId(42), |_| Some(PaneId(42))));
        activation.activate(SessionId(78));
        let grant = Arc::new(Grant {
            activation,
            pid: 1,
            client: Secret::new("client"),
            hook: Secret::new("hook"),
            library: Secret::new("library"),
            control: Default::default(),
        });
        grant.control.bind("old", false, None);
        let pane = Arc::new(Pane {
            grant,
            table: Weak::new(),
            config: json!({"hooks.state":{}}),
            role: "role".into(),
            server: "/nonexistent".into(),
        });
        assert!(pane.link(std::process::id()).is_none());
        Link {
            pane,
            id: Uuid::new_v4(),
            starts: Mutex::default(),
        }
    }

    #[tokio::test]
    async fn each_new_thread_reads_the_current_folder_and_only_its_events_prove_calls() {
        let home = tempfile::tempdir_in("/tmp").unwrap();
        let folder = home.path().canonicalize().unwrap();
        let server = folder.join("server.sock");
        let listener = tokio::net::UnixListener::bind(&server).unwrap();
        let mut client = link();
        let pane = Arc::get_mut(&mut client.pane).unwrap();
        pane.server = server;
        let (tell, told) = std::sync::mpsc::channel();
        let publish = move |event: &'static str, _, report: Value| {
            if event == crate::bridge::AGENT_REPORT_EVENT {
                tell.send(json!([report["threadId"], report["model"], report["effort"]])).unwrap();
            }
        };
        let held = Arc::get_mut(&mut pane.grant).unwrap();
        held.pid = std::process::id();
        held.control = super::super::Control::reporting(held.pid, Box::new(publish));
        held.control.bind("old", false, None);
        let grant = &client.pane.grant;
        for (i, developer) in [json!("original"), json!("edited"), json!(false)]
            .into_iter()
            .enumerate()
        {
            let input = json!({"method":"thread/start","id":i,"params":{
                "cwd":folder,"threadSource":"user","ephemeral":false,"developerInstructions":null
            }})
            .to_string();
            let expected = developer.as_str().map(|text| format!("{text}\n\nrole"));
            let config = async {
                let (peer, _) = listener.accept().await.unwrap();
                let stream = peer.into_std().unwrap();
                stream.set_nonblocking(false).unwrap();
                stream
                    .set_read_timeout(Some(std::time::Duration::from_secs(3)))
                    .unwrap();
                let cwd = folder.clone();
                tokio::task::spawn_blocking(move || {
                    let mut socket = tungstenite::accept(stream).unwrap();
                    for method in ["initialize", "initialized", "config/read"] {
                        let request: Value =
                            serde_json::from_str(socket.read().unwrap().to_text().unwrap())
                                .unwrap();
                        assert_eq!(request["method"], method);
                        let result = match method {
                            "initialize" => json!({"userAgent":"codex/0.180.0"}),
                            "config/read" => {
                                assert_eq!(
                                    request["params"],
                                    json!({"cwd":cwd,"includeLayers":true})
                                );
                                json!({"config":{"developer_instructions":developer}})
                            }
                            _ => continue,
                        };
                        socket
                            .send(tungstenite::Message::text(
                                json!({"id":request["id"],"result":result}).to_string(),
                            ))
                            .unwrap();
                    }
                })
                .await
                .unwrap()
            };
            let (patched, ()) = tokio::time::timeout(std::time::Duration::from_secs(5), async {
                tokio::join!(client.request(input.as_bytes(), &folder), config)
            })
            .await
            .unwrap();
            let request: Value = serde_json::from_slice(&patched.unwrap()).unwrap();
            assert_eq!(request["params"]["developerInstructions"], json!(expected));
            assert_eq!(request["params"]["config"]["hooks.state"], json!({}));
            let thread = format!("new-{i}");
            let send = |value: Value| client.response(value.to_string().as_bytes(), &folder);
            send(json!({"id":i,"result":{"thread":{"id":thread},"cwd":folder,"model":"alpha","reasoningEffort":"low"}}));
            send(json!({"method":"thread/settings/updated","params":{"threadId":thread,
                "threadSettings":{"model":"beta","effort":"high"}}}));
            assert_eq!(told.try_recv().unwrap(), json!([thread, "alpha", "low"]));
            assert_eq!(told.try_recv().unwrap(), json!([thread, "beta", "high"]));
            assert_eq!(grant.control.installed(&thread), expected.is_some());
            send(json!({"method":"turn/started","params":{"threadId":thread,"turn":{"id":"t"}}}));
            send(
                json!({"method":"item/started","params":{"threadId":thread,"turnId":"t","item":{
                    "type":"mcpToolCall","id":"read","server":"keepdeck","tool":"inbox","arguments":{}
                }}}),
            );
            let call = |id: &str| {
                json!({"_meta":{"threadId":id,"callId":"read",
                "x-codex-turn-metadata":{"thread_id":id,"turn_id":"t"}},"name":"inbox","arguments":{}})
            };
            assert!(!grant.control.verify(grant, "keepdeck", &call("old")));
            assert!(grant.control.verify(grant, "keepdeck", &call(&thread)));
        }
    }

    #[tokio::test]
    async fn only_the_reply_to_this_panes_own_start_can_transfer_the_grant() {
        let dir = tempfile::tempdir_in("/tmp").unwrap();
        let folder = dir.path().canonicalize().unwrap();
        let first = link();
        let second = link();
        let control = &first.pane.grant.control;
        let request = |id| {
            json!({"id":id,"method":"thread/start","params":{"threadSource":"user","ephemeral":false,"cwd":folder,"developerInstructions":"explicit"}}).to_string()
        };
        let response = |id, thread: &str| {
            json!({"id":id,"result":{"thread":{"id":thread},"cwd":folder}}).to_string()
        };
        assert!(first
            .request(request(1).as_bytes(), &folder)
            .await
            .is_some());
        first.response(response(2, "wrong").as_bytes(), &folder);
        second.response(response(1, "wrong").as_bytes(), &folder);
        first.response(br#"{"id":1,"method":"server/request"}"#, &folder);
        assert!(control.holds("old"));
        assert!(second.pane.grant.control.holds("old"));
        first.response(response(1, "next").as_bytes(), &folder);
        assert!(control.installed("next"));
        assert!(!control.holds("old"));
        first.response(response(1, "duplicate").as_bytes(), &folder);
        first.request(request(3).as_bytes(), &folder).await;
        first.response(br#"{"id":3,"error":{"code":-1}}"#, &folder);
        first.response(response(3, "late").as_bytes(), &folder);
        assert!(control.installed("next"));
        first.request(request(4).as_bytes(), &folder).await;
        first.pane.grant.activation.revoke();
        first.response(response(4, "after-exit").as_bytes(), &folder);
        assert!(control.holds("next"));
    }

    #[test]
    fn only_a_user_start_in_the_panes_folder_gets_the_role_and_reporters() {
        let dir = tempfile::tempdir_in("/tmp").unwrap();
        let folder = dir.path().canonicalize().unwrap();
        let original = json!({"method":"thread/start","params":{"threadSource":"user","ephemeral":false,"cwd":folder,"developerInstructions":null,"config":{"other":true}}});
        let config = json!({"hooks.SessionStart":[1],"hooks.state":{"k":2},"mcp_servers.keepdeck":{},"features.mcp_tool_list_changed":true,"approval_policy":"never"});
        let apply =
            |request: &mut Value| patch(request, &folder, &config, "role", Some("user\n\nrole"));
        let mut request = original.clone();
        assert_eq!(apply(&mut request), Some(true));
        assert_eq!(request["params"]["developerInstructions"], "user\n\nrole");
        assert_eq!(
            request["params"]["config"],
            json!({"other":true,"thread_unload_delay_secs":0,"hooks.SessionStart":[1],"hooks.state":{"k":2},"mcp_servers.keepdeck":{},"features.mcp_tool_list_changed":true})
        );
        for (path, value) in [
            ("/method", json!("thread/resume")),
            ("/params/threadSource", json!("thread_title")),
            ("/params/ephemeral", json!(true)),
            ("/params/cwd", json!("/")),
            ("/params/config", json!({"hooks.state":"mine"})),
        ] {
            let mut request = original.clone();
            *request.pointer_mut(path).unwrap() = value;
            let before = request.clone();
            assert_eq!(apply(&mut request), None);
            assert_eq!(request, before);
        }
        let mut request = original.clone();
        request["params"]["developerInstructions"] = "explicit".into();
        assert_eq!(apply(&mut request), Some(true));
        assert_eq!(
            request["params"]["developerInstructions"],
            "explicit\n\nrole"
        );
        let mut request = original;
        assert_eq!(
            patch(&mut request, &folder, &config, "role", None),
            Some(false)
        );
        assert!(request["params"]["developerInstructions"].is_null());
    }
}
