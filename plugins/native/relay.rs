//! Private transport for an authenticated terminal. The agent plugin owns
//! the protocol and alone decides which messages establish an active turn.
use crate::deck::Deck;
use serde_json::Value;
use std::io::{ErrorKind, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::process::{Child, Command};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc, Arc,
};
use std::thread;
use std::time::{Duration, Instant};
use tungstenite::{Message, WebSocket};

type Channel = WebSocket<UnixStream>;
type Outcome<T> = Result<T, ()>;

pub(crate) trait Adapter {
    fn terminal(&mut self, message: Value, io: &mut Relay) -> Outcome<()>;
    fn server(&mut self, message: Value, io: &mut Relay) -> Outcome<()>;
    fn completed(&mut self, context: Value, result: Option<Value>, io: &mut Relay) -> Outcome<()>;
}

struct Completion {
    generation: u64,
    context: Value,
    result: Option<Value>,
}

pub(crate) struct Relay {
    terminal: Channel,
    server: Channel,
    pub deck: Arc<Deck>,
    generation: u64,
    send: mpsc::Sender<Completion>,
    notify: Arc<UnixStream>,
}

impl Relay {
    pub fn send_to_server(&mut self, message: Value) -> Outcome<()> {
        self.server
            .send(Message::text(message.to_string()))
            .map_err(|_| ())
    }

    pub fn send_to_terminal(&mut self, message: Value) -> Outcome<()> {
        self.terminal
            .send(Message::text(message.to_string()))
            .map_err(|_| ())
    }

    pub fn cancel(&mut self) {
        self.generation = self.generation.wrapping_add(1);
    }

    // A long-running tool must not block interrupts or terminal traffic.
    // Send results back to the event loop, which owns both WebSockets.
    pub fn invoke(&self, context: Value, name: &str, args: Value) {
        let deck = self.deck.clone();
        let send = self.send.clone();
        let signal = self.notify.clone();
        let name = name.to_owned();
        let generation = self.generation;
        let mut completion = Completion {
            generation,
            context,
            result: None,
        };
        let failure = completion.context.clone();
        if thread::Builder::new()
            .name("pane-tool".into())
            .spawn(move || {
                completion.result = deck.call(&name, args);
                if send.send(completion).is_ok() {
                    let _ = (&*signal).write(&[1]);
                }
            })
            .is_err()
        {
            let _ = self.send.send(Completion {
                generation,
                context: failure,
                result: None,
            });
        }
    }
}

static STOP: AtomicBool = AtomicBool::new(false);
extern "C" fn stop(_: libc::c_int) {
    STOP.store(true, Ordering::Relaxed);
}

fn incoming(socket: &mut Channel) -> Outcome<Option<Value>> {
    match socket.read() {
        Ok(Message::Text(text)) => serde_json::from_str(&text).map(Some).map_err(|_| ()),
        Ok(Message::Ping(_)) => {
            socket.flush().map_err(|_| ())?;
            Ok(None)
        }
        Ok(Message::Pong(_)) => Ok(None),
        Err(tungstenite::Error::Io(e))
            if matches!(
                e.kind(),
                ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted
            ) =>
        {
            Ok(None)
        }
        _ => Err(()),
    }
}

fn pump(
    mut io: Relay,
    mut adapter: impl Adapter,
    child: &mut Child,
    mut wake: UnixStream,
    replies: mpsc::Receiver<Completion>,
) -> Outcome<()> {
    use std::io::Read;
    let mut poll = [
        io.terminal.get_ref().as_raw_fd(),
        io.server.get_ref().as_raw_fd(),
        wake.as_raw_fd(),
    ]
    .map(|fd| libc::pollfd {
        fd,
        events: libc::POLLIN,
        revents: 0,
    });
    for socket in [&io.terminal, &io.server] {
        socket
            .get_ref()
            .set_read_timeout(Some(Duration::from_millis(1)))
            .map_err(|_| ())?;
    }
    while !STOP.load(Ordering::Relaxed) && child.try_wait().map_err(|_| ())?.is_none() {
        let mut active = false;
        if let Some(msg) = incoming(&mut io.terminal)? {
            adapter.terminal(msg, &mut io)?;
            active = true;
        }
        if let Some(msg) = incoming(&mut io.server)? {
            adapter.server(msg, &mut io)?;
            active = true;
        }
        while let Ok(reply) = replies.try_recv() {
            if reply.generation == io.generation {
                adapter.completed(reply.context, reply.result, &mut io)?;
            }
        }
        // Drain buffered WebSocket frames before sleeping on their fds.
        if active {
            continue;
        }
        // SAFETY: all three file descriptors are owned for this loop's lifetime.
        let result = unsafe { libc::poll(poll.as_mut_ptr(), poll.len() as _, 250) };
        if result < 0 && std::io::Error::last_os_error().kind() != ErrorKind::Interrupted {
            return Err(());
        }
        if result > 0 && poll[2].revents != 0 {
            let _ = wake.read(&mut [0; 256]);
        }
    }
    Ok(())
}

