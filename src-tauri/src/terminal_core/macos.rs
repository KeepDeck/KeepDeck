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
use tauri::{AppHandle, Manager, Runtime, Webview};

use super::window::{WindowDisplay, WindowFacts};
use super::{lock, TerminalCore};

/// The log's target for the display's codes.
const LOG: &str = "terminal-display";

/// Why the window's display, or a part of it, was not attached — beside
/// the display's own `AttachError`, and Tauri's error when it did not
/// hand the webview over.
#[derive(Debug)]
enum Unattached {
    /// Not asked on the main thread, where the window's views live.
    NotMain,
    /// The app has no window named `main`.
    NoWindow,
    /// Tauri handed over no webview or no window.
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
        let port: Arc<Mutex<Option<Arc<dyn TerminalDisplay>>>> = Arc::default();
        let attached = Arc::clone(&port);
        let terminals = Arc::clone(terminals);
        let handed = window.with_webview(move |webview| {
            let Some(mtm) = MainThreadMarker::new() else {
                return warn(Unattached::NotMain);
            };
            // SAFETY: wry hands over its live WKWebView and the window it is
            // in, on the main thread; each is retained here, for the display.
            let view = unsafe { Retained::retain(webview.inner().cast::<NSView>()) };
            let ns_window = unsafe { Retained::retain(webview.ns_window().cast::<NSWindow>()) };
            let (Some(view), Some(ns_window)) = (view, ns_window) else {
                return warn(Unattached::NoWebview);
            };
            let display = Display::attach(mtm, &view, text, move |fact| route(fact, &told));
            let display = match display {
                Ok(display) => display,
                Err(error) => return warn(error),
            };
            let scroll = ScrollSource::install(&ns_window, move |input| terminals.scroll(input));
            if scroll.is_none() {
                warn(Unattached::NoScrollSource);
            }
            *lock(&attached) = Some(display.port());
            Box::leak(Box::new(Held {
                _display: display,
                _scroll: scroll,
            }));
        });
        if let Err(error) = handed {
            warn(error);
        }
        let port = lock(&port).take();
        port
    }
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
/// loaded again, as Tauri does when nobody handles it.
pub fn web_content_gone<R: Runtime>(webview: &Webview<R>) {
    if let Some(core) = webview.try_state::<TerminalCore>() {
        core.page_gone();
    }
    if let Err(error) = webview.reload() {
        warn(error);
    }
}
