//! A Codex connection can enumerate before its PTY is registered. Signal
//! invalidation only; the next real list goes through per-line admission.
use super::*;
use keepdeck_pty_sessions::infrastructure::client::Activation;
use std::sync::Weak;
use tokio::sync::watch;

type Versions = std::collections::BTreeMap<String, (u64, String)>;

#[derive(Default)]
pub(super) struct Discovery {
    initialized: Option<Weak<Activation>>,
    subscription: Option<tauri::async_runtime::JoinHandle<()>>,
}

impl Drop for Discovery {
    fn drop(&mut self) {
        if let Some(task) = self.subscription.take() {
            task.abort();
        }
    }
}

pub(super) enum Request {
    Initialize(Weak<Activation>),
    List(Weak<Activation>, watch::Receiver<Versions>, Option<String>),
}

fn version(activation: &Activation, versions: &Versions) -> Option<String> {
    let live = activation.live_session()?;
    let (session, epoch) = versions.get(&activation.pane.to_string())?;
    (live.0 == *session).then(|| epoch.clone())
}

impl Discovery {
    pub(super) fn begin(
        &mut self,
        line: &str,
        activation: &Weak<Activation>,
        session: Option<SessionId>,
        rx: watch::Receiver<Versions>,
    ) -> Option<Request> {
        let msg: serde_json::Value = serde_json::from_str(line).ok()?;
        echoable_id(msg["id"].clone())?;
        match msg["method"].as_str()? {
            "initialize" => {
                *self = Self::default();
                Some(Request::Initialize(activation.clone()))
            }
            "tools/list" if self.initialized.as_ref()?.ptr_eq(activation) => {
                let before =
                    session.and_then(|_| version(activation.upgrade()?.as_ref(), &rx.borrow()));
                Some(Request::List(activation.clone(), rx, before))
            }
            _ => None,
        }
    }

    pub(super) fn reply(&mut self, request: Option<Request>, line: String) -> Reply {
        let Some(request) = request else {
            return Reply::Line(line);
        };
        let Ok(mut msg) = serde_json::from_str::<serde_json::Value>(&line) else {
            return Reply::Line(line);
        };
        match request {
            Request::Initialize(activation)
                if msg["result"]["capabilities"]["tools"].is_object() =>
            {
                self.initialized = Some(activation);
                msg["result"]["capabilities"]["tools"]["listChanged"] = true.into();
                Reply::Line(msg.to_string())
            }
            Request::List(activation, rx, before) if msg["result"]["tools"].is_array() => {
                // The observer belongs to the connection. In particular a
                // timed-out refresh cannot consume the next invalidation.
                if self.subscription.is_some() {
                    return Reply::Line(line);
                }
                let (tx, ready) = tokio::sync::oneshot::channel();
                self.subscription = Some(tauri::async_runtime::spawn(async move {
                    if let Ok(notify) = ready.await {
                        observe(activation, rx, before, notify).await;
                    }
                }));
                Reply::Observe(
                    line,
                    Box::new(move |notify| {
                        let _ = tx.send(notify);
                    }),
                )
            }
            _ => Reply::Line(line),
        }
    }
}

