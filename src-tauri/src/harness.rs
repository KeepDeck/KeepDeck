//! The host harness: the app itself — [`crate::compose`], its state, setup
//! and one list of commands — on Tauri's test runtime, serving the page's
//! tests over a pipe. Built only with the `host-harness` feature, into the
//! `kd-host` binary; never part of a release.
//!
//! The pipe is JSON lines on stdin and stdout:
//! - in: `{"id", "cmd", "args"}` — a command, by the name the page invokes it
//!   by; `{"watch": name}` — forward the app's events of that name;
//!   `{"menu": id}` — the native menu's item `id` chosen, into the entry the
//!   app's menu event takes;
//! - out: `{"ready": true}` once the app's setup has run and its window's
//!   machine has built the window; `{"id", "ok"}` or
//!   `{"id", "error"}` per command; `{"channel", "index", "message"}` per
//!   message of any channel a command was handed; `{"event", "payload"}` per
//!   watched event; `{"display", …}` per call the window's terminal display
//!   is told — a recording, attached at the page's first claim, which says
//!   at attach that the page shows it through, at scale 2, with a cell of
//!   16 × 32 and overlay scrollers: `{"display": "attached", "text"}`,
//!   `{"display": "connect"}`, `{"display": "place", "epoch", "shown":
//!   [{"view", "rect", "clip"}], "blur"}` (a hole's `clip` only when it is
//!   clipped, `blur` only when the layout blurs), `{"display": "show",
//!   "view", "text", "grid"}` (the Frame's rows as text, and the grid it is
//!   drawn at: its view's), `{"display": "release", "view"}`.
//!
//! Each request enters [`tauri::Webview::on_message`], the same entry a
//! window's IPC takes, so the app's generated command wrappers run as they
//! are — argument names, state, errors — and there is no second list of
//! commands. When the pipe closes, the host stops what the app started — its
//! sessions, the plugins' rpc servers — and exits.

use crate::terminal_core::recording::{text, RecordingWindow, Told};
use crate::terminal_core::WindowDisplay;
use keepdeck_terminal::domain::layout::CssRect;
use serde::Serialize;
use serde_json::value::RawValue;
use serde_json::{json, Value};
use std::io::BufRead;
use tauri::ipc::{CallbackFn, InvokeBody, InvokeResponse, InvokeResponseBody};
use tauri::test::{mock_builder, INVOKE_KEY};
use tauri::webview::InvokeRequest;
use tauri::Listener;

/// The host's own log, to stderr — where a test's tape picks it up.
struct Stderr;

impl log::Log for Stderr {
    fn enabled(&self, metadata: &log::Metadata) -> bool {
        metadata.level() <= log::max_level()
    }

    fn log(&self, record: &log::Record) {
        if self.enabled(record.metadata()) {
            eprintln!("[{} {}] {}", record.level(), record.target(), record.args());
        }
    }

    fn flush(&self) {}
}

static LOG: Stderr = Stderr;

fn say(line: impl Serialize) {
    match serde_json::to_string(&line) {
        Ok(line) => println!("{line}"),
        Err(e) => println!("{}", json!({ "fault": format!("a line that is not JSON: {e}") })),
    }
}

/// A response's body as the page would read it: the text the app wrote,
/// handed on whole. Parsed into a `Value`, its objects' keys would come out
/// sorted — and the page reads them in the order the app wrote them. The
/// pipe is one line per message, so a body written over several lines is
/// said, not split. No command answers with raw bytes; one that does is
/// said, not lost.
fn body(body: &InvokeResponseBody) -> Result<Box<RawValue>, String> {
    match body {
        InvokeResponseBody::Json(text) if text.contains('\n') => Err("a response written over several lines: the pipe carries one line each".to_owned()),
        InvokeResponseBody::Json(text) => RawValue::from_string(text.clone()).map_err(|e| format!("a response that is not JSON: {e}")),
        InvokeResponseBody::Raw(bytes) => Err(format!("a raw response of {} bytes: the pipe carries JSON", bytes.len())),
    }
}

/// A command's answer, on the pipe.
#[derive(Serialize)]
struct Answered<'a> {
    id: &'a Value,
    ok: &'a RawValue,
}

/// A message of a channel a command was handed, on the pipe.
#[derive(Serialize)]
struct Message<'a> {
    channel: u32,
    index: usize,
    message: &'a RawValue,
}

/// A watched event, on the pipe; a payload that is not JSON as null.
#[derive(Serialize)]
struct Heard<'a> {
    event: &'a str,
    payload: Option<&'a RawValue>,
}

/// What the window's terminal display is told, on the pipe.
fn displayed(told: Told) {
    let rect = |rect: CssRect| json!({ "x": rect.x, "y": rect.y, "width": rect.width, "height": rect.height });
    say(match told {
        Told::Attached(size) => {
            let size = json!({ "size": size.size, "lineHeight": size.line_height });
            json!({ "display": "attached", "text": size })
        }
        Told::Connect => json!({ "display": "connect" }),
        Told::Place(layout) => {
            let shown: Vec<Value> = layout
                .shown
                .iter()
                .map(|placed| {
                    let mut hole = json!({ "view": placed.view.0, "rect": rect(placed.rect) });
                    if let Some(clip) = placed.clip {
                        hole["clip"] = rect(clip);
                    }
                    hole
                })
                .collect();
            let mut place = json!({ "display": "place", "epoch": layout.epoch.0, "shown": shown });
            if let Some(blur) = layout.blurred() {
                place["blur"] = json!(blur);
            }
            place
        }
        Told::Show(view, frame) => {
            json!({ "display": "show", "view": view.0, "text": text(&frame), "grid": frame.grid() })
        }
        Told::Release(view) => json!({ "display": "release", "view": view.0 }),
        Told::Forget(view) => json!({ "display": "forget", "view": view.0 }),
    });
}