fn connect(
    listener: UnixListener,
    child: &mut Child,
    endpoint: &str,
    deck: Deck,
    adapter: impl Adapter,
) -> Outcome<()> {
    listener.set_nonblocking(true).map_err(|_| ())?;
    let deadline = Instant::now() + Duration::from_secs(15);
    let peer = loop {
        if STOP.load(Ordering::Relaxed)
            || Instant::now() >= deadline
            || child.try_wait().map_err(|_| ())?.is_some()
        {
            return Err(());
        }
        match listener.accept() {
            Ok((socket, _)) => break socket,
            Err(e) if e.kind() == ErrorKind::WouldBlock => thread::sleep(Duration::from_millis(10)),
            _ => return Err(()),
        }
    };
    drop(listener);
    // BSD inherits O_NONBLOCK from the listener. Large replies such as
    // config/read can otherwise hit WouldBlock partway through a frame.
    peer.set_nonblocking(false).map_err(|_| ())?;
    if keepdeck_pty::peer_pid(&peer) != Some(child.id()) {
        return Err(());
    }
    let app = UnixStream::connect(endpoint).map_err(|_| ())?;
    for socket in [&peer, &app] {
        socket
            .set_read_timeout(Some(Duration::from_secs(5)))
            .map_err(|_| ())?;
        socket
            .set_write_timeout(Some(Duration::from_secs(5)))
            .map_err(|_| ())?;
    }
    let terminal = tungstenite::accept(peer).map_err(|_| ())?;
    let (server, _) = tungstenite::client("ws://localhost/", app).map_err(|_| ())?;
    let (send, recv) = mpsc::channel();
    let (wake, notify) = UnixStream::pair().map_err(|_| ())?;
    pump(
        Relay {
            terminal,
            server,
            deck: Arc::new(deck),
            generation: 0,
            send,
            notify: Arc::new(notify),
        },
        adapter,
        child,
        wake,
        recv,
    )
}

pub(crate) fn launch(
    endpoint: &str,
    deck: Deck,
    adapter: impl Adapter,
    client: impl FnOnce(&str) -> Command,
) -> Outcome<i32> {
    let dir = tempfile::Builder::new()
        .prefix("kd-pane-")
        .permissions(std::fs::Permissions::from_mode(0o700))
        .tempdir_in("/tmp")
        .map_err(|_| ())?;
    let path = dir.path().join("client.sock");
    let listener = UnixListener::bind(&path).map_err(|_| ())?;
    let mut command = client(path.to_str().ok_or(())?);
    for (name, _) in std::env::vars_os() {
        if name.to_string_lossy().starts_with("KEEPDECK_") {
            command.env_remove(name);
        }
    }
    let mut child = command.spawn().map_err(|_| ())?;
    // Installed only inside the worker, after spawning its foreground TUI.
    // SAFETY: the handler performs only an atomic store.
    unsafe {
        libc::signal(libc::SIGINT, libc::SIG_IGN);
        for sig in [libc::SIGTERM, libc::SIGHUP] {
            libc::signal(sig, stop as *const () as libc::sighandler_t);
        }
    }
    let _ = connect(listener, &mut child, endpoint, deck, adapter);
    for _ in 0..50 {
        if let Ok(Some(exit)) = child.try_wait() {
            return Ok(exit.code().unwrap_or(1));
        }
        thread::sleep(Duration::from_millis(20));
    }
    let _ = child.kill();
    let _ = child.wait();
    Err(())
}
