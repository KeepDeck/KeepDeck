//! The app's window on macOS: the terminal's display attached below its page,
//! and the window's scroll events handed to the terminals, both for the
//! app's life; every code the display reports logged, and what the page
//! reads routed to it. When the page's web content process dies, its views
//! go and the page is loaded again. It decides nothing.

use std::sync::{Arc, Mutex};

use keepdeck_terminal::domain::display::TerminalDisplay;
use keepdeck_terminal::domain::metrics::TextSize;
use keepdeck_terminal::infrastructure::macos::display::{Display, Fact, Transparency};
use keepdeck_terminal::infrastructure::macos::scroll_source::ScrollSource;
use keepdeck_terminal::infrastructure::terminals::Terminals;
use objc2::rc::Retained;
use objc2::MainThreadMarker;
use objc2_app_kit::{NSView, NSWindow};
use tauri::webview::PlatformWebview;
use tauri::{AppHandle, Manager, Runtime, Webview, WebviewWindow};

use super::window::{WindowDisplay, WindowFacts};
use super::{lock, TerminalCore};

/// The log's target for the display's codes.
const LOG: &str = "terminal-display";

/// Why the window's display, or a part of it, was not attached — beside
/// the display's own `AttachError`.
#[derive(Debug)]
pub(super) enum Unattached {
    /// Not asked on the main thread, where the window's views live.
    NotMain,
    /// The app has no window named `main`.
    NoWindow,
    /// Tauri handed over no webview or no window — or never handed the
    /// webview over at all: it did not take the ask, or its runtime found
    /// no webview for the window and dropped the ask unanswered.
    NoWebview,
    /// The display attached, and AppKit gave no monitor of the window's
    /// scroll events: the terminals' views do not scroll.
    NoScrollSource,
}

/// A code why the display, or a part of it, was not attached — or why the
/// page was not loaded again — in the log.
fn warn(code: impl std::fmt::Debug) {
    log::warn!(target: LOG, "{code:?}");
}

/// The app's window, where its display is attached.
pub struct MacWindow {
    app: AppHandle,
}

impl MacWindow {
    pub fn new(app: AppHandle) -> MacWindow {
        MacWindow { app }
    }
}

/// What the window's display holds, for the app's life: never dropped. A
/// drop could wait without bound for a drawable the system no longer
/// hands out, and the window is the app's only one.
struct Held {
    _display: Display,
    _scroll: Option<ScrollSource>,
}

impl WindowDisplay for MacWindow {
    /// Asked on the main thread, where Tauri hands the webview over inline,
    /// so the display is attached before this returns.
    fn attach(
        &self,
        text: TextSize,
        told: WindowFacts,
        terminals: &Arc<Terminals>,
    ) -> Option<Arc<dyn TerminalDisplay>> {
        if MainThreadMarker::new().is_none() {
            warn(Unattached::NotMain);
            return None;
        }
        let Some(window) = self.app.get_webview_window("main") else {
            warn(Unattached::NoWindow);
            return None;
        };
        let terminals = Arc::clone(terminals);
        match handed_over(&window, move |webview| {
            below(webview, text, told, &terminals)
        }) {
            Ok(port) => port,
            Err(code) => {
                warn(code);
                None
            }
        }
    }
}

/// `with` run on `window`'s webview, which Tauri hands over inline on the
/// main thread, and what it answered — or `NoWebview` when it never ran:
/// Tauri did not take the ask (its error logged), or took it and never
/// handed the webview over.
pub(super) fn handed_over<R: Runtime, T: Send + 'static>(
    window: &WebviewWindow<R>,
    with: impl FnOnce(PlatformWebview) -> T + Send + 'static,
) -> Result<T, Unattached> {
    let answer: Arc<Mutex<Option<T>>> = Arc::default();
    let answered = Arc::clone(&answer);
    let asked = window.with_webview(move |webview| {
        let answer = with(webview);
        *lock(&answered) = Some(answer);
    });
    if let Err(error) = asked {
        warn(error);
        return Err(Unattached::NoWebview);
    }
    let answer = lock(&answer).take();
    answer.ok_or(Unattached::NoWebview)
}

/// The display attached below `webview`, at `text`, telling `told` what it
/// says of itself, with the window's scroll events going to `terminals`:
/// its port, or none — the code why is logged.
fn below(
    webview: PlatformWebview,
    text: TextSize,
    told: WindowFacts,
    terminals: &Arc<Terminals>,
) -> Option<Arc<dyn TerminalDisplay>> {
    let Some(mtm) = MainThreadMarker::new() else {
        warn(Unattached::NotMain);
        return None;
    };
    // SAFETY: wry hands over its live WKWebView and the window it is in, on
    // the main thread; each is retained here, for the display.
    let view = unsafe { Retained::retain(webview.inner().cast::<NSView>()) };
    let ns_window = unsafe { Retained::retain(webview.ns_window().cast::<NSWindow>()) };
    let (Some(view), Some(ns_window)) = (view, ns_window) else {
        warn(Unattached::NoWebview);
        return None;
    };
    let display = match Display::attach(mtm, &view, text, move |fact| route(fact, &told)) {
        Ok(display) => display,
        Err(error) => {
            warn(error);
            return None;
        }
    };
    let terminals = Arc::clone(terminals);
    let scroll = ScrollSource::install(&ns_window, move |input| terminals.scroll(input));
    if scroll.is_none() {
        warn(Unattached::NoScrollSource);
    }
    let port = display.port();
    Box::leak(Box::new(Held {
        _display: display,
        _scroll: scroll,
    }));
    Some(port)
}

/// What the display says, logged, and what the page and the terminals read
/// of it told to `told`: the page shows the display through only when it
/// is on — off for any reason, the page stays opaque, as a page over an
/// opaque webview must — and the display's own facts as they come. What the
/// GPU and the render loop say is the log's alone.
pub(super) fn route(fact: Fact, told: &WindowFacts) {
    log::info!(target: LOG, "{fact:?}");
    match fact {
        Fact::Transparency(transparency) => told.transparency(transparency == Transparency::On),
        Fact::Display(fact) => told.display(fact),
        Fact::Gpu(_) | Fact::RenderStopped => {}
    }
}

/// The page's web content process died: its views go as a new page life's
/// would — no marker is left to hide them in a commit — and the page is
/// loaded again. Nothing else would load it: the webview's navigation
/// delegate answers every such death, so WebKit's own reload never runs.
/// This one has no limit: a page whose web content dies each time it loads
/// is loaded again each time.
pub fn web_content_gone<R: Runtime>(webview: &Webview<R>) {
    if let Some(core) = webview.try_state::<TerminalCore>() {
        core.page_gone();
    }
    if let Err(error) = webview.reload() {
        warn(error);
    }
}
