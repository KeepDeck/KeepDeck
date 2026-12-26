//! Read notifications on the connection that prepared the conversation.
//! No TUI traffic crosses this socket. The MCP request may arrive before
//! the server's item/started event, so the two are joined by call ID.
use super::{Grant, Socket};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;
use tokio::io::unix::AsyncFd;
use tungstenite::Message;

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
}

#[derive(Default)]
pub(super) struct Control {
    thread: Mutex<Thread>,
    changed: Condvar,
}

impl Control {
    pub(super) fn bind(&self, id: &str, installed: bool, link: Option<uuid::Uuid>) {
        *self.thread.lock().unwrap() = Thread {
            id: id.into(),
            installed,
            link,
            pending: Pending::default(),
        };
        self.changed.notify_all();
    }

    pub(super) fn holds(&self, id: &str) -> bool {
        !id.is_empty() && self.thread.lock().unwrap().id == id
    }

    pub(super) fn installed(&self, id: &str) -> bool {
        let thread = self.thread.lock().unwrap();
        thread.installed && thread.id == id
    }

    pub(super) fn observe(&self, link: Option<uuid::Uuid>, event: Value) {
        let mut current = self.thread.lock().unwrap();
        let Thread {
            id,
            pending,
            link: source,
            ..
        } = &mut *current;
        if link == *source {
            pending.observe(id, event);
            self.changed.notify_all();
        }
    }

    pub(super) fn disconnected(&self, link: uuid::Uuid) {
        let mut current = self.thread.lock().unwrap();
        if current.link == Some(link) {
            current.pending = Pending::default();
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
        'listen: loop {
            {
                loop {
                    match socket.read() {
                        Ok(Message::Text(text)) => {
                            let Ok(event) = serde_json::from_str::<Value>(&text) else {
                                break 'listen;
                            };
                            grant.control.observe(None, event);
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
            let Ok(mut ready) = fd.readable().await else {
                break;
            };
            ready.clear_ready();
        }
        grant.control.revoke(&grant);
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use keepdeck_lifecycle_api::PaneId;
    use keepdeck_pty_sessions::domain::sessions::Secret;
    use serde_json::json;

    #[tokio::test]
    async fn losing_the_subscription_revokes_the_grant_without_waiting_for_a_tool_call() {
        use crate::service_client::launch;
        use keepdeck_pty_sessions::infrastructure::client::Activation;
        use tokio::io::AsyncReadExt;
        let grant = Arc::new(Grant {
            activation: Arc::new(Activation::new(PaneId(1), |_| Some(PaneId(1)))),
            pid: std::process::id(),
            client: Secret::new("client"),
            hook: Secret::new("hook"),
            library: Secret::new("library"),
            control: Control::default(),
        });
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
