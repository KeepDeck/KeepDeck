//! Codex-specific handshake and event translation. All PTY, WebSocket
//! and KeepDeck transports live in the shared worker library.
mod deck;
mod route;

use crate::deck::Deck;
use crate::relay::{self, Adapter, Relay};
use route::{Ports, Route};
use serde_json::{json, Value};
use std::io::Read;
use std::os::unix::net::UnixStream;
use std::process::Command;

impl Ports for Relay {
    fn app(&mut self, msg: Value) -> Result<(), ()> {
        self.send_to_server(msg)
    }
    fn tui(&mut self, msg: Value) -> Result<(), ()> {
        self.send_to_terminal(msg)
    }
    fn bind(&mut self, thread: &str, path: Option<&str>, source: &str) {
        self.deck.bind(thread, path, source)
    }
    fn status(&mut self, thread: &str, event: &str, ask: bool) -> Option<String> {
        deck::status(&self.deck, thread, event, ask)
    }
    fn call(&mut self, key: Value, thread: &str, name: &str, args: Value) {
        self.invoke(json!({"key":key,"thread":thread}), name, args)
    }
    fn cancel_calls(&mut self) {
        self.cancel();
    }
}

impl Adapter for Route {
    fn terminal(&mut self, msg: Value, io: &mut Relay) -> Result<(), ()> {
        self.from_tui(msg, io)
    }
    fn server(&mut self, msg: Value, io: &mut Relay) -> Result<(), ()> {
        self.from_app(msg, io)
    }
    fn completed(&mut self, ctx: Value, reply: Option<Value>, io: &mut Relay) -> Result<(), ()> {
        let result = if let Some(mut result) = reply.as_ref().and_then(deck::result) {
            if let Some(text) = io.status(ctx["thread"].as_str().ok_or(())?, "PostToolUse", true) {
                result["contentItems"]
                    .as_array_mut()
                    .ok_or(())?
                    .push(json!({"type":"inputText","text":text}));
            }
            result
        } else {
            json!({"success":false,"contentItems":[{"type":"inputText","text":"KeepDeck call failed"}]})
        };
        io.send_to_server(json!({"id":ctx["key"],"result":result}))
    }
}

fn executable() -> Option<std::path::PathBuf> {
    let path = keepdeck_env::find_program("codex", &std::env::var_os("PATH")?)?;
    let mut magic = [0u8; 4];
    std::fs::File::open(&path)
        .ok()?
        .read_exact(&mut magic)
        .ok()?;
    // The terminal must be the exact child. A wrapper that spawns a
    // grandchild cannot pass the kernel peer PID check.
    matches!(
        &magic,
        b"\xcf\xfa\xed\xfe" | b"\xca\xfe\xba\xbe" | b"\x7fELF"
    )
    .then_some(path)
}

fn ready(args: &[String]) -> bool {
    let Ok((left, _right)) = UnixStream::pair() else {
        return false;
    };
    if keepdeck_pty::peer_pid(&left) != Some(std::process::id()) || executable().is_none() {
        return false;
    }
    match args {
        [] => true,
        [op, id, catalog] if matches!(op.as_str(), "resume" | "fork") => {
            let current = serde_json::from_str(catalog)
                .ok()
                .as_ref()
                .and_then(deck::catalog);
            deck::persisted(id)
                .zip(current)
                .is_some_and(|(saved, current)| deck::compatible(&saved, &current))
        }
        _ => false,
    }
}

fn environment(key: &str) -> Option<Value> {
    serde_json::from_str(&std::env::var(key).ok()?).ok()
}

fn connect(args: &[String]) -> Option<i32> {
    let [flag, endpoint, cd, cwd, tail @ ..] = args else {
        return None;
    };
    if flag != "--remote" || cd != "--cd" || !endpoint.starts_with("unix:///") {
        return None;
    }
    let endpoint = endpoint.strip_prefix("unix://")?;
    let exe = executable()?;
    let pane = environment("KEEPDECK_CODEX_PANE")?;
    let client = Deck::new("codex", &pane["deck"], environment("KEEPDECK_BRIDGE")?)?;
    let namespace = deck::catalog(&client.tools()?)?;
    let matches = namespace.clone();
    let supports =
        move |id: &str| deck::persisted(id).is_some_and(|saved| deck::compatible(&saved, &matches));
    if !tail.is_empty()
        && !matches!(tail,[op,id] if matches!(op.as_str(),"resume"|"fork") && supports(id))
    {
        return None;
    }
    let adapter = Route::new(namespace, supports);
    let cwd = std::fs::canonicalize(cwd).ok()?;
    relay::launch(endpoint, client, adapter, |path| {
        let mut command = Command::new(exe);
        command
            .arg("--remote")
            .arg(format!("unix://{path}"))
            .args(["-c", "disable_paste_burst=true", "--cd"])
            .arg(cwd)
            .args(tail);
        command
    })
    .ok()
}

pub(super) fn run(args: Vec<String>) -> i32 {
    if args.first().is_some_and(|v| v == "--check") {
        return i32::from(!ready(&args[1..]));
    }
    connect(&args).unwrap_or_else(|| {
        eprintln!(
            "KeepDeck could not connect this Codex terminal. Check the CLI and tool catalog."
        );
        1
    })
}
