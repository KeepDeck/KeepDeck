//! Read notifications on the connection that prepared the conversation.
//! No TUI traffic crosses this socket. The MCP request may arrive before
//! the server's item/started event, so the two are joined by call ID.
use super::{Grant, Socket};
use crate::bridge::{AGENT_REPORT_EVENT, AGENT_STATUS_EVENT};
use crate::service_client::Publish;
use serde::Deserialize;
use serde_json::{json, Value};
use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;
use tokio::io::unix::AsyncFd;
use tungstenite::Message;

/// Validate the whole notification without building a Value for every token.
/// Unknown fields and duplicate keys go through the normal decoder. Skipping
/// arbitrary JSON here could hide an error that must end the subscription.
pub(super) fn text_delta(payload: &[u8]) -> bool {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Notification<'a> {
        method: &'a str,
        #[serde(rename = "jsonrpc")]
        _jsonrpc: Option<&'a str>,
        #[serde(borrow, rename = "params")]
        _params: Params<'a>,
    }

    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Params<'a> {
        #[serde(rename = "threadId")]
        _thread: &'a str,
        #[serde(rename = "turnId")]
        _turn: &'a str,
        #[serde(rename = "itemId")]
        _item: &'a str,
        #[serde(borrow, rename = "delta")]
        _delta: Cow<'a, str>,
    }

    // Keep the scan off large replies and avoid a failed decode on every
    // control message. A miss (including an escaped key) only selects the
    // normal decoder.
    if payload.len() > 1024 {
        return false;
    }
    let Ok(text) = std::str::from_utf8(payload) else {
        return false;
    };
    if !text.contains(r#""delta""#) {
        return false;
    }
    serde_json::from_str::<Notification>(text).is_ok_and(|notice| {
        matches!(
            notice.method,
            "item/agentMessage/delta" | "item/commandExecution/outputDelta"
        )
    })
}

#[derive(Default)]
struct Pending {
    turn: Option<String>,
    calls: HashMap<String, Value>,
}

impl Pending {
    fn observe(&mut self, thread: &str, notice: Value) {
        let params = &notice["params"];
        if params["threadId"] != thread {
            return;
        }
        match notice["method"].as_str() {
            Some("turn/started") => {
                self.turn = params["turn"]["id"].as_str().map(str::to_owned);
                self.calls.clear();
            }
            Some("turn/completed") if params["turn"]["id"].as_str() == self.turn.as_deref() => {
                *self = Self::default();
            }
            Some("item/started" | "item/completed")
                if params["turnId"].as_str() == self.turn.as_deref() =>
            {
                let item = &params["item"];
                if item["type"] != "mcpToolCall" {
                    return;
                }
                if let Some(id) = item["id"].as_str() {
                    if notice["method"] == "item/started" {
                        self.calls.insert(id.into(), item.clone());
                    } else {
                        self.calls.remove(id);
                    }
                }
            }
            _ => {}
        }
    }

    fn take(&mut self, thread: &str, server: &str, params: &Value) -> bool {
        let meta = &params["_meta"];
        let turn = &meta["x-codex-turn-metadata"];
        let Some(id) = meta["callId"].as_str() else {
            return false;
        };
        let Some(item) = self.calls.get(id) else {
            return false;
        };
        if self.turn.is_some()
            && self.turn.as_deref() == turn["turn_id"].as_str()
            && meta["threadId"] == thread
            && turn["thread_id"] == thread
            && item["server"] == server
            && item["tool"] == params["name"]
            && item["arguments"] == params["arguments"]
        {
            self.calls.remove(id);
            return true;
        }
        false
    }
}

/// The subscribed thread and its proof of each tool call move together.
/// The initial connection observes the first thread. A successful /new
/// moves observation to just the relay connection that received its id.
#[derive(Default)]
struct Thread {
    id: String,
    installed: bool,
    link: Option<uuid::Uuid>,
    pending: Pending,
    // The control socket is subscribed only to the initial conversation.
    // Keep that id reserved until the server confirms the unsubscribe.
    releasing: Option<String>,
}

