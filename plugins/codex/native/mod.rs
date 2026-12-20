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

const INVALID_PLAN: &str = "Invalid Codex terminal plan.";

// A pane becomes an authenticated MCP caller after --check. The registry
// may still be reconciling its tools in this window. Repeat only tools/list
// and only before spawning the TUI. A fork or prompt is never replayed.
fn live_catalog(
    saved: Option<&Value>,
    mut list: impl FnMut() -> Option<Value>,
) -> Result<Value, &'static str> {
    let mut read = || {
        list()
            .as_ref()
            .and_then(deck::catalog)
            .ok_or("Could not read the KeepDeck tool catalog. Reopen this pane.")
    };
    let first = read()?;
    let Some(saved) = saved else { return Ok(first) };
    if deck::compatible(saved, &first) {
        return Ok(first);
    }
    let refreshed = read()?;
    if !deck::compatible(saved, &refreshed) {
        return Err("The KeepDeck tool catalog changed before Codex could attach. Check the installed tools and reopen this conversation.");
    }
    Ok(refreshed)
}

fn connect(args: &[String]) -> Result<i32, &'static str> {
    let [flag, endpoint, cd, cwd, tail @ ..] = args else {
        return Err(INVALID_PLAN);
    };
    if flag != "--remote" || cd != "--cd" {
        return Err(INVALID_PLAN);
    }
    let endpoint = endpoint
        .strip_prefix("unix://")
        .filter(|path| path.starts_with('/'))
        .ok_or(INVALID_PLAN)?;
    let exe = executable().ok_or("The native Codex executable is unavailable.")?;
    let pane = environment("KEEPDECK_CODEX_PANE").ok_or(INVALID_PLAN)?;
    let yolo = pane["yolo"] == true;
    if yolo && tail.first().is_some_and(|op| op == "resume") {
        return Err("Turn off YOLO before resuming a Codex conversation.");
    }
    let bridge = environment("KEEPDECK_BRIDGE").ok_or(INVALID_PLAN)?;
    let client = Deck::new("codex", &pane["deck"], bridge).ok_or(INVALID_PLAN)?;
    let saved = match tail {
        [] => None,
        [op, id] if matches!(op.as_str(), "resume" | "fork") => Some(
            deck::persisted(id)
                .ok_or("Cannot read the saved Codex conversation and its KeepDeck tools.")?,
        ),
        _ => return Err(INVALID_PLAN),
    };
    let namespace = live_catalog(saved.as_ref(), || client.tools())?;
    let matches = namespace.clone();
    let supports =
        move |id: &str| deck::persisted(id).is_some_and(|saved| deck::compatible(&saved, &matches));
    let adapter = Route::new(namespace, supports);
    let cwd =
        std::fs::canonicalize(cwd).map_err(|_| "The Codex working directory is unavailable.")?;
    relay::launch(endpoint, client, adapter, |path| {
        let mut command = Command::new(exe);
        command
            .arg("--remote")
            .arg(format!("unix://{path}"))
            .args(["-c", "disable_paste_burst=true", "--cd"])
            .arg(cwd);
        // The native TUI supplies the requested policy on this user's
        // thread only. No approval option reaches the shared server argv.
        if yolo {
            command.arg("--dangerously-bypass-approvals-and-sandbox");
        }
        command.args(tail);
        command
    })
    .map_err(|_| "KeepDeck could not connect this terminal to the shared Codex server.")
}

pub(super) fn run(args: Vec<String>) -> i32 {
    if args.first().is_some_and(|v| v == "--check") {
        return i32::from(!ready(&args[1..]));
    }
    connect(&args).unwrap_or_else(|message| {
        eprintln!("{message}");
        1
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tools(name: &str, description: &str) -> Value {
        json!([{"name": name, "description": description, "inputSchema": {}}])
    }

    #[test]
    fn a_transient_interface_change_refreshes_once_before_attachment() {
        let saved = deck::catalog(&tools("inbox", "old")).unwrap();
        let new = tools("inbox", "current");
        let mut replies = [tools("other", "different"), new.clone()].into_iter();
        let namespace = live_catalog(Some(&saved), || replies.next()).unwrap();
        assert_eq!(namespace, deck::catalog(&new).unwrap());
        assert_eq!(replies.len(), 0);
    }

    #[test]
    fn a_second_interface_change_aborts_without_retrying_a_third_time() {
        let saved = deck::catalog(&tools("inbox", "old")).unwrap();
        let mut replies = [
            tools("different", "first"),
            tools("another", "second"),
            tools("inbox", "old"),
        ]
        .into_iter();
        assert!(live_catalog(Some(&saved), || replies.next())
            .unwrap_err()
            .contains("catalog changed"));
        assert_eq!(replies.len(), 1);
    }

    #[test]
    fn fresh_launch_and_text_only_change_need_one_read() {
        let saved = deck::catalog(&tools("inbox", "old")).unwrap();
        for expected in [None, Some(&saved)] {
            let mut replies = [tools("inbox", "new")].into_iter();
            let namespace = live_catalog(expected, || replies.next()).unwrap();
            assert_eq!(namespace["tools"][0]["description"], "new");
        }
    }

    #[test]
    fn a_failed_or_malformed_tool_list_is_not_a_compatibility_retry() {
        let saved = deck::catalog(&tools("inbox", "old")).unwrap();
        for bad in [None, Some(json!([{"name":"inbox"}]))] {
            let mut replies = [bad, Some(tools("inbox", "old"))].into_iter();
            let result = live_catalog(Some(&saved), || replies.next().unwrap());
            assert!(result.is_err());
            assert_eq!(replies.len(), 1);
        }
    }
}