/// How long this app waits: as the app does, but for what the arguments
/// say — `--stop-grace-ms`, `--window-quiet-ms`, `--tail-poll-ms`.
/// Arguments, not the environment, which the agents would inherit.
fn waits(mut args: impl Iterator<Item = String>) -> Result<crate::Waits, String> {
    let mut waits = crate::WAITS;
    while let Some(arg) = args.next() {
        let wait = match arg.as_str() {
            "--stop-grace-ms" => &mut waits.stop_grace,
            "--window-quiet-ms" => &mut waits.window_quiet,
            "--tail-poll-ms" => &mut waits.tail_poll,
            _ => return Err(format!("unknown argument {arg}")),
        };
        let said = args.next().and_then(|ms| ms.parse().ok()).ok_or_else(|| format!("{arg} takes milliseconds"))?;
        *wait = std::time::Duration::from_millis(said);
    }
    Ok(waits)
}

/// Serve the app over the pipe until it closes.
pub fn serve() {
    let waits = waits(std::env::args().skip(1)).unwrap_or_else(|error| {
        eprintln!("kd-host: {error}");
        std::process::exit(2);
    });
    // The app's home must be the test's: a host on a real one would read and
    // write the person's own deck, journal and stores.
    let Some(home) = std::env::var_os("KEEPDECK_HOME") else {
        eprintln!("kd-host: KEEPDECK_HOME must name the test's own home");
        std::process::exit(2);
    };
    // The app's own door: one copy per home, here as in the app — said on
    // stderr, with no dialog.
    let owned = match crate::single::enter(std::path::Path::new(&home)) {
        crate::single::Admission::This(owned) => owned,
        crate::single::Admission::Refused { holder, way } => {
            let pid = holder.map_or_else(|| "a copy that does not name itself".to_owned(), |holder| format!("pid {}", holder.pid));
            eprintln!("kd-host: the home is held by another copy ({pid}): {way:?}");
            std::process::exit(3);
        }
        crate::single::Admission::Fault(fault) => {
            eprintln!("kd-host: the home cannot be owned: {fault}");
            std::process::exit(4);
        }
    };
    if log::set_logger(&LOG).is_ok() {
        log::set_max_level(log::LevelFilter::Info);
    }
    let window = |_: &tauri::AppHandle<_>| -> Box<dyn WindowDisplay> {
        Box::new(RecordingWindow::new(displayed))
    };
    let outside = crate::Outside { prices: None, waits };
    let app = crate::compose(mock_builder(), |_| Ok(()), owned, window, crate::test_app::screens, crate::test_app::page, outside)
        .channel_interceptor(|_webview, callback, index, message| {
            match body(message) {
                Ok(message) => say(Message { channel: callback.0, index, message: &message }),
                Err(error) => say(json!({ "channel": callback.0, "index": index, "fault": error })),
            }
            true
        })
        .build(crate::test_app::context())
        .expect("the app builds on the test runtime");
    // The app's setup runs once the runtime is ready, inside its loop — so
    // the loop runs on this thread, as in the app, and the pipe beside it.
    let handle = app.handle().clone();
    let (ready, when_ready) = std::sync::mpsc::channel::<()>();
    std::thread::spawn(move || {
        if when_ready.recv().is_err() {
            return;
        }
        // The page's window is the app's own, built by its machine.
        let webview = crate::test_app::main_window(&handle);
        say(json!({ "ready": true }));
        for line in std::io::stdin().lock().lines() {
            let Ok(line) = line else { break };
            let request: Value = match serde_json::from_str(&line) {
                Ok(request) => request,
                Err(e) => {
                    say(json!({ "fault": format!("a request that is not JSON: {e}") }));
                    continue;
                }
            };
            if let Some(name) = request.get("watch").and_then(Value::as_str) {
                let event = name.to_owned();
                handle.listen_any(name, move |heard| {
                    let payload = serde_json::from_str::<&RawValue>(heard.payload()).ok();
                    say(Heard { event: &event, payload });
                });
                continue;
            }
            if let Some(item) = request.get("menu").and_then(Value::as_str) {
                // MockRuntime reports every window unfocused. The harness
                // sends menu choices from the page in its main window.
                crate::menu::route_event(&handle, item, |window| {
                    Ok(window.label() == webview.label())
                });
                continue;
            }
            let id = request["id"].clone();
            let invoke = InvokeRequest {
                cmd: request["cmd"].as_str().unwrap_or_default().to_owned(),
                callback: CallbackFn(0),
                error: CallbackFn(1),
                url: "tauri://localhost".parse().expect("the page's url"),
                body: InvokeBody::Json(request["args"].clone()),
                headers: Default::default(),
                invoke_key: INVOKE_KEY.to_string(),
            };
            webview.as_ref().clone().on_message(
                invoke,
                Box::new(move |_webview, _cmd, response, _callback, _error| match response {
                    InvokeResponse::Ok(answer) => match body(&answer) {
                        Ok(ok) => say(Answered { id: &id, ok: &ok }),
                        Err(error) => say(json!({ "id": id, "error": error })),
                    },
                    InvokeResponse::Err(error) => say(json!({ "id": id, "error": error.0 })),
                }),
            );
        }
        // The pipe closed: the test is over, and what the app started goes
        // with it, as at the app's exit. The process ends itself — the test
        // runtime has no exit to ask for — between two lines: a line another
        // thread is saying holds stdout until it is whole, and none starts
        // after.
        crate::stop_children(&handle);
        let _between_lines = std::io::stdout().lock();
        std::process::exit(0);
    });
    app.run(move |_app, event| {
        if let tauri::RunEvent::Ready = event {
            let _ = ready.send(());
        }
    });
}
