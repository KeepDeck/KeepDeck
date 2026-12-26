//! The app's window in the glue: built by code, on the main thread, from the
//! frame its machine keeps (`keepdeck-window`); its changes told to the
//! machine; the hook that hands the window over once it is built — to the
//! machine, as its `Built`, and to whoever takes it from the [`MainWindow`]
//! slot; the link that freezes the terminals' sizes while the window is not
//! settled; and the door the page hears the window's phase through. It
//! decides nothing: where the window is built is the window's domain's
//! placement of the frame among the screens it is given, what is kept of the
//! window, and when, and whether it is settled, are the machine's, and what
//! a frozen size means is the terminal feature's.

#[cfg(test)]
mod tests;

use std::sync::{Arc, OnceLock};
use std::time::Duration;

use keepdeck_terminal::domain::terminal::FreezeBy;
use keepdeck_window::domain::frame::{Frame, Point, Rect, Screen, Seen, Size};
use keepdeck_window::domain::phase::WindowPhase;
use keepdeck_window::domain::port::WindowControl;
use keepdeck_window::infrastructure::WindowFrame;
use tauri::ipc::Channel;
use tauri::utils::config::WindowConfig;
use tauri::{
    AppHandle, Manager, PhysicalPosition, PhysicalSize, Runtime, State, Webview, WebviewWindow,
    WebviewWindowBuilder, WindowEvent,
};

use crate::terminal_core::TerminalCore;

/// The label of the main window: the one Tauri gives a window
/// tauri.conf.json does not name, and capabilities/default.json grants.
pub(crate) const MAIN: &str = "main";

/// Where the log says why the window, or a reading, did not come.
const LOG: &str = "window-frame";

/// Why the window, or a reading, did not come.
#[derive(Debug)]
pub enum Fault {
    /// No KeepDeck home to keep the frame in: the machine is not started.
    NoHome,
    /// tauri.conf.json declares no window `main` to build.
    NoEntry,
    /// Tauri did not take the build to the main thread: its loop is gone.
    NotAsked,
    /// Tauri did not build the window.
    NotBuilt,
    /// Tauri did not read the window, or the screens.
    NotRead,
    /// Full screen was asked of a window not built.
    NoWindow,
    /// Tauri did not turn the window to full screen.
    NotFullscreen,
}

impl std::fmt::Display for Fault {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for Fault {}

/// `fault` in the log.
fn warn(fault: Fault) {
    log::warn!(target: LOG, "{fault:?}");
}

/// `fault` in the log, with Tauri's `error` that came to it.
fn warn_of(fault: Fault, error: tauri::Error) {
    log::warn!(target: LOG, "{fault:?}: {error:?}");
}

/// The app's window once the hook has built it; empty before. Managed:
/// whoever needs the window takes it from here. Every clone is the same
/// slot.
pub struct MainWindow<R: Runtime>(Arc<OnceLock<WebviewWindow<R>>>);

impl<R: Runtime> MainWindow<R> {
    pub fn get(&self) -> Option<&WebviewWindow<R>> {
        self.0.get()
    }
}

impl<R: Runtime> Clone for MainWindow<R> {
    fn clone(&self) -> Self {
        MainWindow(Arc::clone(&self.0))
    }
}

impl<R: Runtime> Default for MainWindow<R> {
    fn default() -> Self {
        MainWindow(Arc::default())
    }
}

/// How the screens connected are read, on the main thread, as the window
/// is built.
type Screens<R> = Arc<dyn Fn(&AppHandle<R>) -> Vec<Screen> + Send + Sync>;

/// How the part of the window's web view its page is laid out in is
/// measured, in points, on the main thread, from the window and the size of
/// its view — each time the window is read.
type Page<R> = Arc<dyn Fn(&WebviewWindow<R>, Size) -> tauri::Result<Size> + Send + Sync>;

/// The page's measure, managed: the window's events read the window with
/// it, as its build does.
struct PageMeasure<R: Runtime>(Page<R>);

/// The app's window as its machine's [`WindowControl`].
struct TauriWindow<R: Runtime> {
    app: AppHandle<R>,
    screens: Screens<R>,
    page: Page<R>,
    slot: MainWindow<R>,
}

impl<R: Runtime> WindowControl for TauriWindow<R> {
    /// The build handed to the main thread, never waited for: it runs there
    /// once the main thread is free — after setup, which is on it now.
    fn build(&self, frame: Frame) {
        let (app, screens, page, slot) = (
            self.app.clone(),
            Arc::clone(&self.screens),
            Arc::clone(&self.page),
            self.slot.clone(),
        );
        let asked = self
            .app
            .run_on_main_thread(move || built(&app, frame, &screens(&app), &slot, &page));
        if let Err(error) = asked {
            warn_of(Fault::NotAsked, error);
        }
    }