// The server broadcasts changes of status to every control socket. Only the socket
// that owns this conversation may publish them. Keep delivery ordered with
// /new without holding the hook admission lock during IPC.
#[derive(Default)]
struct Feed {
    sink: Option<(u32, Publish)>,
    thread: Option<String>,
    active: Option<bool>,
    approval: bool,
    goal: bool,
    system_error: bool,
}

impl Feed {
    fn send(&self, thread: &str) {
        if let Some((pid, send)) = &self.sink {
            send(
                AGENT_STATUS_EVENT,
                *pid,
                json!({
                    "agent":"codex", "kind":"service.status", "session":thread,
                    "active":self.active, "attention":self.approval.then_some("permission"),
                    "goalActive":self.goal, "systemError":self.system_error
                }),
            );
        }
    }

    fn reset(&mut self) {
        let thread = self.thread.take();
        self.active = None;
        self.goal = false;
        self.system_error = false;
        self.approval = false;
        if let Some(thread) = thread {
            self.send(&thread);
        }
    }

    fn observe(&mut self, thread: &str, method: &str, params: &Value) {
        match method {
            "thread/status/changed" => {
                let status = &params["status"];
                match status["type"].as_str() {
                    Some("active") => {
                        let Some(flags) = status["activeFlags"].as_array() else {
                            return;
                        };
                        self.active = Some(true);
                        self.system_error = false;
                        self.approval = flags.iter().any(|flag| flag == "waitingOnApproval");
                    }
                    Some("idle" | "systemError" | "notLoaded") => {
                        self.active = Some(false);
                        self.system_error = status["type"] == "systemError";
                        self.approval = false;
                        if status["type"] != "idle" {
                            self.goal = false;
                        }
                    }
                    _ => return,
                }
            }
            // Only project the state. The goal's text stays on the server.
            "thread/goal/updated" | "thread/goal/cleared" => {
                let goal = match (method, params["goal"]["status"].as_str()) {
                    ("thread/goal/cleared", _) => false,
                    (_, Some("active")) => true,
                    (
                        _,
                        Some("paused" | "blocked" | "usageLimited" | "budgetLimited" | "complete"),
                    ) => false,
                    _ => return,
                };
                if goal == self.goal {
                    return;
                }
                self.goal = goal;
                if self.active.is_none() {
                    return;
                }
            }
            _ => return,
        }
        self.thread = (self.active == Some(true) || self.goal).then(|| thread.to_owned());
        self.send(thread);
    }
}

#[derive(Default)]
pub(super) struct Control {
    feed: Mutex<Feed>,
    thread: Mutex<Thread>,
    changed: Condvar,
    release: tokio::sync::Notify,
}

impl Control {
    pub(super) fn reporting(pid: u32, publish: Publish) -> Self {
        Self {
            feed: Mutex::new(Feed {
                sink: Some((pid, publish)),
                ..Feed::default()
            }),
            ..Self::default()
        }
    }

    pub(super) fn bind(&self, id: &str, installed: bool, link: Option<uuid::Uuid>) {
        let mut feed = self.feed.lock().unwrap();
        let mut current = self.thread.lock().unwrap();
        let detach = link.is_some() && current.link.is_none() && !current.id.is_empty();
        let releasing = if detach {
            Some(std::mem::take(&mut current.id))
        } else {
            current.releasing.take()
        };
        *current = Thread {
            id: id.into(),
            installed,
            link,
            pending: Pending::default(),
            releasing,
        };
        drop(current);
        feed.reset();
        if detach {
            self.release.notify_one();
        }
        self.changed.notify_all();
    }

    pub(super) fn reserves(&self, id: &str) -> bool {
        let current = self.thread.lock().unwrap();
        current.id == id || current.releasing.as_deref() == Some(id)
    }

