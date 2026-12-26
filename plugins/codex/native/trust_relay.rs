//! Pane WebSocket relay. Once openai/codex#69696 is fixed, remove the
//! trust decision and config/read rewrite. Team panes still need the
//! connection to restore thread settings on /new.
//!
//! The stock TUI attached with `--remote` checks folder trust only under the
//! exact `--cd` path of the server's `config/read` reply. For a folder with
//! no entry of its own it looks at no repository, and exits with an error
//! when any untrusted folder above it is listed. The TUI of a pane it would
//! mislead connects through this relay. It rewrites that one reply, in memory and
//! never in a file, so that the TUI does what it does with its own server
//! (`decision`, with the folder's repository found as the server finds it:
//! `checkout`): it applies the repository's decision, starts at once outside
//! git, or asks. The server's own rules and rights stay as they are, and
//! a team pane also restores its own hooks on /new (see pane_threads).
//!
//! The relay copies WebSocket frames itself instead of through tungstenite:
//! a message library would re-encode every frame and hold a whole message,
//! and a resumed conversation's history arrives as one frame of tens of MiB.
pub(super) mod checkout;
mod decision;

use super::pane_threads::Pane;
use serde_json::Value;
use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{
    AsyncBufRead, AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader,
};
use tokio::net::{UnixListener, UnixStream};

/// A frame over this size is never a request or reply the relay reads.
/// It streams through without being held.
const READ_LIMIT: u64 = 1 << 20;
const HANDSHAKE_LIMIT: usize = 16 << 10;
/// How long the server may take to answer the TUI's handshake.
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(15);
const CONFIG_READ: &[u8] = b"\"config/read\"";

/// Lives as long as the pane's connection. Dropping it removes its socket at
/// once, so no client connects any more, and closes the listener and every
/// link through it when the runtime next polls them.
pub(super) struct Relay {
    task: tokio::task::JoinHandle<()>,
    path: PathBuf,
}

impl Drop for Relay {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
        self.task.abort();
    }
}

/// Listens at `path` and links each client to the server at `server`.
/// Team clients also restore their per-thread configuration after /new.
pub(super) fn start(
    path: &Path,
    server: &Path,
    cwd: PathBuf,
    pane: Option<Arc<Pane>>,
) -> io::Result<Relay> {
    let listener = UnixListener::bind(path)?;
    let cwd = Arc::new(cwd);
    let server = server.to_owned();
    let task = tokio::spawn(async move {
        let mut links = tokio::task::JoinSet::new();
        loop {
            let client = match listener.accept().await {
                Ok((client, _)) => client,
                // Out of descriptors, or a client gone before it was taken:
                // the pane's next connection may still succeed.
                Err(error) => {
                    log::warn!("Codex trust relay could not accept a client: {error}");
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    continue;
                }
            };
            while links.try_join_next().is_some() {}
            let (server, cwd) = (server.clone(), cwd.clone());
            let pane = pane.clone();
            links.spawn(async move {
                if let Err(error) = link(client, &server, &cwd, pane).await {
                    log::debug!("Codex trust relay link ended: {error}");
                }
            });
        }
    });
    Ok(Relay {
        task,
        path: path.to_owned(),
    })
}

async fn link(
    client: UnixStream,
    server: &Path,
    cwd: &Path,
    pane: Option<Arc<Pane>>,
) -> io::Result<()> {
    let (client, thread) = if let Some(pane) = pane {
        let socket = client.into_std()?;
        let link = keepdeck_pty::peer_pid(&socket)
            .and_then(|pid| pane.link(pid))
            .ok_or(io::ErrorKind::PermissionDenied)?;
        (UnixStream::from_std(socket)?, Some(link))
    } else {
        (client, None)
    };
    let server = UnixStream::connect(server).await?;
    let (client_read, mut client_write) = client.into_split();
    let (server_read, mut server_write) = server.into_split();
    let (mut client_read, mut server_read) =
        (BufReader::new(client_read), BufReader::new(server_read));
    // Offer no extension, so no frame arrives compressed.
    let request = head(&mut client_read).await?;
    server_write
        .write_all(&without_extensions(&request)?)
        .await?;
    let answered = tokio::time::timeout(HANDSHAKE_TIMEOUT, head(&mut server_read))
        .await
        .map_err(|_| io::Error::from(io::ErrorKind::TimedOut))??;
    client_write.write_all(&answered).await?;
    let traffic = Traffic {
        asked: Mutex::new(HashMap::new()),
        thread,
        cwd,
    };
    tokio::select! {
        ended = pump(&mut client_read, &mut server_write, &traffic, Direction::Request) => ended,
        ended = pump(&mut server_read, &mut client_write, &traffic, Direction::Response) => ended,
    }
}

