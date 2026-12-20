//! `keepdeck --mcp-shim [socket]` — the stdio↔socket pump MCP clients spawn.
//!
//! MCP clients speak stdio to a spawned server process; KeepDeck's server
//! is the app's unix socket. The shim is the adapter between the two, and
//! it rides the app binary itself rather than shipping as a sidecar: main()
//! short-circuits here before Tauri boots, so there is nothing extra to
//! bundle or sign, the shim's version always matches the app's, and the
//! connect command points at a binary the install already placed.
//!
//! It is a byte pump, nothing more. Framing, protocol and errors all live
//! server-side; the pump's one protocol duty is a flush per chunk, because
//! a line-buffered stdout would sit on a reply and stall the client.

use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;

/// The argv flag that turns the app binary into the shim. One home for the
/// string: the connect invocation each pane is handed is built from this
/// same constant, so the producer and the parser cannot drift.
pub(crate) const SHIM_FLAG: &str = "--mcp-shim";

/// Names WHICH pane this shim was spawned for. One home for the string: the
/// connect invocation is built from this same constant, so producer and
/// parser cannot drift.
pub(crate) const CLIENT_FLAG: &str = "--client";

/// A parsed `--mcp-shim` invocation. `socket` overrides the default
/// `<keepdeck_home>/mcp/mcp.sock` — the connect command always passes it
/// explicitly (the client's environment may resolve a different home), and
/// it also serves test isolation and cross-flavor connects.
pub struct ShimMode {
    pub library: Option<String>,
    pub socket: Option<PathBuf>,
    /// The pane secret KeepDeck minted for this spawn, when the invocation
    /// was injected rather than written by hand. Announced once on connect
    /// (see [`run`]) and never used for anything else here — what it MEANS
    /// is the deck's to decide.
    pub client: Option<String>,
}

/// Detect the shim flag in argv (argv[0] is skipped — a binary named after
/// the flag is not an invocation of it); the value, when present, is the
/// argument right after it. A following token that looks like another flag
/// is NOT a socket path — swallowing it would point the "cannot connect"
/// hint at a socket literally named "--verbose". None means "boot the app
/// normally".
pub fn shim_mode(args: impl IntoIterator<Item = String>) -> Option<ShimMode> {
    let mut args = args.into_iter().skip(1);
    while let Some(arg) = args.next() {
        if arg == SHIM_FLAG {
            // The slot's value is CONSUMED before it is judged, so a flag
            // found there must be handed back to the scan below rather than
            // dropped: `--mcp-shim --client <secret>` used to eat the
            // `--client` token and leave the connection without its secret.
            let mut socket = None;
            let mut next = args.next();
            match next.as_deref() {
                Some(value) if !value.starts_with('-') => {
                    socket = next.take().map(PathBuf::from);
                }
                _ => {}
            }
            let mut client = None;
            let mut library = None;
            let mut rest = next.into_iter().chain(args);
            while let Some(arg) = rest.next() {
                if arg == "--library" {
                    library = Some(rest.next().unwrap_or_default());
                } else if arg == CLIENT_FLAG && client.is_none() {
                    client = rest.next().filter(|value| !value.starts_with('-'));
                }
            }
            return Some(ShimMode { socket, client, library });
        }
    }
    None
}

/// The pane secret carried by `KEEPDECK_BRIDGE`, when this process inherited
/// one.
///
/// The fallback identity, and for one client the ONLY one: kimi takes its
/// MCP servers from a plugin manifest, which is per INSTALL rather than per
/// pane, so there is nowhere in that invocation to write a secret. But an
/// MCP server is a child of the agent, which is a child of the pane, and the
/// whole tree inherits this variable already — the reporters name their pane
/// exactly this way. Measured (2026-08-01): claude, opencode and kimi all
/// pass their environment to MCP children; codex does not, and codex takes
/// the injected flag instead.
///
/// Parsed rather than pattern-matched because the value is KeepDeck's own
/// JSON. Any failure yields None: the connection names no pane, and the deck
/// refuses its every request as no-secret.
fn bridge_secret() -> Option<String> {
    let raw = std::env::var("KEEPDECK_BRIDGE").ok()?;
    let parsed: serde_json::Value = serde_json::from_str(&raw).ok()?;
    let token = parsed.get("token")?.as_str()?;
    (!token.is_empty()).then(|| token.to_string())
}