// At most one blocked socket write. A slow reader coalesces subsequent
// versions in the watch channel rather than queuing tasks or snapshots.
async fn observe(
    activation: Weak<Activation>,
    mut rx: watch::Receiver<Versions>,
    mut seen: Option<String>,
    mut notify: crate::mcp::server::Notify,
) {
    let Some(mut updates) = activation.upgrade().map(|a| a.changes()) else {
        return;
    };
    loop {
        let now = {
            let Some(live) = activation.upgrade() else {
                return;
            };
            if live.revoked() {
                return;
            }
            version(&live, &rx.borrow_and_update())
        };
        if now != seen {
            seen = now;
            let source = activation.clone();
            let sent = tauri::async_runtime::spawn_blocking(move || {
                let live = source.upgrade()?;
                if live.revoked()
                    || !notify(r#"{"jsonrpc":"2.0","method":"notifications/tools/list_changed"}"#)
                {
                    return None;
                }
                Some(notify)
            })
            .await;
            let Ok(Some(writer)) = sent else { return };
            notify = writer;
            continue;
        }
        tokio::select! {
            changed = rx.changed() => if changed.is_err() {return},
            changed = updates.changed() => if changed.is_err() {return},
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mcp::server::tests::connected;
    use keepdeck_lifecycle_api::PaneId;
    use serde_json::{json, Value};
    use std::io::{BufRead, BufReader, Write};

    #[test]
    fn early_list_never_blocks_launch_and_an_observing_client_refetches_only_its_live_catalog() {
        for page_first in [true, false] {
            for refresh in [true, false] {
                let gate = Arc::new(Activation::new(PaneId(1), |_| Some(PaneId(1))));
                let weak = Arc::downgrade(&gate);
                let (events, rx) = watch::channel(Versions::new());
                let lists = Arc::new(AtomicU64::default());
                let count = lists.clone();
                let mut socket = connected(Arc::new(move |_| {
                    let weak = weak.clone();
                    let rx = rx.clone();
                    let count = count.clone();
                    let mut discovery = Discovery::default();
                    Box::new(move |line| {
                        let session = weak.upgrade().unwrap().live_session();
                        let token = discovery.begin(line, &weak, session, rx.clone());
                        if line.contains("timeout") {
                            // The transport abandons the request and never
                            // calls discovery.reply for a timed-out page.
                            drop(token);
                            return Reply::Line(error_reply(line, -32603, "fixture timeout"));
                        }
                        let data = if line.contains("initialize") {
                            json!({"capabilities":{"tools":{"listChanged":false}}})
                        } else {
                            count.fetch_add(1, Ordering::Relaxed);
                            let mut tools = vec!["base"];
                            if session == Some(SessionId(7))
                                && rx.borrow().get("pane-1").is_some_and(|(s, _)| *s == 7)
                            {
                                tools.push("private");
                            }
                            json!({"tools":tools})
                        };
                        discovery.reply(token, json!({"result":data}).to_string())
                    })
                }));
                socket
                    .set_read_timeout(Some(Duration::from_secs(3)))
                    .unwrap();
                let mut input = BufReader::new(socket.try_clone().unwrap());
                let mut read = || -> Value {
                    let mut line = String::new();
                    input.read_line(&mut line).unwrap();
                    serde_json::from_str(&line).unwrap()
                };
                let send = |socket: &mut std::os::unix::net::UnixStream, method: &str| {
                    writeln!(
                        socket,
                        "{}",
                        json!({"jsonrpc":"2.0","id":5,"method":method})
                    )
                    .unwrap();
                };
                send(&mut socket, "initialize");
                assert_eq!(
                    read()["result"]["capabilities"]["tools"]["listChanged"],
                    true
                );
                send(&mut socket, "tools/list");
                assert_eq!(read()["result"]["tools"], json!(["base"]));
                events.send_replace([("pane-2".into(), (11, "other".into()))].into());
                let publish = || {
                    events.send_replace([("pane-1".into(), (7, "live".into()))].into());
                };
                if page_first {
                    publish();
                }
                gate.activate(SessionId(7));
                if !page_first {
                    publish();
                }
                let notification = read();
                assert_eq!(
                    notification,
                    json!({"jsonrpc":"2.0","method":"notifications/tools/list_changed"})
                );
                if refresh {
                    // Simulate a lost refresh after a delivered invalidation.
                    // Another membership change must reach this same connection
                    // without an intervening successful tools/list.
                    writeln!(
                        socket,
                        "{}",
                        json!({
                            "jsonrpc":"2.0", "id":"timeout", "method":"tools/list"
                        })
                    )
                    .unwrap();
                    assert_eq!(read()["error"]["code"], -32603);
                    events.send_replace([("pane-1".into(), (7, "changed".into()))].into());
                    assert_eq!(read(), notification);
                    send(&mut socket, "tools/list");
                    assert_eq!(read()["result"]["tools"], json!(["base", "private"]));
                    events.send_replace(Versions::new());
                    assert_eq!(read(), notification);
                    send(&mut socket, "tools/list");
                    assert_eq!(read()["result"]["tools"], json!(["base"]));
                }
                gate.revoke();
                assert_eq!(lists.load(Ordering::Relaxed), if refresh { 3 } else { 1 });
            }
        }
    }
}
