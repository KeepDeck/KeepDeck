//! Only the native worker can answer a reserved request. The page returns
//! one decision on a channel separate from ordinary MCP replies.
use super::*;
use crate::{
    discussions::mcp::{Cancellation, Owner, Panel},
    mcp::git::{self, Ask},
};
use serde_json::{json, Value};

struct Decision {
    challenge: String,
    sender: SyncSender<Option<(String, String)>>,
}

pub(crate) struct Native {
    pub(super) routes: ProtectedTools<Ask>,
    pub(crate) owner: Arc<Owner>,
    decisions: Mutex<HashMap<u64, Decision>>,
}

impl Default for Native {
    fn default() -> Self {
        Self {
            routes: git::routes(),
            owner: Arc::default(),
            decisions: Mutex::default(),
        }
    }
}

impl Native {
    pub(crate) fn decide(
        &self,
        id: u64,
        challenge: &str,
        name: Option<String>,
        epoch: Option<String>,
    ) {
        let Ok(mut decisions) = self.decisions.lock() else {
            return;
        };
        if decisions
            .get(&id)
            .is_some_and(|entry| entry.challenge == challenge)
        {
            if let Some(entry) = decisions.remove(&id) {
                let _ = entry.sender.try_send(name.zip(epoch));
            }
        }
    }

    fn ask(
        &self,
        frame: &mut McpRequest,
        deadline: Instant,
        emit: impl FnOnce(&McpRequest) -> bool,
    ) -> Option<(String, String)> {
        let (sender, receiver) = std::sync::mpsc::sync_channel(1);
        let challenge = uuid::Uuid::new_v4().to_string();
        frame.challenge = Some(challenge.clone());
        self.decisions
            .lock()
            .ok()?
            .insert(frame.id, Decision { challenge, sender });
        let answer = emit(frame).then(|| {
            receiver
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .ok()
        });
        self.decisions.lock().ok()?.remove(&frame.id);
        answer??
    }
}

impl McpBridge {
    pub(super) fn native_reply(
        &self,
        frame: &mut McpRequest,
        deadline: Instant,
        cancel: Arc<Cancellation>,
        panel: Option<&Panel>,
        emit: impl FnOnce(&McpRequest) -> bool,
    ) -> Option<Reply> {
        let message: Value = serde_json::from_str(&frame.line).ok()?;
        if message["method"] != "tools/call" {
            return None;
        }
        let params = &message["params"];
        let name = params["name"].as_str()?;
        let resolve = self.native.routes.get(name)?;
        let rpc_id = match native_id(&frame.line, &message) {
            Ok(id) => id,
            Err(reply) => return Some(reply),
        };
        let args = params
            .get("arguments")
            .cloned()
            .unwrap_or_else(|| json!({}));
        // Decoding reads the arguments alone, so a mistake in them is told
        // apart from a refused access and says nothing about any review.
        let Some(ask) = resolve(&frame.pane, frame.via_service, &args) else {
            return Some(Reply::Line(error_reply(
                &frame.line,
                -32602,
                "invalid arguments",
            )));
        };
        let run = || {
            if message["jsonrpc"] != "2.0" {
                return None;
            }
            let call = self.native.owner.begin(
                &frame.pane,
                frame.session.map(|s| s.0),
                frame.via_service,
                ask,
                deadline,
            )?;
            let call = match panel {
                Some(route) => call.in_panel(route)?,
                None => call,
            };
            frame.id = self.next.fetch_add(1, Ordering::Relaxed) + 1;
            let (approved, epoch) = self.native.ask(frame, deadline, emit)?;
            if approved != name || Instant::now() >= deadline {
                return None;
            }
            let (sender, reply) = std::sync::mpsc::sync_channel(1);
            let token = cancel.clone();
            tauri::async_runtime::spawn_blocking(move || {
                call.run(
                    &epoch,
                    &token,
                    |answer| {
                        let (failed, value) = match answer {
                            Ok(data) => (false, data),
                            Err(code) => (true, json!({"code":code})),
                        };
                        json!({"jsonrpc":"2.0","id":rpc_id,"result":{"isError":failed,
                        "content":[{"type":"text","text":value.to_string()}]}})
                        .to_string()
                    },
                    |line| sender.try_send(line).is_ok(),
                );
            });
            let result = reply
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .ok();
            cancel.cancel();
            result
        };
        Some(Reply::Line(run().unwrap_or_else(|| {
            if Instant::now() >= deadline {
                error_reply(&frame.line, -32603, "timeout")
            } else {
                error_reply(&frame.line, CALLER_REFUSED, "denied")
            }
        })))
    }
}