enum Direction {
    Request,
    Response,
}

struct Traffic<'a> {
    asked: Mutex<HashMap<String, String>>,
    thread: Option<super::pane_threads::Link>,
    cwd: &'a Path,
}

impl Traffic<'_> {
    async fn read(&self, direction: &Direction, payload: &[u8]) -> Option<Vec<u8>> {
        match direction {
            Direction::Request => {
                note(payload, &self.asked);
                self.thread.as_ref()?.request(payload, self.cwd).await
            }
            Direction::Response => {
                if let Some(link) = &self.thread {
                    link.response(payload, self.cwd);
                }
                answer(payload, &self.asked, self.cwd)
            }
        }
    }
}

/// An HTTP head, up to and including its blank line.
async fn head(from: &mut (impl AsyncBufRead + Unpin)) -> io::Result<Vec<u8>> {
    let mut head = Vec::new();
    let mut from = from.take(HANDSHAKE_LIMIT as u64);
    while !head.ends_with(b"\r\n\r\n") {
        if from.read_until(b'\n', &mut head).await? == 0 {
            return Err(io::Error::other("invalid WebSocket handshake"));
        }
    }
    Ok(head)
}

fn without_extensions(head: &[u8]) -> io::Result<Vec<u8>> {
    let head =
        std::str::from_utf8(head).map_err(|_| io::Error::other("invalid WebSocket handshake"))?;
    Ok(head
        .split_inclusive("\r\n")
        .filter(|line| {
            !line.split_once(':').is_some_and(|(name, _)| {
                name.trim().eq_ignore_ascii_case("sec-websocket-extensions")
            })
        })
        .collect::<String>()
        .into_bytes())
}

