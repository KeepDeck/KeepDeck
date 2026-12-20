//! A background reader is a separate client of an already leased process.
//! The caller supplies the adapter's handshake and bounds the operation.
//! Only the reply for our own request is consumed. In particular a broadcast
//! server request must never be answered on behalf of another terminal.
use super::Handshake;
use serde_json::{json, Value};
use std::io;
use std::os::unix::net::UnixStream;
use std::time::{Duration, Instant, SystemTime};
use tungstenite::{client::client_with_config, protocol::WebSocketConfig, Message, WebSocket};

const LIMIT: usize = 1024 * 1024;

struct Interrupt(UnixStream);

impl Drop for Interrupt {
    fn drop(&mut self) {
        let _ = self.0.shutdown(std::net::Shutdown::Both);
    }
}

fn remaining(until: Instant) -> Result<Duration, String> {
    until
        .checked_duration_since(Instant::now())
        .filter(|time| !time.is_zero())
        .ok_or_else(|| "service RPC timed out".into())
}

fn send(socket: &mut WebSocket<UnixStream>, message: Value, until: Instant) -> Result<(), String> {
    let line = message.to_string();
    if line.len() > LIMIT {
        return Err("service request too large".into());
    }
    socket
        .get_ref()
        .set_write_timeout(Some(remaining(until)?))
        .map_err(io_error)?;
    socket
        .send(Message::text(line))
        .map_err(|_| "service request failed".into())
}

fn io_error(error: io::Error) -> String {
    format!("local service connection: {}", error.kind())
}

fn receive(socket: &mut WebSocket<UnixStream>, id: u64, until: Instant) -> Result<Value, String> {
    loop {
        socket
            .get_ref()
            .set_read_timeout(Some(remaining(until)?))
            .map_err(io_error)?;
        let frame = socket.read().map_err(|_| "service closed or timed out")?;
        let Message::Text(line) = frame else {
            if matches!(frame, Message::Ping(_) | Message::Pong(_)) {
                continue;
            }
            return Err("unexpected service response".into());
        };
        let mut reply: Value = serde_json::from_str(&line).map_err(|_| "invalid service JSON")?;
        if reply.get("method").is_some() || reply["id"].as_u64() != Some(id) {
            continue;
        }
        if reply.get("error").is_some() {
            return Err("service rejected the RPC request".into());
        }
        return reply
            .get_mut("result")
            .map(Value::take)
            .ok_or_else(|| "service reply has no result".into());
    }
}

/// Open a fresh channel for a single method. No terminal environment or
/// process credentials are required by this transport.
pub(super) async fn request(
    path: String,
    handshake: Option<Handshake>,
    method: String,
    params: Option<Value>,
    timeout: Duration,
) -> Result<(SystemTime, Value), String> {
    let until = Instant::now() + timeout;
    // Dropping a blocking task's handle does not stop its I/O. Hand the
    // future a shutdown guard before the first write. Cancellation on
    // either side of the handoff drops the guard and wakes the worker.
    let (send, receive) = tokio::sync::oneshot::channel();
    let worker = tauri::async_runtime::spawn_blocking(move || {
        let stream = UnixStream::connect(path).map_err(io_error)?;
        send.send(Interrupt(stream.try_clone().map_err(io_error)?))
            .map_err(|_| "service RPC cancelled")?;
        exchange(stream, handshake, method, params, until)
    });
    tokio::time::timeout(timeout, async {
        let _interrupt = receive.await;
        worker
            .await
            .map_err(|error| format!("service RPC task failed: {error}"))?
    })
    .await
    .map_err(|_| "service RPC timed out")?
}