#[cfg(test)]
impl McpBridge {
    pub(crate) fn review_test_line(&self, line: String, approve: impl FnOnce() -> String) -> Value {
        let mut frame = McpRequest {
            id: 0,
            line,
            pane: "pane-1".into(),
            session: Some(SessionId(7)),
            via_service: true,
            challenge: None,
        };
        let reply = self.native_reply(
            &mut frame,
            Instant::now() + REPLY_TIMEOUT,
            Arc::default(),
            None,
            |r| {
                let name = serde_json::from_str::<Value>(&r.line).unwrap()["params"]["name"]
                    .as_str()
                    .unwrap()
                    .to_string();
                assert!(!self.resolve(r.id, "forged".into()));
                self.native.decide(
                    r.id,
                    r.challenge.as_deref().unwrap(),
                    Some(name),
                    Some(approve()),
                );
                true
            },
        );
        let Some(Reply::Line(line)) = reply else {
            panic!()
        };
        serde_json::from_str(&line).unwrap()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn frame(line: &str) -> McpRequest {
        McpRequest {
            id: 1,
            line: line.to_string(),
            pane: "pane-1".into(),
            session: Some(SessionId(7)),
            via_service: false,
            challenge: None,
        }
    }

    #[test]
    fn protected_slot_ignores_ordinary_early_replies_and_expires_once() {
        let bridge = McpBridge::default();
        let mut frame = frame("");
        let answer = bridge
            .native
            .ask(&mut frame, Instant::now() + REPLY_TIMEOUT, |r| {
                assert!(!bridge.resolve(r.id, "forged".into()));
                bridge.native.decide(r.id, "wrong", None, None);
                let challenge = r.challenge.as_deref().unwrap();
                bridge
                    .native
                    .decide(r.id, challenge, Some("tool".into()), Some("epoch".into()));
                bridge.native.decide(r.id, challenge, None, None);
                true
            });
        assert_eq!(answer, Some(("tool".into(), "epoch".into())));
        assert!(bridge
            .native
            .ask(&mut frame, Instant::now(), |_| true)
            .is_none());
        assert!(bridge.native.decisions.lock().unwrap().is_empty());
    }

    #[test]
    fn before_connection_no_fallback_to_the_page_even_for_an_invalid_frame() {
        let bridge = McpBridge::default();
        for (id, expected, code) in [
            (Value::Null, Value::Null, -32600),
            (json!(false), Value::Null, -32600),
            (json!([]), Value::Null, -32600),
            (json!(1.5), Value::Null, -32600),
            (json!(9007199254740992_u64), Value::Null, -32600),
            (json!("valid"), json!("valid"), CALLER_REFUSED),
        ] {
            let msg = json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":{"name":"keepdeck_git_changes"}});
            let mut r = frame(&msg.to_string());
            let Some(Reply::Line(line)) = bridge.native_reply(
                &mut r,
                Instant::now() + REPLY_TIMEOUT,
                Arc::default(),
                None,
                |_| panic!("unexpected challenge"),
            ) else {
                panic!("reserved request fell through");
            };
            let answer: Value = serde_json::from_str(&line).unwrap();
            assert_eq!(answer.get("id"), Some(&expected));
            assert_eq!(answer["error"]["code"], code);
        }
        // A mistake in the arguments does not read as a lost access.
        for (since, code) in [(json!("x"), -32602), (json!("1.0.0"), CALLER_REFUSED)] {
            let msg = json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{
                "name":"keepdeck_git_updates","arguments":{"review":"r","since":since}}});
            let Some(Reply::Line(line)) = bridge.native_reply(
                &mut frame(&msg.to_string()),
                Instant::now() + REPLY_TIMEOUT,
                Arc::default(),
                None,
                |_| panic!("unexpected challenge"),
            ) else {
                panic!("reserved request fell through");
            };
            let answer: Value = serde_json::from_str(&line).unwrap();
            assert_eq!(answer["error"]["code"], code, "{since}");
        }
        let mut r = frame(r#"{"method":"tools/call","params":{"name":"keepdeck_git_changes"}}"#);
        assert!(matches!(
            bridge.native_reply(
                &mut r,
                Instant::now() + REPLY_TIMEOUT,
                Arc::default(),
                None,
                |_| panic!("unexpected challenge"),
            ),
            Some(Reply::Nothing)
        ));
    }
}