/// The line a connection opens with, naming its pane. The shim is not its
/// only writer: the opencode plugin greets the socket itself
/// (plugins/opencode/resources/keepdeck-plugin/deck-socket.js). Both are held
/// to `client-greeting.json`, which the reader's tests read too.
fn greeting(client: &str, library: Option<&str>) -> String {
    let mut greeting = serde_json::json!({
        "jsonrpc": "2.0",
        "method": "deck/client",
        "params": { "token": client },
    });
    if let Some(name) = library {
        greeting["params"]["library"] = name.into();
    }
    greeting.to_string()
}

/// Run the pump to completion. Returns the process exit code: 0 once the
/// server closes the connection (page reload, app quit), non-zero when there
/// is nothing to connect to — with a hint, because "KeepDeck is not running"
/// is the overwhelmingly likely cause.
pub fn run(mode: ShimMode) -> i32 {
    let Some(path) = mode.socket.or_else(crate::paths::mcp_socket) else {
        eprintln!("keepdeck-mcp: no home directory and no socket argument");
        return 2;
    };
    let socket = match UnixStream::connect(&path) {
        Ok(socket) => socket,
        Err(e) => {
            eprintln!(
                "keepdeck-mcp: cannot connect to {} ({e}) — is KeepDeck running?",
                path.display()
            );
            return 1;
        }
    };
    // Introduce ourselves before a single byte of the client's own traffic:
    // the deck binds the name to THIS connection, and refuses a request that
    // came before it as no-secret. A failed greeting does not stop the pump:
    // the client then hears the deck refuse each request and why, rather
    // than a pipe that went dead.
    // The injected flag first, the inherited environment second: an explicit
    // argument is the deck naming this invocation, and it must win over a
    // variable a whole process tree shares.
    if let Some(client) = mode.client.or_else(bridge_secret) {
        let mut stream = &socket;
        if let Err(e) = writeln!(stream, "{}", greeting(&client, mode.library.as_deref())) {
            eprintln!("keepdeck-mcp: could not announce this pane ({e})");
        }
    }
    match pump(std::io::stdin(), &mut std::io::stdout(), socket) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("keepdeck-mcp: {e}");
            1
        }
    }
}