fn exchange(
    stream: UnixStream,
    handshake: Option<Handshake>,
    method: String,
    params: Option<Value>,
    until: Instant,
) -> Result<(SystemTime, Value), String> {
    stream
        .set_read_timeout(Some(remaining(until)?))
        .map_err(io_error)?;
    stream
        .set_write_timeout(Some(remaining(until)?))
        .map_err(io_error)?;
    let config = WebSocketConfig::default()
        .max_frame_size(Some(LIMIT))
        .max_message_size(Some(LIMIT));
    let (mut socket, _) = client_with_config("ws://localhost/", stream, Some(config))
        .map_err(|_| "service WebSocket handshake failed")?;
    if let Some(init) = handshake {
        send(
            &mut socket,
            json!({"method":init.method,"params":init.params,"id":1}),
            until,
        )?;
        receive(&mut socket, 1, until)?;
        if let Some(then) = init.then {
            send(&mut socket, json!({"method":then}), until)?;
        }
    }
    let sent = SystemTime::now();
    let mut request = json!({"method":method,"id":2});
    if let Some(value) = params {
        request["params"] = value;
    }
    send(&mut socket, request, until)?;
    let reply = receive(&mut socket, 2, until)?;
    let _ = socket.close(None);
    Ok((sent, reply))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;
    use std::{os::unix::net::UnixListener, thread};

    // Another lease may keep the service alive. The cancelled call must
    // disconnect without waiting for either a reply or the server to exit.
    #[tokio::test]
    async fn cancellation_interrupts_a_held_read_on_a_live_service() {
        let root = tempfile::tempdir_in("/tmp").unwrap();
        let path = root.path().join("test.sock");
        let listener = UnixListener::bind(&path).unwrap();
        let (arrived, held) = tokio::sync::oneshot::channel();
        let server = thread::spawn(move || {
            let (client, _) = listener.accept().unwrap();
            client
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            let mut socket = tungstenite::accept(client).unwrap();
            assert!(socket.read().unwrap().is_text());
            arrived.send(()).unwrap();
            assert_eq!(socket.get_mut().read(&mut [0]).unwrap(), 0);
        });
        let call = tokio::spawn(request(
            path.to_str().unwrap().into(),
            None,
            "read".into(),
            None,
            Duration::from_secs(10),
        ));
        tokio::time::timeout(Duration::from_secs(3), held)
            .await
            .unwrap()
            .unwrap();
        call.abort();
        assert!(call.await.unwrap_err().is_cancelled());
        server.join().unwrap();
    }

    #[tokio::test]
    async fn background_reader_ignores_notifications_and_colliding_server_request_ids() {
        let root = tempfile::tempdir_in("/tmp").unwrap();
        let path = root.path().join("test.sock");
        let listener = UnixListener::bind(&path).unwrap();
        let worker = thread::spawn(move || {
            let (client, _) = listener.accept().unwrap();
            let mut socket = tungstenite::accept(client).unwrap();
            let read = |s: &mut WebSocket<UnixStream>| -> Value {
                serde_json::from_str(s.read().unwrap().to_text().unwrap()).unwrap()
            };
            assert_eq!(read(&mut socket)["method"], "hello");
            socket
                .send(Message::text(json!({"id":1,"result":{}}).to_string()))
                .unwrap();
            assert_eq!(read(&mut socket)["method"], "ready");
            assert_eq!(read(&mut socket), json!({"id":2,"method":"read"}));
            for msg in [
                json!({"method":"tool","id":2}),
                json!({"method":"event"}),
                json!({"id":0,"result":"unrelated"}),
                json!({"id":2,"result":"ours"}),
            ] {
                socket.send(Message::text(msg.to_string())).unwrap();
            }
            assert!(matches!(socket.read(), Ok(Message::Close(_))));
        });
        let result = request(
            path.to_str().unwrap().into(),
            Some(Handshake {
                method: "hello".into(),
                params: None,
                then: Some("ready".into()),
            }),
            "read".into(),
            None,
            Duration::from_secs(3),
        )
        .await
        .unwrap();
        assert_eq!(result.1, "ours");
        worker.join().unwrap();
    }
}
