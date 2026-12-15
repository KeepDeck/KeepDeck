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
use tauri::{Manager, Runtime, Webview, WebviewWindow, Wry};

use super::window::{WindowDisplay, WindowFacts};
use super::{lock, TerminalCore};
use crate::window_frame::MainWindow;

/// The log's target for the display's codes.
const LOG: &str = "terminal-display";

/// Why the window's display, or a part of it, was not attached — beside
/// the display's own `AttachError`.
#[derive(Debug)]
pub(super) enum Unattached {
    /// Not asked on the main thread, where the window's views live.
    NotMain,
    /// The app's window is not built yet.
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

/// The app's window, where its display is attached: the one the hook
/// built and put in its slot.
pub struct MacWindow {
    window: MainWindow<Wry>,
}

impl MacWindow {
    pub fn new(window: MainWindow<Wry>) -> MacWindow {
        MacWindow { window }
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
    /// so the display is attached before this returns. Tauri holds its lock
    /// of the webview while it hands it over, and every fact told to the
    /// page takes that lock again (the channel evaluates a script in the
    /// webview): so the hand-over only takes the webview's view and window,
    /// and the display is attached once Tauri has let go — never inside it.
    fn attach(
        &self,
        text: TextSize,
        told: WindowFacts,
        terminals: &Arc<Terminals>,
    ) -> Option<Arc<dyn TerminalDisplay>> {
        let Some(mtm) = MainThreadMarker::new() else {
            warn(Unattached::NotMain);
            return None;
        };
        let Some(window) = self.window.get() else {
            warn(Unattached::NoWindow);
            return None;
        };
        match handed_over(window, taken) {
            Ok(Some(taken)) => below(mtm, taken, text, told, terminals),
            Ok(None) => {
                warn(Unattached::NoWebview);
                None
            }
            Err(code) => {
                warn(code);
                None
            }
        }
    }
}

/// The webview's view and the window it is in, retained on the main thread
/// for the display attached there once Tauri has let go of the webview.
struct Taken {
    view: Retained<NSView>,
    window: Retained<NSWindow>,
}

// SAFETY: made and dropped only on the main thread: `attach` asks for it
// there, where Tauri runs the hand-over inline, and reads it right after;
// a hand-over Tauri runs later runs on the main thread too, and drops it
// there with the answer nobody reads.
unsafe impl Send for Taken {}

/// What `webview` hands over for the display: its view and window, both
/// retained — or none when wry gives either as null.
fn taken(webview: PlatformWebview) -> Option<Taken> {
    // SAFETY: wry hands over its live WKWebView and the window it is in, on
    // the main thread; each is retained here, for the display.
    let view = unsafe { Retained::retain(webview.inner().cast::<NSView>()) };
    let window = unsafe { Retained::retain(webview.ns_window().cast::<NSWindow>()) };
    Some(Taken {
        view: view?,
        window: window?,
    })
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

/// The display attached below the webview `taken` holds, at `text`, telling
/// `told` what it says of itself, with the window's scroll events going to
/// `terminals`: its port, or none — the code why is logged.
fn below(
    mtm: MainThreadMarker,
    taken: Taken,
    text: TextSize,
    told: WindowFacts,
    terminals: &Arc<Terminals>,
) -> Option<Arc<dyn TerminalDisplay>> {
    let Taken {
        view,
        window: ns_window,
    } = taken;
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
/// GPU and the render loop say, and what making panes cost the main thread,
/// are the log's alone.
pub(super) fn route(fact: Fact, told: &WindowFacts) {
    log::info!(target: LOG, "{fact:?}");
    match fact {
        Fact::Transparency(transparency) => told.transparency(transparency == Transparency::On),
        Fact::Display(fact) => told.display(fact),
        Fact::Gpu(_) | Fact::RenderStopped | Fact::PanesMade { .. } => {}
    }
}

/// The page's web content process died: its sessions stop and its
/// terminals are freed, their views gone, as at a new page life's claim —
/// no marker is left to hide them in a commit — and the page is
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
