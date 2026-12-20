//! WORKAROUND for openai/codex#69696. Remove this module, the plan's
//! `client_endpoint` and its one call in `connect` once the remote TUI
//! decides folder trust the way its server does.
//!
//! The stock TUI attached with `--remote` checks folder trust only under the
//! exact `--cd` path of the server's `config/read` reply. A linked worktree,
//! or a folder inside a repository, has no entry of its own: the server
//! trusts it through the repository's main checkout, but the TUI refuses it
//! when any untrusted folder above it is listed. Such a pane's TUI connects
//! through this relay. In that one reply it adds the main checkout's saved
//! decision under the pane's own path, in memory and never in a file.
//! Every other byte passes unchanged.
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tokio::io::{
    AsyncBufRead, AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader,
};
use tokio::net::{UnixListener, UnixStream};

/// A frame over this size is never a request or reply the relay reads.
/// It streams through without being held.
const READ_LIMIT: u64 = 1 << 20;
const HANDSHAKE_LIMIT: usize = 16 << 10;

/// The pane's folder and the main checkout whose decision it inherits, both
/// canonical.
struct Trust {
    cwd: PathBuf,
    root: PathBuf,
}

/// The main checkout of the repository holding `cwd`, when it is not `cwd`
/// itself. None outside a repository, or for a layout whose shared git
/// directory is not a checkout's `.git` (a bare repository, a submodule):
/// those keep the stock behaviour.
pub(super) fn inherited_root(cwd: &Path) -> Option<PathBuf> {
    let common = keepdeck_git::head::git_common_dir(cwd).ok()?;
    if common.file_name()? != ".git" {
        return None;
    }
    let root = common.parent()?.canonicalize().ok()?;
    (root != cwd.canonicalize().ok()?).then_some(root)
}

/// Lives as long as the pane's connection. Dropping it closes the listener
/// and every link through it.
pub(super) struct Relay {
    task: tokio::task::JoinHandle<()>,
}