/// Copies WebSocket frames until either side ends. A whole, uncompressed
/// text frame within the limit is shown to `read`, unmasked; when `read`
/// returns a payload, that payload goes out in the frame's place.
async fn pump(
    from: &mut (impl AsyncRead + Unpin),
    to: &mut (impl AsyncWrite + Unpin),
    traffic: &Traffic<'_>,
    direction: Direction,
) -> io::Result<()> {
    loop {
        let mut header = vec![0; 2];
        from.read_exact(&mut header).await?;
        let length = match header[1] & 0x7f {
            126 => u64::from(from.read_u16().await?),
            127 => from.read_u64().await?,
            length => u64::from(length),
        };
        let mask = if header[1] & 0x80 != 0 {
            let mut mask = [0; 4];
            from.read_exact(&mut mask).await?;
            Some(mask)
        } else {
            None
        };
        let whole_text = header[0] == 0x81;
        if whole_text && length > READ_LIMIT {
            // Passed unread: a configuration this large would reach the TUI as
            // the server sent it, so say so.
            log::debug!("Codex trust relay passes a {length}-byte message unread");
        }
        if !whole_text || length > READ_LIMIT {
            to.write_all(&encode_header(header[0], length, mask))
                .await?;
            let copied = tokio::io::copy(&mut (&mut *from).take(length), to).await?;
            if copied != length {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            continue;
        }
        let mut payload = vec![0; length as usize];
        from.read_exact(&mut payload).await?;
        apply_mask(&mut payload, mask);
        if let Some(replaced) = traffic.read(&direction, &payload).await {
            payload = replaced;
        }
        let mut frame = encode_header(header[0], payload.len() as u64, mask);
        apply_mask(&mut payload, mask);
        frame.extend_from_slice(&payload);
        to.write_all(&frame).await?;
    }
}

fn encode_header(first: u8, length: u64, mask: Option<[u8; 4]>) -> Vec<u8> {
    let masked = if mask.is_some() { 0x80 } else { 0 };
    let mut header = vec![first];
    match length {
        0..=125 => header.push(masked | length as u8),
        126..=0xffff => {
            header.push(masked | 126);
            header.extend_from_slice(&(length as u16).to_be_bytes());
        }
        _ => {
            header.push(masked | 127);
            header.extend_from_slice(&length.to_be_bytes());
        }
    }
    header.extend(mask.into_iter().flatten());
    header
}

fn apply_mask(payload: &mut [u8], mask: Option<[u8; 4]>) {
    if let Some(mask) = mask {
        payload
            .iter_mut()
            .enumerate()
            .for_each(|(i, byte)| *byte ^= mask[i % 4]);
    }
}

/// Remembers which request ids read the configuration, and for which folder.
fn note(payload: &[u8], asked: &Mutex<HashMap<String, String>>) {
    if !payload.windows(CONFIG_READ.len()).any(|w| w == CONFIG_READ) {
        return;
    }
    let Ok(request) = serde_json::from_slice::<Value>(payload) else {
        return;
    };
    if let (Some("config/read"), Some(id), Some(cwd)) = (
        request["method"].as_str(),
        request.get("id"),
        request["params"]["cwd"].as_str(),
    ) {
        asked.lock().unwrap().insert(id.to_string(), cwd.to_owned());
    }
}

/// The reply to a noted `config/read`, rewritten when it was asked from the
/// pane's folder. A message split into fragments passes unread; Codex sends
/// each whole.
fn answer(payload: &[u8], asked: &Mutex<HashMap<String, String>>, pane: &Path) -> Option<Vec<u8>> {
    if asked.lock().unwrap().is_empty() {
        return None;
    }
    let mut reply = serde_json::from_slice::<Value>(payload).ok()?;
    // A request from the server may carry any id: it answers nothing.
    if reply.get("method").is_some() {
        return None;
    }
    let cwd = asked
        .lock()
        .unwrap()
        .remove(&reply.get("id")?.to_string())?;
    if Path::new(&cwd).canonicalize().ok()? != pane {
        return None;
    }
    rewrite(reply.get_mut("result")?, &cwd).then(|| reply.to_string().into_bytes())
}

/// Rewrites a `config/read` result for the folder as the TUI spells it. False
/// when the TUI already does the right thing by it: its pane needs no relay.
pub(super) fn rewrite(result: &mut Value, cwd: &str) -> bool {
    checkout::lineage(Path::new(cwd)).is_some_and(|lineage| decision::settle(result, cwd, &lineage))
}

#[cfg(test)]
mod tests {
    use super::super::tests::{real_client, RealServer};
    use super::super::{rpc, socket_config};
    use super::checkout::tests::repo;
    use super::*;
    use serde_json::json;
    use std::os::unix::net::{UnixListener as StdListener, UnixStream as StdStream};
    use std::sync::mpsc;
    use tungstenite::{client::IntoClientRequest, Message};

    fn text(path: &Path) -> &str {
        path.to_str().unwrap()
    }

    fn result(projects: Value) -> Value {
        json!({"config": {"model": "m", "projects": projects}, "origins": {}})
    }

    /// Tells whether the client's handshake offered an extension. A type, not
    /// a closure: tungstenite fixes the callback's error type, and only a
    /// trait's implementation is spared the lint on its size.
    struct Offered(mpsc::Sender<bool>);

    impl tungstenite::handshake::server::Callback for Offered {
        fn on_request(
            self,
            request: &tungstenite::handshake::server::Request,
            response: tungstenite::handshake::server::Response,
        ) -> Result<
            tungstenite::handshake::server::Response,
            tungstenite::handshake::server::ErrorResponse,
        > {
            self.0
                .send(request.headers().contains_key("sec-websocket-extensions"))
                .unwrap();
            Ok(response)
        }
    }

    /// A stand-in server: answers `config/read` with `projects`, echoes
    /// `echo` and binary frames, sends a reply past the read limit for
    /// `big` and, for `unasked`, a configuration under an id nobody asked
    /// with.
    fn serve(listener: StdListener, projects: Value, offered: mpsc::Sender<bool>) {
        let (stream, _) = listener.accept().unwrap();
        let mut socket =
            tungstenite::accept_hdr_with_config(stream, Offered(offered), Some(socket_config()))
                .unwrap();
        while let Ok(message) = socket.read() {
            let reply = match message {
                Message::Binary(bytes) => Message::Binary(bytes),
                Message::Text(text) => {
                    let request: Value = serde_json::from_str(&text).unwrap();
                    let id = request["id"].clone();
                    Message::text(
                        match request["method"].as_str().unwrap() {
                            "config/read" => {
                                if id == "ask-first" {
                                    let ask = json!({"id": id, "method": "elicit"}).to_string();
                                    socket.send(Message::text(ask)).unwrap();
                                }
                                json!({"id": id, "result": result(projects.clone())})
                            }
                            "echo" => json!({"id": id, "result": request["params"]}),
                            "big" => json!({"id": id, "result": "a".repeat(2 << 20)}),
                            _ => json!({"id": "nobody", "result": result(projects.clone())}),
                        }
                        .to_string(),
                    )
                }
                _ => continue,
            };
            socket.send(reply).unwrap();
        }
    }

    fn call(socket: &mut tungstenite::WebSocket<StdStream>, request: Value) -> Value {
        socket.send(Message::text(request.to_string())).unwrap();
        loop {
            if let Message::Text(text) = socket.read().unwrap() {
                return serde_json::from_str(&text).unwrap();
            }
        }
    }

    #[tokio::test]
    async fn the_relay_rewrites_only_the_panes_configuration_read_and_passes_the_rest() {
        let repo = repo();
        let sockets = tempfile::tempdir_in("/tmp").unwrap();
        let (server, relay) = (sockets.path().join("server"), sockets.path().join("relay"));
        // The worktree is untrusted only under its spelling through the
        // link: the server asks that key only of a pane asking so.
        let linked_worktree = repo.linked.join("worktree");
        let projects = json!({
            text(&repo.parent): {"trust_level": "untrusted"},
            text(&linked_worktree): {"trust_level": "untrusted"},
            text(&repo.root): {"trust_level": "trusted"},
        });
        let (offered, extensions) = mpsc::channel();
        let listener = StdListener::bind(&server).unwrap();
        let fake = std::thread::spawn({
            let projects = projects.clone();
            move || serve(listener, projects, offered)
        });
        let _relay = start(&relay, &server, repo.worktree.join("sub"), None).unwrap();
        let worktree = text(&repo.worktree.join("sub")).to_owned();
        let linked = text(&linked_worktree.join("sub")).to_owned();
        let root = text(&repo.root).to_owned();
        let elsewhere = text(&repo.root.join("sub")).to_owned();
        tokio::task::spawn_blocking(move || {
            let mut request = "ws://localhost/".into_client_request().unwrap();
            request
                .headers_mut()
                .insert("Sec-WebSocket-Extensions", "permessage-deflate".parse().unwrap());
            let stream = StdStream::connect(&relay).unwrap();
            let (mut socket, _) =
                tungstenite::client::client_with_config(request, stream, Some(socket_config()))
                    .unwrap();
            let read = |cwd: &str, id: Value| {
                json!({"id": id, "method": "config/read", "params": {"includeLayers": true, "cwd": cwd}})
            };
            let pane = call(&mut socket, read(&worktree, json!("tui-project-trust-read-1")));
            assert_eq!(pane["id"], "tui-project-trust-read-1");
            assert_eq!(pane["result"]["config"]["projects"][&worktree]["trust_level"], "trusted");
            assert_eq!(pane["result"]["config"]["projects"][&root]["trust_level"], "trusted");
            let numbered = call(&mut socket, read(&worktree, json!(7)));
            assert_eq!(numbered["result"]["config"]["projects"][&worktree]["trust_level"], "trusted");
            // The pane's folder through the link: its checkout's decision under
            // that spelling, saved under the TUI's.
            let linked_read = call(&mut socket, read(&linked, json!(12)));
            assert_eq!(linked_read["result"]["config"]["projects"][&linked]["trust_level"], "untrusted");
            // A server request under the pending id is not the reply.
            socket.send(Message::text(read(&worktree, json!("ask-first")).to_string())).unwrap();
            let asking = |socket: &mut tungstenite::WebSocket<StdStream>| loop {
                if let Message::Text(text) = socket.read().unwrap() {
                    return serde_json::from_str::<Value>(&text).unwrap();
                }
            };
            assert_eq!(asking(&mut socket), json!({"id": "ask-first", "method": "elicit"}));
            assert_eq!(asking(&mut socket)["result"]["config"]["projects"][&worktree]["trust_level"], "trusted");
            // Another folder, and a reply to a request that read nothing.
            assert_eq!(call(&mut socket, read(&elsewhere, json!(8)))["result"], result(projects.clone()));
            assert_eq!(call(&mut socket, json!({"id": 9, "method": "unasked"}))["result"], result(projects));
            // Frames past the read limit, both ways, and a binary one.
            let long = "b".repeat(2 << 20);
            let echoed = call(&mut socket, json!({"id": 10, "method": "echo", "params": {"long": long}}));
            assert_eq!(echoed["result"]["long"].as_str().map(str::len), Some(long.len()));
            let big = call(&mut socket, json!({"id": 11, "method": "big"}));
            assert_eq!(big["result"].as_str().map(str::len), Some(2 << 20));
            socket.send(Message::binary(vec![1, 2, 3])).unwrap();
            assert_eq!(socket.read().unwrap(), Message::binary(vec![1, 2, 3]));
            socket.close(None).unwrap();
        })
        .await
        .unwrap();
        assert!(
            !extensions.recv().unwrap(),
            "the relay passed an extension offer"
        );
        // The stand-in ends once the relay passes it the close, and the relay
        // runs on this test's one thread: wait for it off that thread.
        tokio::task::spawn_blocking(move || fake.join())
            .await
            .unwrap()
            .unwrap();
    }

    #[tokio::test]
    async fn dropping_the_relay_closes_its_socket_and_its_links() {
        let sockets = tempfile::tempdir_in("/tmp").unwrap();
        let (server, path) = (sockets.path().join("server"), sockets.path().join("relay"));
        let listener = StdListener::bind(&server).unwrap();
        let relay = start(&path, &server, sockets.path().canonicalize().unwrap(), None).unwrap();
        let mut client = tokio::net::UnixStream::connect(&path).await.unwrap();
        client.write_all(b"GET / HTTP/1.1\r\n\r\n").await.unwrap();
        let (mut upstream, _) = tokio::task::spawn_blocking(move || listener.accept())
            .await
            .unwrap()
            .unwrap();
        drop(relay);
        let mut rest = Vec::new();
        tokio::time::timeout(
            std::time::Duration::from_secs(2),
            client.read_to_end(&mut rest),
        )
        .await
        .expect("the link outlived its relay")
        .unwrap();
        let forwarded = tokio::task::spawn_blocking(move || {
            let mut forwarded = Vec::new();
            std::io::Read::read_to_end(&mut upstream, &mut forwarded).map(|_| forwarded)
        });
        let forwarded = tokio::time::timeout(std::time::Duration::from_secs(2), forwarded)
            .await
            .expect("the server side outlived its relay");
        assert_eq!(forwarded.unwrap().unwrap(), b"GET / HTTP/1.1\r\n\r\n");
        assert!(tokio::net::UnixStream::connect(&path).await.is_err());
    }

    // Opt in with KEEPDECK_TEST_CODEX: the stock app-server with the user's
    // layout, an untrusted parent folder, a trusted main checkout and a
    // worktree of it.
    #[tokio::test]
    async fn a_real_codex_server_reads_a_trusted_worktree_through_the_relay() {
        let repo = repo();
        let config = format!(
            "model = \"gpt-5\"\n[projects.{:?}]\ntrust_level = \"untrusted\"\n[projects.{:?}]\ntrust_level = \"trusted\"\n",
            text(&repo.parent),
            text(&repo.root)
        );
        let Some(server) = RealServer::start(&config) else {
            return;
        };
        let relay = server.home.path().join("r");
        let _relay = start(&relay, &server.socket, repo.worktree.clone(), None).unwrap();
        let worktree = text(&repo.worktree).to_owned();
        let socket = server.socket.clone();
        let (direct, relayed) = tokio::task::spawn_blocking(move || {
            let read = |path: &Path| {
                let params = json!({"includeLayers": true, "cwd": worktree});
                let reply = rpc(&mut real_client(path), 2, "config/read", params).unwrap();
                reply["config"]["projects"].clone()
            };
            // The server first: the relay links only to a server that listens.
            (read(&socket), read(&relay))
        })
        .await
        .unwrap();
        let worktree = text(&repo.worktree);
        assert!(
            direct.get(worktree).is_none(),
            "the server saves no entry of its own"
        );
        assert_eq!(relayed[worktree]["trust_level"], "trusted");
    }
}
