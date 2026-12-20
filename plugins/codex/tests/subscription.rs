//! Read notifications on the connection that prepared the conversation.
//! No TUI traffic crosses this socket. The MCP request may arrive before
//! the server's item/started event, so the two are joined by call ID.
use super::{Grant, Socket};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::atomic::Ordering;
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

#[derive(Default)]
pub(super) struct Control {
    pending: Mutex<Pending>,
    changed: Condvar,
}

impl Control {
    pub(super) fn verify(&self, grant: &Grant, thread: &str, server: &str, params: &Value) -> bool {
        let pending = self.pending.lock().unwrap();
        let mut matched = false;
        let result = self
            .changed
            .wait_timeout_while(pending, Duration::from_secs(2), |p| {
                if grant.revoked.load(Ordering::Acquire) {
                    return false;
                }
                matched = p.take(thread, server, params);
                !matched
            });
        result.is_ok() && matched
    }

    pub(super) fn revoke(&self, grant: &Grant) {
        grant.revoked.store(true, Ordering::Release);
        grant.ready.notify_one();
        let mut pending = self.pending.lock().unwrap();
        *pending = Pending::default();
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
        let thread = grant.thread.get().expect("thread prepared");
        'listen: loop {
            {
                let mut pending = grant.control.pending.lock().unwrap();
                loop {
                    match socket.read() {
                        Ok(Message::Text(text)) => {
                            let Ok(event) = serde_json::from_str::<Value>(&text) else {
                                break 'listen;
                            };
                            pending.observe(thread, event);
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
            grant.control.changed.notify_all();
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
    use keepdeck_lifecycle::domain::ids::PaneId;
    use keepdeck_pty_sessions::domain::sessions::Secret;
    use serde_json::json;

    #[tokio::test]
    async fn losing_the_subscription_revokes_the_grant_without_waiting_for_a_tool_call() {
        use super::super::{launch, SessionMachine};
        use tokio::io::AsyncReadExt;
        let grant = Arc::new(Grant {
            pane: PaneId(1),
            pid: std::process::id(),
            client: Secret::new("client"),
            hook: Secret::new("hook"),
            library: Secret::new("library"),
            active: Default::default(),
            ready: Default::default(),
            delay_activation: false,
            thread: String::from("a").into(),
            revoked: false.into(),
            control: Control::default(),
        });
        let (client, server) = std::os::unix::net::UnixStream::pair().unwrap();
        let socket = Socket::from_raw_socket(client, tungstenite::protocol::Role::Client, None);
        let task = subscribe(grant.clone(), socket).unwrap();
        tokio::task::yield_now().await;
        assert!(!grant.revoked.load(Ordering::Acquire));
        let sessions = SessionMachine::start();
        let dir = tempfile::tempdir_in("/tmp").unwrap();
        let path = dir.path().join("waiting");
        let listener = tokio::net::UnixListener::bind(&path).unwrap();
        let mut waiting = tokio::net::UnixStream::connect(&path).await.unwrap();
        let mut admission = std::pin::pin!(launch::admit(listener, &sessions, &grant));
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
        assert!(grant.revoked.load(Ordering::Acquire));
        tokio::time::timeout(Duration::from_secs(2), &mut admission)
            .await
            .unwrap()
            .unwrap();
        // The socket closes without a ready byte, even if activation arrives late.
        grant.activate(keepdeck_lifecycle_api::SessionId(1));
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
