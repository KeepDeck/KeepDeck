//! The shared OpenCode server sees only fixed list/call wrappers. Only a
//! terminal's own plugin may make a private request, on a one-shot socket.
//! The PTY and secret have already been checked for this specific line.
use super::*;
use crate::{discussions::mcp::Cancellation, mcp::server::Tracked};
use serde_json::{json, Value};

fn peer_allowed(
    peer: u32,
    leader: u32,
    native: bool,
    parent: impl FnOnce(u32) -> Option<u32>,
) -> bool {
    peer == leader || (native && parent(peer) == Some(leader))
}

impl McpBridge {
    pub(super) fn panel<R: Runtime>(
        &self,
        app: &AppHandle<R>,
        frame: &McpRequest,
        peer: Option<u32>,
        sessions: &SessionMachine,
        deadline: Instant,
    ) -> Option<Reply> {
        let msg: Value = serde_json::from_str(&frame.line).ok()?;
        let method = match msg["method"].as_str()? {
            "deck/builtin_list" => "tools/list",
            "deck/builtin_call" => "tools/call",
            _ => return None,
        };
        if msg.get("id").is_none() {
            return Some(Reply::Nothing);
        }
        let prepare = || {
            if frame.via_service || msg["jsonrpc"] != "2.0" {
                return None;
            }
            let id = echoable_id(msg["id"].clone())?;
            let terminal = frame.session?;
            let leader = sessions.table.get(terminal)?.pid()?;
            let mut params = msg["params"].as_object()?.clone();
            let conversation = params.remove("conversation")?;
            let route = self
                .native
                .owner
                .panel(&frame.pane, terminal.0, conversation.as_str()?)?;
            if !peer_allowed(peer?, leader, route.native, keepdeck_pty::parent_of) {
                return None;
            }
            if method == "tools/list" {
                if !params.is_empty() {
                    return None;
                }
            } else if !self
                .native
                .routes
                .contains_key(params.get("name")?.as_str()?)
                || params.keys().any(|k| k != "arguments" && k != "name")
            {
                return None;
            }
            let mut private = frame.clone();
            private.line =
                json!({"jsonrpc":"2.0","id":id,"method":method,"params":params}).to_string();
            private.via_service = true;
            let app = (*app).clone();
            let cancel = Arc::new(Cancellation::default());
            let token = cancel.clone();
            let work = move || {
                let bridge = app.state::<McpBridge>();
                let emit = |r: &McpRequest| {
                    route.current()
                        && app
                            .emit_to(crate::window_frame::MAIN, MCP_REQUEST_EVENT, r)
                            .is_ok()
                };
                let result = if method == "tools/list" {
                    bridge.panel_list(&mut private, deadline, emit)
                } else {
                    match bridge.native_reply(&mut private, deadline, token, Some(&route), emit) {
                        Some(Reply::Line(line)) => Some(line),
                        _ => None,
                    }
                };
                if route.current() { result } else { None }
                    .unwrap_or_else(|| error_reply(&private.line, CALLER_REFUSED, "denied"))
            };
            Some(Reply::Tracked(Tracked {
                work: Box::new(work),
                cancel: Box::new(move || cancel.cancel()),
            }))
        };
        Some(
            prepare()
                .unwrap_or_else(|| Reply::Line(error_reply(&frame.line, CALLER_REFUSED, "denied"))),
        )
    }

    fn panel_list(
        &self,
        frame: &mut McpRequest,
        deadline: Instant,
        emit: impl FnOnce(&McpRequest) -> bool,
    ) -> Option<String> {
        let (id, reply) = self.begin(frame, deadline).ok()?;
        frame.id = id;
        if !emit(frame) {
            self.abandon(id);
            return None;
        }
        let result = reply.recv_timeout(deadline.saturating_duration_since(Instant::now()));
        self.abandon(id);
        let mut msg: Value = serde_json::from_str(&result.ok()?).ok()?;
        msg["result"]["tools"].as_array_mut()?.retain(|item| {
            item["name"]
                .as_str()
                .is_some_and(|name| self.native.routes.contains_key(name))
        });
        Some(msg.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_the_terminal_or_the_native_plugin_worker_can_request_private_routing() {
        assert!(peer_allowed(8, 8, false, |_| panic!()));
        assert!(peer_allowed(9, 8, true, |_| Some(8)));
        assert!(!peer_allowed(9, 8, false, |_| Some(8)));
        assert!(!peer_allowed(9, 8, true, |_| Some(10)));
    }

    #[test]
    fn the_private_list_is_restricted_to_registered_native_tools() {
        let bridge = McpBridge::default();
        let mut frame = McpRequest {
            id: 0,
            line: r#"{"jsonrpc":"2.0","id":9,"method":"tools/list"}"#.into(),
            pane: "pane-1".into(),
            session: Some(SessionId(7)),
            via_service: true,
            challenge: None,
        };
        let answer=bridge.panel_list(&mut frame,Instant::now()+REPLY_TIMEOUT,|r| {
            bridge.resolve(r.id,json!({"id":9,"result":{"tools":[{"name":"keepdeck_git_diff"},{"name":"mail_send"},{"name":"fake"}]}}).to_string())
        });
        let value: Value = serde_json::from_str(&answer.unwrap()).unwrap();
        assert_eq!(
            value["result"]["tools"],
            json!([{"name":"keepdeck_git_diff"}])
        );
    }
}
