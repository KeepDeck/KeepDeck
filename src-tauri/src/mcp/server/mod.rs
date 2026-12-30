//! The MCP transport's socket — its On/Off and its lines.
//!
//! The command registry's external transport listens on ONE unix socket at
//! `<keepdeck_home>/mcp/mcp.sock`, a [`UnixDoor`]. This module owns when that
//! door is open: the webview's MCP service maps 1:1 onto
//! [`McpServer::enable`] / [`McpServer::disable`] — up means "the file exists
//! and accepts connections", down means "the file is gone and every client
//! was disconnected" — while the app keeps running (a page reload is one
//! disable and one enable).
//!
//! What travels over a connection is one JSON line per message (the MCP stdio
//! framing, verbatim — the bundled shim forwards bytes untouched). Each line
//! is answered by the injected [`LineHandler`], so this module knows nothing
//! about MCP itself: the webview bridge owns semantics, and the lifecycle
//! stays testable with a plain echo handler.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use crate::unix_door::{Serve, UnixDoor};

/// Invalidations on this exact connection. The weak writer cannot
/// prolong its lifetime or send a notification to a subsequent client.
pub(crate) type Notify = Box<dyn Fn(&'static str, &dyn Fn() -> bool) -> bool + Send>;
pub(crate) type Observe = Box<dyn FnOnce(Notify) + Send>;

pub(crate) struct Tracked {
    pub work: Box<dyn FnOnce() -> String + Send>,
    pub cancel: Box<dyn FnOnce() + Send>,
}

/// What one line gets: AT MOST one reply line.
pub(crate) enum Reply {
    /// A JSON-RPC notification, which must never be answered.
    Nothing,
    Line(String),
    Tracked(Tracked),
    /// Decide what can still be published after waiting for the writer.
    /// Install the observer only after the response has gone out.
    Checked {
        publish: Box<dyn FnOnce() -> String + Send>,
        observe: Option<Observe>,
    },
    /// Work on a thread of its own, answered when it is done: the lines after
    /// this one are served meanwhile, so one slow answer holds up no other.
    Later(Box<dyn FnOnce() -> Option<String> + Send>),
}

/// Answers the request lines of one connection.
pub(crate) type ConnectionHandler = Box<dyn FnMut(&str) -> Reply + Send>;

/// Makes one handler per CONNECTION. Per connection, not per socket, because
/// a client may introduce ITSELF on the wire (see the `deck/client` preamble
/// in [`crate::mcp::bridge`]) and what it said belongs to that connection
/// alone. It is handed the connecting process, as the kernel names it; None
/// when it could not be told. The factory itself is shared across the
/// door's threads.
pub(crate) type LineHandler = Arc<dyn Fn(Option<u32>) -> ConnectionHandler + Send + Sync>;

/// Managed state: the socket's door, open while a webview holds it up.
#[derive(Default)]
pub struct McpServer {
    inner: Mutex<Option<UnixDoor>>,
}

impl McpServer {
    /// Bring the socket up at `path`. Idempotent: enabling while running IS
    /// the state the caller asked for, so it reports the existing socket.
    pub(crate) fn enable(&self, path: &Path, handler: LineHandler) -> Result<PathBuf, String> {
        let mut inner = self.inner.lock().expect("mcp server poisoned");
        if let Some(door) = inner.as_ref() {
            if !door.is_dead() {
                return Ok(door.path().to_path_buf());
            }
            // The accept loop died abnormally — idempotence must not hand
            // back a corpse. Close the remains (the join returns at once, the
            // thread is gone) and open afresh.
            log::warn!("mcp: accept loop had died — restarting the socket");
            drop(inner.take());
        }
        let door = UnixDoor::open(path, "mcp", lines(handler))?;
        let served = door.path().to_path_buf();
        *inner = Some(door);
        Ok(served)
    }

    /// Tear the socket down: stop accepting, disconnect every client, remove
    /// the file. Idempotent — Off while off is a no-op, not an error.
    ///
    /// The lock is held across the WHOLE close (safe: no other thread takes
    /// it — the door's threads never touch this mutex). Released mid-way, a
    /// concurrent enable could bind a fresh socket that the tail of this
    /// close then unlinks — On with no file to connect to.
    pub(crate) fn disable(&self) {
        let mut inner = self.inner.lock().expect("mcp server poisoned");
        drop(inner.take());
    }
}

/// One connection of the MCP door: read a line, answer at most a line, until
/// the client leaves, a write fails, or the door is closed under it. It is
/// over once the answers still being worked on are written too: a client that
/// has said its last line still reads them.
fn lines(handler: LineHandler) -> Serve {
    Arc::new(move |stream: UnixStream, peer| {
        let Ok(writer) = stream.try_clone().map(Mutex::new) else { return };
        let writer = Arc::new(writer);
        let send = |reply: String| {
            let mut writer = writer.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            writeln!(writer, "{reply}")
        };
        // This connection's own handler: what the client says about itself
        // must not leak into anyone else's requests.
        let mut answer = handler(peer);
        std::thread::scope(|scope| {
            let mut input = BufReader::new(stream).lines();
            while let Some(line) = input.next() {
                let Ok(line) = line else { break };
                if line.trim().is_empty() {
                    continue;
                }
                let sent = match answer(&line) {
                    Reply::Nothing => Ok(()),
                    Reply::Line(reply) => send(reply),
                    Reply::Checked { publish, observe } => {
                        let sent = {
                            let mut stream = writer.lock().unwrap_or_else(|e| e.into_inner());
                            let line = publish();
                            writeln!(stream, "{line}")
                        };
                        sent.map(|()| {
                            let Some(arm) = observe else { return };
                            let socket = Arc::downgrade(&writer);
                            arm(Box::new(move |line, current| {
                                let Some(writer) = socket.upgrade() else { return false };
                                let mut stream = writer.lock().unwrap_or_else(|e| e.into_inner());
                                current() && writeln!(stream, "{line}").is_ok()
                            }));
                        })
                    }
                    Reply::Tracked(Tracked {work,cancel}) => {
                        // One request per TUI socket. A route change closes
                        // the client end. Fence the ticket even during Git I/O.
                        let started = std::thread::Builder::new().name("keepdeck panel reply".into())
                            .spawn_scoped(scope, || {
                                let _ = send(work());
                                if let Ok(stream) = writer.lock() {
                                    let _ = stream.shutdown(std::net::Shutdown::Both);
                                }
                            });
                        if started.is_ok() {
                            let _ = input.next();
                        }
                        cancel();
                        break;
                    }
                    Reply::Later(work) => std::thread::Builder::new()
                        .name("keepdeck mcp reply".into())
                        .spawn_scoped(scope, || {
                            if let Some(reply) = work() {
                                // A client gone meanwhile ends the read too.
                                let _ = send(reply);
                            }
                        })
                        .map(|_| ()),
                };
                if sent.is_err() {
                    break;
                }
            }
        });
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::unix_door::test_support::temp_sock;

    fn upper() -> LineHandler {
        Arc::new(|_| Box::new(|line: &str| Reply::Line(line.to_uppercase())))
    }

    /// Connect, send one line, read one reply line.
    fn roundtrip(path: &Path, msg: &str) -> String {
        let mut stream = UnixStream::connect(path).expect("connect");
        let mut reader = BufReader::new(stream.try_clone().expect("clone"));
        writeln!(stream, "{msg}").expect("write");
        let mut reply = String::new();
        reader.read_line(&mut reply).expect("read");
        reply.trim_end().to_string()
    }

    /// Serve one connection of `handler` on a socketpair, as the door would,
    /// with no peer; the client end comes back.
    pub(crate) fn connected(handler: LineHandler) -> UnixStream {
        let (client, served) = UnixStream::pair().expect("socketpair");
        let serve = lines(handler);
        std::thread::spawn(move || serve(served, None));
        client
    }

    #[test]
    fn disconnect_withdraws_a_private_call_while_the_worker_is_still_waiting() {
        let (notice,wait) = std::sync::mpsc::channel();
        let mut socket = connected(Arc::new(move |_| {
            let tx = notice.clone();
            Box::new(move |_| {
                let (release,worker) = std::sync::mpsc::channel();
                let tx = tx.clone();
                Reply::Tracked(Tracked {
                    work: Box::new(move || {
                        let _ = worker.recv_timeout(std::time::Duration::from_secs(5));
                        String::new()
                    }),
                    cancel: Box::new(move || {
                        let _ = tx.send(());
                        let _ = release.send(());
                    })
                })
            })
        }));
        writeln!(socket,"start").unwrap();
        drop(socket);
        wait.recv_timeout(std::time::Duration::from_secs(2)).unwrap();
    }

    #[test]
    fn a_none_reply_writes_nothing_and_keeps_the_connection() {
        // Notification-style lines (here: a '!' prefix) produce no reply;
        // the NEXT request's reply must be the first thing the client reads.
        let client = connected(Arc::new(|_| {
            Box::new(|line: &str| if line.starts_with('!') { Reply::Nothing } else { Reply::Line(line.to_uppercase()) })
        }));
        let mut writer = client.try_clone().expect("clone");
        let mut reader = BufReader::new(client);
        writeln!(writer, "!notify").expect("write");
        writeln!(writer, "request").expect("write");
        let mut reply = String::new();
        reader.read_line(&mut reply).expect("read");
        assert_eq!(reply.trim_end(), "REQUEST");
    }

    #[test]
    fn a_later_reply_holds_up_no_other_and_outlives_the_clients_last_line() {
        let (finish, wait) = std::sync::mpsc::channel::<()>();
        let wait = Arc::new(Mutex::new(wait));
        let client = connected(Arc::new(move |_| {
            let wait = wait.clone();
            Box::new(move |line: &str| {
                let (line, wait) = (line.to_uppercase(), wait.clone());
                match line.as_str() {
                    "SLOW" => Reply::Later(Box::new(move || wait.lock().unwrap().recv().ok().map(|()| line))),
                    _ => Reply::Line(line),
                }
            })
        }));
        let mut writer = client.try_clone().expect("clone");
        let mut reader = BufReader::new(client);
        let mut read = || {
            let mut reply = String::new();
            reader.read_line(&mut reply).expect("read");
            reply.trim_end().to_string()
        };
        writeln!(writer, "slow").expect("write");
        writeln!(writer, "quick").expect("write");
        assert_eq!(read(), "QUICK");
        writer.shutdown(std::net::Shutdown::Write).expect("half-close");
        finish.send(()).expect("the work waits");
        assert_eq!(read(), "SLOW");
        assert_eq!(read(), "", "the connection is over");
    }

    #[test]
    fn each_connection_gets_its_own_handler() {
        // What a client says about ITSELF (the `deck/client` preamble) is
        // remembered by its handler, so two connections sharing one would
        // answer for each other.
        let handler: LineHandler = Arc::new(|_| {
            let mut seen = 0u32;
            Box::new(move |_line: &str| {
                seen += 1;
                Reply::Line(seen.to_string())
            })
        });
        let mut replies = Vec::new();
        for _ in 0..2 {
            let client = connected(handler.clone());
            let mut writer = client.try_clone().expect("clone");
            let mut reader = BufReader::new(client);
            writeln!(writer, "first").expect("write");
            let mut reply = String::new();
            reader.read_line(&mut reply).expect("read");
            replies.push(reply.trim_end().to_string());
        }
        // Both connections are on their FIRST line, so both answer "1".
        assert_eq!(replies, vec!["1", "1"]);
    }

    #[test]
    fn disable_disconnects_clients_and_removes_the_socket() {
        let path = temp_sock();
        let server = McpServer::default();
        server.enable(&path, upper()).expect("enable");
        let stream = UnixStream::connect(&path).expect("connect");
        let mut reader = BufReader::new(stream);

        server.disable();

        // The blocked read must END (EOF or reset) — a client left believing
        // it is connected is exactly what Off must not produce.
        let mut buf = String::new();
        let read = reader.read_line(&mut buf);
        assert!(matches!(read, Ok(0)) || read.is_err());
        assert!(!path.exists(), "Off leaves no socket file behind");
    }

    #[test]
    fn re_enable_serves_again_and_enable_is_idempotent() {
        let path = temp_sock();
        let server = McpServer::default();
        server.enable(&path, upper()).expect("enable");
        server.disable();
        let served = server.enable(&path, upper()).expect("re-enable");
        assert_eq!(served, path);
        // A second enable reports the running socket instead of failing —
        // an enable asserts a state, it is not an action counter.
        let again = server.enable(&path, upper()).expect("enable while on");
        assert_eq!(again, path);
        assert_eq!(roundtrip(&path, "back"), "BACK");
        server.disable();
    }
}