    pub(super) fn holds(&self, id: &str) -> bool {
        !id.is_empty() && self.thread.lock().unwrap().id == id
    }

    fn unsubscribe(&self) -> Option<Message> {
        let old = self.thread.lock().unwrap().releasing.clone()?;
        Some(Message::text(
            json!({
                "method":"thread/unsubscribe", "id":8, "params":{"threadId":old}
            })
            .to_string(),
        ))
    }

    pub(super) fn installed(&self, id: &str) -> bool {
        let thread = self.thread.lock().unwrap();
        thread.installed && thread.id == id
    }

    /// What the server says a conversation runs on, an unset effort as null.
    /// Counts only for the bound one, from the connection that holds it: the
    /// server tells a change to the subscribers of the thread alone.
    pub(super) fn runs_on(&self, link: Option<uuid::Uuid>, id: &str, model: &Value, effort: &Value) {
        // Held to the end: no other conversation is bound meanwhile.
        let feed = self.feed.lock().unwrap();
        let current = self.thread.lock().unwrap();
        let held = !id.is_empty() && current.id == id && current.link == link;
        drop(current);
        if let (true, Some((pid, send))) = (held, &feed.sink) {
            let report = json!({"agent":"codex", "threadId":id, "model":model, "effort":effort});
            send(AGENT_REPORT_EVENT, *pid, report);
        }
    }

    fn receive(&self, text: &str) -> serde_json::Result<()> {
        if text_delta(text.as_bytes()) {
            self.observe_pending(None, None);
        } else {
            self.observe(None, serde_json::from_str(text)?);
        }
        Ok(())
    }

    pub(super) fn observe(&self, link: Option<uuid::Uuid>, event: Value) {
        let method = event["method"].as_str().unwrap_or_default();
        if method == "thread/settings/updated" && event.get("id").is_none() {
            let params = &event["params"];
            let settings = &params["threadSettings"];
            let thread = params["threadId"].as_str().unwrap_or_default();
            self.runs_on(link, thread, &settings["model"], &settings["effort"]);
            return;
        }
        if link.is_none()
            && event.get("id").is_none()
            && matches!(
                method,
                "thread/status/changed" | "thread/goal/updated" | "thread/goal/cleared"
            )
        {
            let params = &event["params"];
            let Some(thread) = params["threadId"].as_str().filter(|s| !s.is_empty()) else {
                return;
            };
            let mut feed = self.feed.lock().unwrap();
            let current = self.thread.lock().unwrap();
            if current.id == thread {
                drop(current);
                feed.observe(thread, method, params);
            }
            return;
        }
        if link.is_none()
            && event.get("method").is_none()
            && event["id"] == 8
            && event.get("error").is_none()
            && matches!(
                event["result"]["status"].as_str(),
                Some("unsubscribed" | "notSubscribed" | "notLoaded")
            )
        {
            self.thread.lock().unwrap().releasing = None;
            return;
        }
        self.observe_pending(link, Some(event));
    }

    // Text deltas cannot change a proof, but still wake the owner's waiters.
    fn observe_pending(&self, link: Option<uuid::Uuid>, event: Option<Value>) {
        let mut current = self.thread.lock().unwrap();
        let Thread {
            id,
            pending,
            link: source,
            ..
        } = &mut *current;
        if link == *source {
            if let Some(event) = event {
                pending.observe(id, event);
            }
            self.changed.notify_all();
        }
    }

    pub(super) fn disconnected(&self, link: uuid::Uuid) {
        let mut feed = self.feed.lock().unwrap();
        let mut current = self.thread.lock().unwrap();
        if current.link == Some(link) {
            current.pending = Pending::default();
            drop(current);
            feed.reset();
            self.changed.notify_all();
        }
    }