/// Copy `input` into the socket and the socket into `output` until the
/// server side closes. Input EOF (the client is done) half-closes the
/// socket so the server sees it; the uplink thread is deliberately NOT
/// joined — after the server closes, a client that keeps stdin open would
/// otherwise pin the process on a read that never returns. The process exit
/// reaps it.
fn pump<W: Write>(
    input: impl Read + Send + 'static,
    output: &mut W,
    socket: UnixStream,
) -> std::io::Result<()> {
    let mut uplink = socket.try_clone()?;
    std::thread::Builder::new()
        .name("keepdeck-mcp uplink".into())
        .spawn(move || {
            let mut input = input;
            let mut buf = [0u8; 8192];
            loop {
                match input.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        if uplink.write_all(&buf[..n]).is_err() {
                            break;
                        }
                    }
                    // A signal must not masquerade as client EOF — that
                    // would half-close a session mid-conversation.
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(_) => break,
                }
            }
            let _ = uplink.shutdown(std::net::Shutdown::Write);
        })?;

    let mut downlink = socket;
    let mut buf = [0u8; 8192];
    loop {
        match downlink.read(&mut buf) {
            Ok(0) => return Ok(()),
            Ok(n) => {
                output.write_all(&buf[..n])?;
                output.flush()?;
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    /// Read the secret out of a `KEEPDECK_BRIDGE` value without touching the
    /// process environment — the parse is the whole logic, and tests that
    /// set env vars race each other inside one test binary.
    fn secret_in(raw: &str) -> Option<String> {
        let parsed: serde_json::Value = serde_json::from_str(raw).ok()?;
        let token = parsed.get("token")?.as_str()?;
        (!token.is_empty()).then(|| token.to_string())
    }

    #[test]
    fn the_bridge_variable_names_the_pane_when_no_flag_was_injected() {
        // The only identity kimi's MCP servers can produce: they come from a
        // plugin manifest, which is per install, so nothing per-pane can be
        // written into the invocation.
        assert_eq!(
            secret_in(r#"{"v":1,"dir":"/run","pane":"pane-2","token":"sec-9"}"#).as_deref(),
            Some("sec-9"),
        );
        // Anything unusable is no secret, never a guess — and the deck
        // refuses such a connection: no variable, not JSON, no token, an
        // empty one, or a token that is not a string at all.
        for hostile in [
            "",
            "not json",
            r#"{"v":1,"pane":"pane-2"}"#,
            r#"{"token":""}"#,
            r#"{"token":42}"#,
            "[]",
        ] {
            assert_eq!(secret_in(hostile), None, "must refuse {hostile:?}");
        }
    }

    #[test]
    fn the_greeting_is_the_shared_line_byte_for_byte() {
        // The opencode plugin writes the same line from JS; both writers and
        // the reader (bridge.rs) are held to one file.
        let shared: serde_json::Value = serde_json::from_str(include_str!("client-greeting.json"))
            .expect("the shared greeting parses");
        let token = shared["token"].as_str().expect("a token");
        assert_eq!(greeting(token, None), shared["line"].as_str().expect("a line"));
    }

    #[test]
    fn shim_mode_parses_flag_and_optional_socket() {
        assert!(shim_mode(args(&["keepdeck"])).is_none());
        let bare = shim_mode(args(&["keepdeck", "--mcp-shim"])).unwrap();
        assert_eq!(bare.socket, None);
        let with_path = shim_mode(args(&["keepdeck", "--mcp-shim", "/tmp/x.sock"])).unwrap();
        assert_eq!(with_path.socket, Some(PathBuf::from("/tmp/x.sock")));
    }

    #[test]
    fn shim_mode_reads_the_pane_secret_when_the_invocation_was_injected() {
        let injected = shim_mode(args(&[
            "keepdeck",
            "--mcp-shim",
            "/tmp/x.sock",
            "--client",
            "5f3c",
        ]))
        .unwrap();
        assert_eq!(injected.socket, Some(PathBuf::from("/tmp/x.sock")));
        assert_eq!(injected.client.as_deref(), Some("5f3c"));

        // An invocation without the flag carries no secret of its own: the
        // shim then names its pane by the bridge secret it inherited.
        let unflagged = shim_mode(args(&["keepdeck", "--mcp-shim", "/tmp/x.sock"])).unwrap();
        assert_eq!(unflagged.client, None);

        // A flag where the secret should be is not a secret.
        let flagged =
            shim_mode(args(&["keepdeck", "--mcp-shim", "/tmp/x.sock", "--client", "--verbose"]))
                .unwrap();
        assert_eq!(flagged.client, None);
    }

    #[test]
    fn shim_mode_ignores_argv0_and_flag_like_socket_args() {
        // A binary named after the flag is not an invocation of it.
        assert!(shim_mode(args(&["--mcp-shim"])).is_none());
        // A following flag is not a socket path — the default must serve,
        // not a socket literally named "--verbose".
        let flagged = shim_mode(args(&["keepdeck", "--mcp-shim", "--verbose"])).unwrap();
        assert_eq!(flagged.socket, None);

        // And the token in that slot is handed BACK to the scan, not eaten:
        // the socket slot's value is consumed before it is judged, so
        // `--mcp-shim --client <secret>` used to lose the secret entirely, and
        // the deck would now refuse every call from the pane.
        let kept =
            shim_mode(args(&["keepdeck", "--mcp-shim", "--client", "5f3c"])).unwrap();
        assert_eq!(kept.socket, None);
        assert_eq!(kept.client.as_deref(), Some("5f3c"));
    }

    /// A Write the pump can own while the test still reads it.
    #[derive(Clone, Default)]
    struct SharedBuf(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);
    impl Write for SharedBuf {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    /// A Write that hands each chunk the pump writes to the test as it is
    /// written — so the test waits on the bytes themselves, not a busy loop.
    struct Chunks(std::sync::mpsc::Sender<Vec<u8>>);
    impl Write for Chunks {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            let _ = self.0.send(buf.to_vec());
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    /// A socket path in a directory THIS call created — the create is the
    /// claim, so a recycled pid can never hand a test an earlier run's
    /// leftovers (nothing here sweeps /tmp).
    fn temp_sock() -> PathBuf {
        use std::sync::atomic::{AtomicU64, Ordering};
        static N: AtomicU64 = AtomicU64::new(0);
        loop {
            let dir = std::env::temp_dir().join(format!(
                "kd-shim-{}-{}",
                std::process::id(),
                N.fetch_add(1, Ordering::SeqCst)
            ));
            if std::fs::create_dir(&dir).is_ok() {
                return dir.join("mcp.sock");
            }
        }
    }

    #[test]
    fn shim_and_server_speak_end_to_end() {
        // The real server (mcp_server) and the real pump, joined by the real
        // socket: client EOF propagates through the shim to the server, whose
        // connection close ends the pump — the whole life of a session.
        let path = temp_sock();
        let handler: crate::mcp::server::LineHandler =
            std::sync::Arc::new(|_| Box::new(|line: &str| Some(line.to_uppercase())));
        let server = crate::mcp::server::McpServer::default();
        server.enable(&path, handler).expect("server");

        let socket = UnixStream::connect(&path).expect("connect");
        let output = SharedBuf::default();
        pump(Cursor::new(b"hello\n".to_vec()), &mut output.clone(), socket).expect("pump");

        assert_eq!(output.0.lock().unwrap().as_slice(), b"HELLO\n");
        server.disable();
    }

    #[test]
    fn disabling_the_server_releases_a_connected_shim() {
        let path = temp_sock();
        let handler: crate::mcp::server::LineHandler =
            std::sync::Arc::new(|_| Box::new(|line: &str| Some(line.to_uppercase())));
        let server = crate::mcp::server::McpServer::default();
        server.enable(&path, handler).expect("enable");

        // Stdin that never EOFs: the far end of a pair, kept open — the pump
        // must end because the SERVER went away, not because input ran dry.
        let (input, input_feed) = UnixStream::pair().expect("pair");
        let socket = UnixStream::connect(&path).expect("connect");
        let (chunks, written) = std::sync::mpsc::channel();
        let pumped = std::thread::spawn(move || pump(input, &mut Chunks(chunks), socket));
        {
            let mut feed = &input_feed;
            writeln!(feed, "ping").expect("feed");
        }
        // The WHOLE reply, so the disable provably cuts a live session and
        // not the reply itself: the server writes a line's body and its
        // newline separately, and a disable between the two takes the
        // newline with it (task-549). A pump that died first ends the wait;
        // the deadline is a fuse for a server that never ends its line, not
        // a budget — a working one answers in microseconds.
        let mut reply = Vec::new();
        while !reply.ends_with(b"\n") {
            reply.extend(
                written
                    .recv_timeout(std::time::Duration::from_secs(10))
                    .expect("the pump to hand over the whole reply line"),
            );
        }

        server.disable();

        pumped.join().unwrap().expect("pump ends cleanly");
        reply.extend(written.try_iter().flatten());
        assert_eq!(reply, b"PING\n");
        drop(input_feed);
    }

    #[test]
    fn an_interrupted_read_is_retried_not_read_as_end_of_input() {
        /// Yields EINTR once, then the payload, then EOF.
        struct Interrupting {
            step: u8,
        }
        impl Read for Interrupting {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                self.step += 1;
                match self.step {
                    1 => Err(std::io::Error::from(std::io::ErrorKind::Interrupted)),
                    2 => {
                        let payload = b"after the signal\n";
                        buf[..payload.len()].copy_from_slice(payload);
                        Ok(payload.len())
                    }
                    _ => Ok(0),
                }
            }
        }

        let (near, far) = UnixStream::pair().expect("socketpair");
        let server = std::thread::spawn(move || {
            let mut far = far;
            let mut received = Vec::new();
            far.read_to_end(&mut received).expect("read to EOF");
            received
        });
        // A signal must not masquerade as client EOF: treating it as one
        // would half-close the session and drop the line that follows.
        pump(Interrupting { step: 0 }, &mut Vec::new(), near).expect("pump");
        assert_eq!(server.join().unwrap(), b"after the signal\n");
    }

    #[test]
    fn pump_carries_both_directions_and_propagates_input_eof() {
        let (near, far) = UnixStream::pair().expect("socketpair");
        let server = std::thread::spawn(move || {
            let mut far = far;
            let mut received = Vec::new();
            far.read_to_end(&mut received).expect("read to client EOF");
            far.write_all(b"reply\n").expect("write");
            received
            // Dropping `far` closes the server side; the pump must then end.
        });

        let mut output = Vec::new();
        pump(Cursor::new(b"request\n".to_vec()), &mut output, near).expect("pump");

        assert_eq!(server.join().unwrap(), b"request\n");
        assert_eq!(output, b"reply\n");
    }
}