impl Drop for Relay {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// Listens at `path` and links each client to the server at `server`.
pub(super) fn start(path: &Path, server: &Path, cwd: &Path, root: PathBuf) -> io::Result<Relay> {
    let listener = UnixListener::bind(path)?;
    let trust = Arc::new(Trust {
        cwd: cwd.canonicalize()?,
        root,
    });
    let server = server.to_owned();
    let task = tokio::spawn(async move {
        let mut links = tokio::task::JoinSet::new();
        while let Ok((client, _)) = listener.accept().await {
            while links.try_join_next().is_some() {}
            let (server, trust) = (server.clone(), trust.clone());
            links.spawn(async move {
                if let Err(error) = link(client, &server, &trust).await {
                    log::debug!("Codex trust relay link ended: {error}");
                }
            });
        }
    });
    Ok(Relay { task })
}

async fn link(client: UnixStream, server: &Path, trust: &Trust) -> io::Result<()> {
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
    client_write
        .write_all(&head(&mut server_read).await?)
        .await?;
    let asked = Mutex::new(HashMap::new());
    tokio::select! {
        ended = pump(&mut client_read, &mut server_write, |payload| {
            note(payload, &asked);
            None
        }) => ended,
        ended = pump(&mut server_read, &mut client_write, |payload| answer(payload, &asked, trust)) => ended,
    }
}

/// An HTTP head, up to and including its blank line.
async fn head(from: &mut (impl AsyncBufRead + Unpin)) -> io::Result<Vec<u8>> {
    let mut head = Vec::new();
    while !head.ends_with(b"\r\n\r\n") {
        if from.read_until(b'\n', &mut head).await? == 0 || head.len() > HANDSHAKE_LIMIT {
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
    mut read: impl FnMut(&[u8]) -> Option<Vec<u8>>,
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
        if let Some(replaced) = read(&payload) {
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
    if !payload.windows(13).any(|w| w == b"\"config/read\"") {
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

fn answer(
    payload: &[u8],
    asked: &Mutex<HashMap<String, String>>,
    trust: &Trust,
) -> Option<Vec<u8>> {
    if asked.lock().unwrap().is_empty() {
        return None;
    }
    let mut reply = serde_json::from_slice::<Value>(payload).ok()?;
    let cwd = asked
        .lock()
        .unwrap()
        .remove(&reply.get("id")?.to_string())?;
    if Path::new(&cwd).canonicalize().ok()? != trust.cwd {
        return None;
    }
    inherit(reply.get_mut("result")?, &cwd, &trust.root).then(|| reply.to_string().into_bytes())
}

/// Saves the main checkout's decision under `cwd` in a `config/read` result,
/// unless `cwd` has one of its own. True when the result changed.
fn inherit(result: &mut Value, cwd: &str, root: &Path) -> bool {
    let Some(projects) = result
        .get_mut("config")
        .and_then(|config| config.get_mut("projects"))
        .and_then(Value::as_object_mut)
    else {
        return false;
    };
    if projects
        .get(cwd)
        .is_some_and(|project| project["trust_level"].is_string())
    {
        return false;
    }
    let level = projects
        .iter()
        .filter(|(path, _)| {
            Path::new(path)
                .canonicalize()
                .is_ok_and(|path| path == root)
        })
        .find_map(|(_, project)| project["trust_level"].as_str())
        .map(str::to_owned);
    let Some(level) = level else { return false };
    match projects.get_mut(cwd).and_then(Value::as_object_mut) {
        Some(project) => {
            project.insert("trust_level".into(), json!(level));
        }
        None => {
            projects.insert(cwd.to_owned(), json!({ "trust_level": level }));
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::super::{rpc, socket_config};
    use super::*;
    use std::os::unix::net::{UnixListener as StdListener, UnixStream as StdStream};
    use std::process::Command;
    use std::sync::mpsc;
    use tungstenite::{client::IntoClientRequest, Message};

    struct Repo {
        dir: tempfile::TempDir,
        parent: PathBuf,
        root: PathBuf,
        worktree: PathBuf,
    }

    fn git(dir: &Path, args: &[&str]) {
        let status = Command::new("git")
            .args([
                "-c",
                "user.name=KeepDeck",
                "-c",
                "user.email=test@keepdeck.invalid",
                "-C",
            ])
            .arg(dir)
            .args(args)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .status()
            .unwrap();
        assert!(status.success(), "git {args:?}");
    }

    /// `<parent>/repo` with one commit, `<parent>/worktree` linked to it, and
    /// a `sub` folder in each. All paths canonical.
    fn repo() -> Repo {
        let dir = tempfile::tempdir_in("/tmp").unwrap();
        let parent = dir.path().canonicalize().unwrap();
        let root = parent.join("repo");
        std::fs::create_dir(&root).unwrap();
        git(&root, &["init", "-q"]);
        git(&root, &["commit", "-q", "--allow-empty", "-m", "init"]);
        git(
            &root,
            &["worktree", "add", "-q", "../worktree", "-b", "worktree"],
        );
        let worktree = parent.join("worktree");
        std::fs::create_dir(root.join("sub")).unwrap();
        std::fs::create_dir(worktree.join("sub")).unwrap();
        Repo {
            dir,
            parent,
            root,
            worktree,
        }
    }

    fn text(path: &Path) -> &str {
        path.to_str().unwrap()
    }

    #[test]
    fn a_folder_inherits_from_its_repositorys_main_checkout_only_when_it_is_not_that_checkout() {
        let repo = repo();
        let root = Some(repo.root.clone());
        assert_eq!(inherited_root(&repo.worktree), root);
        assert_eq!(inherited_root(&repo.worktree.join("sub")), root);
        assert_eq!(inherited_root(&repo.root.join("sub")), root);
        // /tmp is a link on macOS: the answer does not depend on the spelling.
        assert_eq!(inherited_root(&repo.dir.path().join("worktree")), root);
        assert_eq!(inherited_root(&repo.root), None);
        assert_eq!(inherited_root(&repo.parent), None);
        assert_eq!(inherited_root(&repo.parent.join("missing")), None);
    }

    fn result(projects: Value) -> Value {
        json!({"config": {"model": "m", "projects": projects}, "origins": {}})
    }

    #[test]
    fn the_main_checkouts_decision_is_saved_under_the_folder_that_has_none() {
        let repo = repo();
        let (parent, root, worktree) = (text(&repo.parent), &repo.root, text(&repo.worktree));
        for level in ["trusted", "untrusted"] {
            let mut read = result(json!({
                parent: {"trust_level": "untrusted"},
                text(root): {"trust_level": level},
            }));
            assert!(inherit(&mut read, worktree, root), "{level}");
            assert_eq!(
                read["config"]["projects"][worktree],
                json!({"trust_level": level})
            );
            assert_eq!(
                read["config"]["projects"][parent]["trust_level"],
                "untrusted"
            );
            assert_eq!(read["config"]["model"], "m");
        }
        // The checkout saved under another spelling of its path.
        let spelled = repo.dir.path().join("repo");
        let mut read = result(json!({text(&spelled): {"trust_level": "trusted"}}));
        assert!(inherit(&mut read, worktree, root));
        assert_eq!(
            read["config"]["projects"][worktree]["trust_level"],
            "trusted"
        );
        // An entry without a decision keeps its other settings.
        let mut read = result(json!({
            worktree: {"note": "kept"},
            text(root): {"trust_level": "trusted"},
        }));
        assert!(inherit(&mut read, worktree, root));
        assert_eq!(
            read["config"]["projects"][worktree],
            json!({"note": "kept", "trust_level": "trusted"})
        );
    }

    #[test]
    fn a_folders_own_decision_or_an_undecided_checkout_leaves_the_reply_alone() {
        let repo = repo();
        let (root, worktree) = (&repo.root, text(&repo.worktree));
        for projects in [
            json!({worktree: {"trust_level": "untrusted"}, text(root): {"trust_level": "trusted"}}),
            json!({text(&repo.parent): {"trust_level": "untrusted"}}),
            json!({text(root): {"note": "no decision"}}),
            json!({}),
            Value::Null,
        ] {
            let mut read = result(projects.clone());
            assert!(!inherit(&mut read, worktree, root), "{projects}");
            assert_eq!(read, result(projects));
        }
        assert!(!inherit(&mut json!({}), worktree, root));
    }

    /// A stand-in server: answers `config/read` with `projects`, echoes
    /// `echo` and binary frames, sends a 20 MiB reply for `big` and, for
    /// `unasked`, a configuration under an id nobody asked with.
    // tungstenite's own handshake callback type.
    #[allow(clippy::result_large_err)]
    fn serve(listener: StdListener, projects: Value, offered: mpsc::Sender<bool>) {
        let (stream, _) = listener.accept().unwrap();
        let callback = |request: &tungstenite::handshake::server::Request, response| {
            offered
                .send(request.headers().contains_key("sec-websocket-extensions"))
                .unwrap();
            Ok(response)
        };
        let mut socket =
            tungstenite::accept_hdr_with_config(stream, callback, Some(socket_config())).unwrap();
        while let Ok(message) = socket.read() {
            let reply = match message {
                Message::Binary(bytes) => Message::Binary(bytes),
                Message::Text(text) => {
                    let request: Value = serde_json::from_str(&text).unwrap();
                    let id = request["id"].clone();
                    Message::text(
                        match request["method"].as_str().unwrap() {
                            "config/read" => json!({"id": id, "result": result(projects.clone())}),
                            "echo" => json!({"id": id, "result": request["params"]}),
                            "big" => json!({"id": id, "result": "a".repeat(20 << 20)}),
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
        let projects = json!({
            text(&repo.parent): {"trust_level": "untrusted"},
            text(&repo.root): {"trust_level": "trusted"},
        });
        let (offered, extensions) = mpsc::channel();
        let listener = StdListener::bind(&server).unwrap();
        let fake = std::thread::spawn({
            let projects = projects.clone();
            move || serve(listener, projects, offered)
        });
        let _relay = start(&relay, &server, &repo.worktree, repo.root.clone()).unwrap();
        let worktree = text(&repo.worktree).to_owned();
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
            // Another folder, and a reply to a request that read nothing.
            assert_eq!(call(&mut socket, read(&elsewhere, json!(8)))["result"], result(projects.clone()));
            assert_eq!(call(&mut socket, json!({"id": 9, "method": "unasked"}))["result"], result(projects));
            // Frames past the read limit, both ways, and a binary one.
            let long = "b".repeat(2 << 20);
            let echoed = call(&mut socket, json!({"id": 10, "method": "echo", "params": {"long": long}}));
            assert_eq!(echoed["result"]["long"].as_str().map(str::len), Some(long.len()));
            let big = call(&mut socket, json!({"id": 11, "method": "big"}));
            assert_eq!(big["result"].as_str().map(str::len), Some(20 << 20));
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
        fake.join().unwrap();
    }

    #[tokio::test]
    async fn dropping_the_relay_closes_its_socket_and_its_links() {
        let sockets = tempfile::tempdir_in("/tmp").unwrap();
        let (server, path) = (sockets.path().join("server"), sockets.path().join("relay"));
        let listener = StdListener::bind(&server).unwrap();
        let relay = start(&path, &server, sockets.path(), sockets.path().into()).unwrap();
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

    // Opt in with KEEPDECK_TEST_CODEX=/path/to/codex. The stock app-server
    // in a disposable CODEX_HOME, with the user's layout: an untrusted parent
    // folder, a trusted main checkout and a worktree of it. No model is
    // contacted.
    #[tokio::test]
    async fn a_real_codex_server_reads_a_trusted_worktree_through_the_relay() {
        let Ok(binary) = std::env::var("KEEPDECK_TEST_CODEX") else {
            return;
        };
        let repo = repo();
        let home = tempfile::tempdir_in("/tmp").unwrap();
        std::fs::write(
            home.path().join("config.toml"),
            format!(
                "model = \"gpt-5\"\n[projects.{:?}]\ntrust_level = \"untrusted\"\n[projects.{:?}]\ntrust_level = \"trusted\"\n",
                text(&repo.parent),
                text(&repo.root)
            ),
        )
        .unwrap();
        let (server, relay) = (home.path().join("s"), home.path().join("r"));
        let mut process = std::process::Command::new(binary)
            .args([
                "app-server",
                "--listen",
                &format!("unix://{}", server.display()),
            ])
            .env("CODEX_HOME", home.path())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let _relay = start(&relay, &server, &repo.worktree, repo.root.clone()).unwrap();
        let worktree = text(&repo.worktree).to_owned();
        let projects = tokio::task::spawn_blocking(move || {
            let read = |path: &Path| {
                let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
                let stream = loop {
                    match StdStream::connect(path) {
                        Ok(stream) if server.exists() => break stream,
                        _ if std::time::Instant::now() < end => {
                            std::thread::sleep(std::time::Duration::from_millis(100))
                        }
                        _ => panic!("no app-server socket"),
                    }
                };
                stream
                    .set_read_timeout(Some(std::time::Duration::from_secs(30)))
                    .unwrap();
                let (mut socket, _) = tungstenite::client::client_with_config(
                    "ws://localhost/",
                    stream,
                    Some(socket_config()),
                )
                .unwrap();
                let init = json!({"clientInfo": {"name": "keepdeck-test", "version": "0"}});
                rpc(&mut socket, 1, "initialize", init).unwrap();
                socket
                    .send(Message::text(r#"{"method":"initialized"}"#))
                    .unwrap();
                let params = json!({"includeLayers": true, "cwd": worktree});
                rpc(&mut socket, 2, "config/read", params).unwrap()["config"]["projects"].clone()
            };
            (read(&server), read(&relay))
        })
        .await
        .unwrap();
        let worktree = text(&repo.worktree);
        assert!(
            projects.0.get(worktree).is_none(),
            "the server saves no entry of its own"
        );
        assert_eq!(projects.1[worktree]["trust_level"], "trusted");
        process.kill().unwrap();
        process.wait().unwrap();
    }
}