    pub(super) fn verify(&self, grant: &Grant, server: &str, params: &Value) -> bool {
        let Some(thread) = params["_meta"]["threadId"]
            .as_str()
            .filter(|s| !s.is_empty())
        else {
            return false;
        };
        let current = self.thread.lock().unwrap();
        let mut matched = false;
        let result = self
            .changed
            .wait_timeout_while(current, Duration::from_secs(2), |p| {
                if p.id != thread || grant.activation.revoked() {
                    return false;
                }
                matched = p.pending.take(thread, server, params);
                !matched
            });
        result.is_ok() && matched
    }

    pub(super) fn revoke(&self, grant: &Grant) {
        let mut feed = self.feed.lock().unwrap();
        feed.reset();
        grant.activation.revoke();
        *self.thread.lock().unwrap() = Thread::default();
        self.changed.notify_all();
    }
}

pub(super) fn subscribe(
    grant: Arc<Grant>,
    mut socket: Socket,
) -> std::io::Result<tokio::task::JoinHandle<()>> {
    socket.get_ref().set_nonblocking(true)?;
    let fd = AsyncFd::new(socket.get_ref().try_clone()?)?;
    Ok(tokio::spawn(async move {
        let mut flushing = false;
        'listen: loop {
            {
                loop {
                    match socket.read() {
                        Ok(Message::Text(text)) => {
                            if grant.control.receive(&text).is_err() {
                                break 'listen;
                            }
                        }
                        Ok(Message::Ping(_) | Message::Pong(_)) => {}
                        Err(tungstenite::Error::Io(e))
                            if e.kind() == std::io::ErrorKind::WouldBlock =>
                        {
                            break
                        }
                        _ => break 'listen,
                    }
                }
            }
            let write = tokio::select! {
                ready = fd.readable() => {
                    let Ok(mut ready) = ready else { break };
                    ready.clear_ready();
                    continue;
                }
                ready = fd.writable(), if flushing => {
                    let Ok(mut ready) = ready else { break };
                    ready.clear_ready();
                    socket.flush()
                }
                _ = grant.control.release.notified() => {
                    let Some(request) = grant.control.unsubscribe() else { continue };
                    socket.send(request)
                }
            };
            flushing = match write {
                Ok(()) => false,
                Err(tungstenite::Error::Io(e)) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    true
                }
                Err(_) => break,
            };
        }
        grant.control.revoke(&grant);
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use keepdeck_lifecycle_api::PaneId;
    use keepdeck_pty_sessions::domain::sessions::Secret;

    fn test_grant() -> Arc<Grant> {
        use keepdeck_pty_sessions::infrastructure::client::Activation;
        Arc::new(Grant {
            activation: Arc::new(Activation::new(PaneId(1), |_| Some(PaneId(1)))),
            pid: std::process::id(),
            client: Secret::new("client"),
            hook: Secret::new("hook"),
            library: Secret::new("library"),
            control: Control::default(),
        })
    }

    #[test]
    fn only_the_bound_thread_can_report_a_wait_even_after_new() {
        let (send, received) = std::sync::mpsc::channel();
        let control = Control::reporting(
            42,
            Box::new(move |event, pid, report| {
                assert_eq!((event, pid), (AGENT_STATUS_EVENT, 42));
                send.send(report).unwrap();
            }),
        );
        let notify = |thread: &str, status: Value| {
            json!({
                "method":"thread/status/changed", "params":{"threadId":thread,"status":status}
            })
        };
        let waiting = json!({"type":"active","activeFlags":["waitingOnApproval"]});
        let active = json!({"type":"active","activeFlags":[]});
        let link = uuid::Uuid::new_v4();
        control.bind("main", false, None);
        control.observe(None, notify("other", waiting.clone()));
        control.observe(Some(link), notify("main", waiting.clone()));
        control.observe(None, notify("main", json!({"type":"active"})));
        assert!(received.try_recv().is_err());
        control.observe(None, notify("main", active.clone()));
        assert_eq!(
            received.try_recv().unwrap(),
            json!({
                "agent":"codex","kind":"service.status","session":"main","active":true,"attention":null,"goalActive":false,"systemError":false
            })
        );
        control.observe(None, notify("main", waiting.clone()));
        assert_eq!(received.try_recv().unwrap()["attention"], "permission");
        control.bind("next", true, Some(link));
        let cleared = received.try_recv().unwrap();
        assert_eq!(cleared["session"], "main");
        assert_eq!(cleared["active"], Value::Null);
        assert_eq!(cleared["attention"], Value::Null);
        control.observe(None, notify("main", waiting.clone()));
        control.observe(None, notify("next", waiting.clone()));
        assert_eq!(received.try_recv().unwrap()["session"], "next");
        control.observe(None, notify("next", active));
        assert_eq!(received.try_recv().unwrap()["attention"], Value::Null);
        control.observe(None, notify("next", json!({"type":"systemError"})));
        let failure = received.try_recv().unwrap();
        assert_eq!(failure["active"], false);
        assert_eq!(failure["systemError"], true);
        control.observe(None, notify("next", json!({"type":"idle"})));
        assert_eq!(received.try_recv().unwrap()["systemError"], false);
        control.observe(None, notify("next", waiting.clone()));
        assert_eq!(received.try_recv().unwrap()["attention"], "permission");
        control.disconnected(link);
        assert_eq!(received.try_recv().unwrap()["active"], Value::Null);
        // The global feed still identifies the same conversation after a
        // TUI reconnect. That never restores the old link's proof of calls.
        control.observe(None, notify("next", waiting));
        assert_eq!(received.try_recv().unwrap()["attention"], "permission");
        control.revoke(&test_grant());
        assert_eq!(received.try_recv().unwrap()["active"], Value::Null);
        control.observe(None, notify("next", json!({"type":"idle"})));
        assert!(received.try_recv().is_err());
    }

    #[test]
    fn idle_between_goal_turns_is_distinct_from_a_completed_goal() {
        let (send, received) = std::sync::mpsc::channel();
        let control = Control::reporting(42, Box::new(move |_, _, report| send.send(report).unwrap()));
        control.bind("main", false, None);
        let goal = |thread: &str, status: &str| {
            json!({"method":"thread/goal/updated",
            "params":{"threadId":thread,"goal":{"status":status,"objective":"private"}}})
        };
        let idle = json!({"method":"thread/status/changed",
            "params":{"threadId":"main","status":{"type":"idle"}}});
        control.observe(None, goal("other", "active"));
        control.observe(None, goal("main", "active"));
        control.observe(None, idle);
        assert_eq!(
            received.try_recv().unwrap(),
            json!({
                "agent":"codex","kind":"service.status","session":"main","active":false,
                "attention":null,"goalActive":true,"systemError":false
            })
        );
        control.observe(None, goal("main", "complete"));
        assert_eq!(received.try_recv().unwrap()["goalActive"], false);
        assert!(received.try_recv().is_err());
    }

    #[test]
    fn the_model_is_the_bound_threads_from_the_connection_that_holds_it() {
        let (send, received) = std::sync::mpsc::channel();
        let control = Control::reporting(
            42,
            Box::new(move |event, _, report| {
                if event == AGENT_REPORT_EVENT {
                    send.send(report).unwrap();
                }
            }),
        );
        let updated = |thread: &str, model: &str, effort: Value| {
            json!({"method":"thread/settings/updated","params":{"threadId":thread,
                "threadSettings":{"model":model,"effort":effort,"cwd":"/private"}}})
        };
        let said = |thread: &str, model: &str, effort: Value| {
            json!({"agent":"codex","threadId":thread,"model":model,"effort":effort})
        };
        let link = uuid::Uuid::new_v4();
        control.bind("main", false, None);
        control.runs_on(None, "main", &json!("alpha"), &json!("high"));
        assert_eq!(received.try_recv().unwrap(), said("main", "alpha", json!("high")));
        control.observe(None, updated("other", "beta", json!("low")));
        control.observe(Some(link), updated("main", "beta", json!("low")));
        assert!(received.try_recv().is_err());
        control.observe(None, updated("main", "beta", Value::Null));
        assert_eq!(received.try_recv().unwrap(), said("main", "beta", Value::Null));
        control.bind("next", true, Some(link));
        control.observe(None, updated("main", "alpha", json!("high")));
        control.observe(None, updated("next", "alpha", json!("high")));
        assert!(received.try_recv().is_err());
        control.observe(Some(link), updated("next", "alpha", json!("low")));
        assert_eq!(received.try_recv().unwrap(), said("next", "alpha", json!("low")));
    }

    #[tokio::test]
    async fn a_replaced_thread_stays_reserved_until_the_control_subscription_ends() {
        let grant = test_grant();
        grant.control.bind("original", true, None);
        let (client, server) = std::os::unix::net::UnixStream::pair().unwrap();
        server
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        let socket = Socket::from_raw_socket(client, tungstenite::protocol::Role::Client, None);
        let task = subscribe(grant.clone(), socket).unwrap();
        grant.control.bind("next", true, Some(uuid::Uuid::new_v4()));
        grant
            .control
            .bind("again", true, Some(uuid::Uuid::new_v4()));
        assert!(grant.control.reserves("original"));
        assert!(!grant.control.holds("original"));
        let mut server = tokio::task::spawn_blocking(move || {
            let mut socket =
                Socket::from_raw_socket(server, tungstenite::protocol::Role::Server, None);
            let request: Value =
                serde_json::from_str(socket.read().unwrap().to_text().unwrap()).unwrap();
            assert_eq!(
                request,
                json!({"id":8,"method":"thread/unsubscribe","params":{"threadId":"original"}})
            );
            socket
        })
        .await
        .unwrap();
        grant
            .control
            .observe(None, json!({"id":8,"method":"server/request"}));
        grant
            .control
            .observe(None, json!({"id":8,"error":{"code":-1}}));
        assert!(grant.control.reserves("original"));
        server
            .send(Message::text(
                json!({"id":8,"result":{"status":"unsubscribed"}}).to_string(),
            ))
            .unwrap();
        tokio::time::timeout(Duration::from_secs(2), async {
            while grant.control.reserves("original") {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        assert!(grant.control.installed("again"));
        drop(server);
        task.await.unwrap();
    }

    #[test]
    fn an_invalid_escape_in_a_delta_is_still_a_subscription_error() {
        // Ignoring the value instead of decoding the string accepts a lone surrogate.
        let frame = r#"{"method":"item/agentMessage/delta","params":{
            "threadId":"a","turnId":"t","itemId":"i","delta":"\ud800"}}"#;
        assert!(Control::default().receive(frame).is_err());
    }

    #[tokio::test]
    async fn losing_the_subscription_revokes_the_grant_without_waiting_for_a_tool_call() {
        use crate::service_client::launch;
        use tokio::io::AsyncReadExt;
        let grant = test_grant();
        let (client, server) = std::os::unix::net::UnixStream::pair().unwrap();
        let socket = Socket::from_raw_socket(client, tungstenite::protocol::Role::Client, None);
        let task = subscribe(grant.clone(), socket).unwrap();
        tokio::task::yield_now().await;
        assert!(!grant.activation.revoked());
        let dir = tempfile::tempdir_in("/tmp").unwrap();
        let path = dir.path().join("waiting");
        let listener = tokio::net::UnixListener::bind(&path).unwrap();
        let mut waiting = tokio::net::UnixStream::connect(&path).await.unwrap();
        let mut admission = std::pin::pin!(launch::admit(listener, &grant.activation));
        tokio::select! {
            biased;
            _ = &mut admission => panic!("released before registration"),
            _ = tokio::task::yield_now() => {}
        }
        drop(server);
        tokio::time::timeout(Duration::from_secs(2), task)
            .await
            .unwrap()
            .unwrap();
        assert!(grant.activation.revoked());
        tokio::time::timeout(Duration::from_secs(2), &mut admission)
            .await
            .unwrap()
            .unwrap();
        // The socket closes without a ready byte, even if activation arrives late.
        grant
            .activation
            .activate(keepdeck_lifecycle_api::SessionId(1));
        assert_eq!(waiting.read(&mut [0]).await.unwrap(), 0);
    }

    fn start() -> (Pending, Value, Value) {
        let mut pending = Pending::default();
        pending.observe(
            "a",
            json!({"method":"turn/started","params":{"threadId":"a","turn":{"id":"first"}}}),
        );
        let item = json!({"method":"item/started","params":{"threadId":"a","turnId":"first",
            "item":{"type":"mcpToolCall","id":"id","tool":"read","server":"docs","arguments":{"q":"a"}}}});
        let call = json!({"_meta":{"threadId":"a","callId":"id","x-codex-turn-metadata":{"thread_id":"a","turn_id":"first"}},
            "name":"read","arguments":{"q":"a"}});
        (pending, item, call)
    }

    #[test]
    fn changing_subscriptions_discards_proof_and_ignores_the_previous_socket() {
        let control = Control::default();
        let (pending, item, call) = start();
        control.bind("a", false, None);
        control.thread.lock().unwrap().pending = pending;
        control.observe(None, item.clone());
        let link = uuid::Uuid::new_v4();
        control.bind("b", true, Some(link));
        assert!(control.installed("b"));
        assert!(!control.holds("a"));
        assert!(control.thread.lock().unwrap().pending.calls.is_empty());
        control.bind("a", true, Some(link));
        let turn = json!({"method":"turn/started","params":{"threadId":"a","turn":{"id":"first"}}});
        control.observe(Some(link), turn);
        control.observe(None, item.clone());
        assert!(!control
            .thread
            .lock()
            .unwrap()
            .pending
            .take("a", "docs", &call));
        control.observe(Some(link), item.clone());
        assert!(control
            .thread
            .lock()
            .unwrap()
            .pending
            .take("a", "docs", &call));
        control.observe(Some(link), item);
        control.disconnected(link);
        assert!(control.thread.lock().unwrap().pending.calls.is_empty());
    }

    #[test]
    fn only_a_matching_server_event_allows_the_call_once() {
        let (mut pending, mut item, call) = start();
        item["params"]["threadId"] = "other".into();
        pending.observe("a", item.clone());
        assert!(!pending.take("a", "docs", &call));
        item["params"]["threadId"] = "a".into();
        pending.observe("a", item);
        for field in [
            "/_meta/threadId",
            "/_meta/callId",
            "/_meta/x-codex-turn-metadata/thread_id",
            "/_meta/x-codex-turn-metadata/turn_id",
            "/name",
            "/arguments/q",
        ] {
            let mut other = call.clone();
            *other.pointer_mut(field).unwrap() = "other".into();
            assert!(!pending.take("a", "docs", &other), "{field}");
        }
        assert!(!pending.take("a", "other", &call));
        assert!(pending.take("a", "docs", &call));
        assert!(!pending.take("a", "docs", &call));
    }

    #[test]
    fn completion_or_turn_change_invalidates_unconsumed_calls() {
        for method in ["item/completed", "turn/completed", "turn/started"] {
            let (mut pending, mut item, call) = start();
            pending.observe("a", item.clone());
            item["method"] = method.into();
            item["params"]["turn"] =
                json!({"id":if method=="turn/started" {"next"} else {"first"}});
            pending.observe("a", item);
            assert!(!pending.take("a", "docs", &call), "{method}");
        }
    }
}