    fn enter_fullscreen(&self) {
        let Some(window) = self.slot.get() else {
            return warn(Fault::NoWindow);
        };
        if let Err(error) = window.set_fullscreen(true) {
            warn_of(Fault::NotFullscreen, error);
        }
    }
}

/// The hook "the main window is built", on the main thread: the window
/// built from `frame` where its placement among `screens` puts it, and
/// shown; put in `slot`; then told to the machine, as first read, as its
/// `Built` — the machine is managed in setup, which is over before this
/// runs; its page measured by `page`. A window not built ends the app:
/// there is no app without it.
///
/// Done again, it builds no second window — Tauri builds none of one label
/// — but tells the machine of the one in `slot` again, which the machine
/// takes only once.
fn built<R: Runtime>(
    app: &AppHandle<R>,
    frame: Frame,
    screens: &[Screen],
    slot: &MainWindow<R>,
    page: &Page<R>,
) {
    let window = match slot.get() {
        Some(window) => window.clone(),
        None => {
            let Some(window) = build(app, &frame, screens) else {
                return app.exit(1);
            };
            let _ = slot.0.set(window.clone());
            window
        }
    };
    match seen(&window, page) {
        Ok(seen) => app.state::<WindowFrame>().built(seen),
        // The window's first change is read for it, and shows it then.
        Err(error) => warn_of(Fault::NotRead, error),
    }
}

/// The app's window, built from `frame` among `screens` from the entry
/// tauri.conf.json declares for it — or none, the code why in the log.
fn build<R: Runtime>(
    app: &AppHandle<R>,
    frame: &Frame,
    screens: &[Screen],
) -> Option<WebviewWindow<R>> {
    let Some(entry) = app
        .config()
        .app
        .windows
        .iter()
        .find(|entry| entry.label == MAIN)
    else {
        warn(Fault::NoEntry);
        return None;
    };
    let builder = WebviewWindowBuilder::from_config(app, &window_config(entry, frame, screens));
    #[cfg(target_os = "macos")]
    let builder = builder.map(|builder| {
        let app = app.clone();
        builder.on_new_window(move |url, features| crate::dock_window::open(&app, url, features))
    });
    builder
        .and_then(WebviewWindowBuilder::build)
        .map_err(|error| warn_of(Fault::NotBuilt, error))
        .ok()
}

/// The window `entry` declares — its title, its background — where the
/// window's domain places `frame` among `screens`: where, unless the system
/// picks, its size, and the least it may be made.
fn window_config(entry: &WindowConfig, frame: &Frame, screens: &[Screen]) -> WindowConfig {
    let placement = frame.placement(screens);
    WindowConfig {
        x: placement.at.map(|at| at.x),
        y: placement.at.map(|at| at.y),
        width: placement.size.width,
        height: placement.size.height,
        min_width: Some(placement.min.width),
        min_height: Some(placement.min.height),
        ..entry.clone()
    }
}

/// The window as the machine reads it, in points: where its outer frame
/// stands, the size of its web view — WKWebView's own frame, `bounds()` —
/// the part of it the page is laid out in, as `page` measures it, and
/// whether it is in full screen.
fn seen<R: Runtime>(window: &WebviewWindow<R>, page: &Page<R>) -> tauri::Result<Seen> {
    let scale = window.scale_factor()?;
    let at = window.outer_position()?.to_logical::<f64>(scale);
    let webview: &Webview<R> = window.as_ref();
    let view = webview.bounds()?.size.to_logical::<f64>(scale);
    let view = Size {
        width: view.width,
        height: view.height,
    };
    Ok(Seen {
        at: Point { x: at.x, y: at.y },
        view,
        page: page(window, view)?,
        fullscreen: window.is_fullscreen()?,
    })
}

/// The part of the app's window's web view its page is laid out in, in
/// points — the windowed app's measure of the page. The window's content is
/// full size: the web view runs under the title bar, and the page's
/// viewport leaves the bar out — the window's content layout rect, as
/// AppKit says it, which is the whole view in full screen.
#[cfg(target_os = "macos")]
pub fn page_of(window: &WebviewWindow<tauri::Wry>, _view: Size) -> tauri::Result<Size> {
    let ns_window = window.ns_window()?.cast::<objc2_app_kit::NSWindow>();
    // SAFETY: Tauri hands over the live NSWindow of the window it holds. It
    // is read on the main thread — the build's hook and the window's events,
    // where every reading of the window is made — and not kept.
    let layout = unsafe { (*ns_window).contentLayoutRect() };
    Ok(Size {
        width: layout.size.width,
        height: layout.size.height,
    })
}

/// Elsewhere the page is laid out in the whole web view.
#[cfg(not(target_os = "macos"))]
pub fn page_of(_window: &WebviewWindow<tauri::Wry>, view: Size) -> tauri::Result<Size> {
    Ok(view)
}

/// The screens connected, as Tauri's monitors give them, in points; the
/// main one the system's primary. None when Tauri cannot say.
pub fn screens<R: Runtime>(app: &AppHandle<R>) -> Vec<Screen> {
    let monitors = match app.available_monitors() {
        Ok(monitors) => monitors,
        Err(error) => {
            warn_of(Fault::NotRead, error);
            return Vec::new();
        }
    };
    let primary = app.primary_monitor().unwrap_or_else(|error| {
        warn_of(Fault::NotRead, error);
        None
    });
    monitors
        .iter()
        .map(|monitor| {
            let main = primary.as_ref().is_some_and(|primary| {
                primary.position() == monitor.position() && primary.size() == monitor.size()
            });
            screen(
                *monitor.position(),
                *monitor.size(),
                monitor.scale_factor(),
                main,
            )
        })
        .collect()
}

/// A monitor as a screen, in points: Tauri gives its frame in pixels, at
/// the monitor's own scale.
fn screen(
    position: PhysicalPosition<i32>,
    size: PhysicalSize<u32>,
    scale: f64,
    main: bool,
) -> Screen {
    let at = position.to_logical::<f64>(scale);
    let size = size.to_logical::<f64>(scale);
    Screen {
        frame: Rect {
            x: at.x,
            y: at.y,
            width: size.width,
            height: size.height,
        },
        main,
    }
}

/// The window's events, every window's: each change of the app's window's
/// size, place or scale is read anew and told to the machine. Before the
/// hook has put the window in its slot there is nothing to read: `Built`
/// carries the first reading.
pub fn on_window_event<R: Runtime>(window: &tauri::Window<R>, event: &WindowEvent) {
    let changed = matches!(
        event,
        WindowEvent::Resized(_) | WindowEvent::Moved(_) | WindowEvent::ScaleFactorChanged { .. }
    );
    if !changed || window.label() != MAIN {
        return;
    }
    let Some(main) = window.state::<MainWindow<R>>().get().cloned() else {
        return;
    };
    match seen(&main, &window.state::<PageMeasure<R>>().0) {
        Ok(seen) => window.state::<WindowFrame>().changed(seen),
        Err(error) => warn_of(Fault::NotRead, error),
    }
}

/// The window's machine of this run, started in `app`'s setup before
/// anything that needs the window: the slot the hook fills, managed, and
/// the machine, managed, reading the frame kept in the home at once and
/// asking for the window built from it — which the main thread builds once
/// setup is over. `screens` reads the screens connected as it is built,
/// and `page` measures its page each time the window is read. It is settled
/// after `quiet` unchanged. Each change
/// of the displays connected the window's frame hears itself.
pub fn start<R: Runtime>(
    app: &tauri::App<R>,
    screens: impl Fn(&AppHandle<R>) -> Vec<Screen> + Send + Sync + 'static,
    page: impl Fn(&WebviewWindow<R>, Size) -> tauri::Result<Size> + Send + Sync + 'static,
    quiet: Duration,
) -> Result<(), Fault> {
    let home = crate::paths::keepdeck_home().ok_or(Fault::NoHome)?;
    let slot = MainWindow::default();
    app.manage(slot.clone());
    let page: Page<R> = Arc::new(page);
    app.manage(PageMeasure(Arc::clone(&page)));
    let control = Arc::new(TauriWindow {
        app: app.handle().clone(),
        screens: Arc::new(screens),
        page,
        slot,
    });
    let machine =
        tauri::async_runtime::block_on(async move { WindowFrame::start_at(&home, control, quiet) });
    app.manage(machine);
    Ok(())
}

/// The window's machine linked to the terminals: whether the window is
/// settled, as its machine publishes it, told to `core` before this returns
/// and at each change — while it is not, [`FreezeBy::Window`] freezes every
/// terminal's size. Ends with the machine.
pub fn freeze_terminals(frame: &WindowFrame, core: TerminalCore) {
    let mut states = frame.state();
    // Read and let go at once: the machine publishes under it.
    let mut told = states.borrow_and_update().value.phase().settled;
    core.freeze(FreezeBy::Window, !told);
    tauri::async_runtime::spawn(async move {
        while states.changed().await.is_ok() {
            let settled = states.borrow_and_update().value.phase().settled;
            if settled != told {
                core.freeze(FreezeBy::Window, !settled);
                told = settled;
            }
        }
    });
}

/// The page's channel for the window's phase: told it as it stands, then
/// each change of it — a change of the machine's that leaves the phase as it
/// was is not told again. A page gone is no failure: the telling stops, and
/// the next page subscribes anew.
#[tauri::command]
pub fn window_subscribe(frame: State<'_, WindowFrame>, on_phase: Channel<WindowPhase>) {
    let mut states = frame.state();
    tauri::async_runtime::spawn(async move {
        let mut told = None;
        loop {
            // Read and let go at once: the machine publishes under it.
            let phase = states.borrow_and_update().value.phase();
            if told != Some(phase) {
                if on_phase.send(phase).is_err() {
                    return;
                }
                told = Some(phase);
            }
            if states.changed().await.is_err() {
                return;
            }
        }
    });
}
