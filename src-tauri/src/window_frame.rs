//! The app's window in the glue: built by code, on the main thread, from the
//! frame its machine keeps (`keepdeck-window`); its changes told to the
//! machine; and the hook that hands the window over once it is built — to
//! the machine, as its `Built`, and to whoever takes it from the
//! [`MainWindow`] slot. It decides nothing: where the window is built is the
//! window's domain's placement of the frame among the screens it is given,
//! and what is kept of the window, and when, is the machine's.

#[cfg(test)]
mod tests;

use std::sync::{Arc, OnceLock};

use keepdeck_window::domain::frame::{Frame, Placement, Point, Rect, Screen, Seen, Size};
use keepdeck_window::domain::port::WindowControl;
use keepdeck_window::infrastructure::WindowFrame;
use tauri::utils::config::WindowConfig;
use tauri::{
    AppHandle, Manager, PhysicalPosition, PhysicalSize, Runtime, Webview, WebviewWindow,
    WebviewWindowBuilder, WindowEvent,
};

/// The label of the app's one window: the one Tauri gives a window
/// tauri.conf.json does not name, and capabilities/default.json grants.
const MAIN: &str = "main";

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

/// The app's window as its machine's [`WindowControl`].
struct TauriWindow<R: Runtime> {
    app: AppHandle<R>,
    screens: Screens<R>,
    slot: MainWindow<R>,
}

impl<R: Runtime> WindowControl for TauriWindow<R> {
    /// The build handed to the main thread, never waited for: it runs there
    /// once the main thread is free — after setup, which is on it now.
    fn build(&self, frame: Frame) {
        let (app, screens, slot) = (
            self.app.clone(),
            Arc::clone(&self.screens),
            self.slot.clone(),
        );
        let asked = self
            .app
            .run_on_main_thread(move || built(&app, frame, &screens(&app), &slot));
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
/// runs. A window not built ends the app: there is no app without it.
fn built<R: Runtime>(app: &AppHandle<R>, frame: Frame, screens: &[Screen], slot: &MainWindow<R>) {
    let Some(window) = build(app, &frame.placement(screens)) else {
        return app.exit(1);
    };
    // Set once: the machine asks for one build, and Tauri builds no
    // second window of one label.
    let _ = slot.0.set(window.clone());
    match seen(&window) {
        Ok(seen) => app.state::<WindowFrame>().built(seen),
        // The window's first change is read for it, and shows it then.
        Err(error) => warn_of(Fault::NotRead, error),
    }
}

/// The app's window, built at `placement` from the entry tauri.conf.json
/// declares for it — or none, the code why in the log.
fn build<R: Runtime>(app: &AppHandle<R>, placement: &Placement) -> Option<WebviewWindow<R>> {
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
    WebviewWindowBuilder::from_config(app, &window_config(entry, placement))
        .and_then(WebviewWindowBuilder::build)
        .map_err(|error| warn_of(Fault::NotBuilt, error))
        .ok()
}

/// The window `entry` declares — its title, its background — at
/// `placement`: where, unless the system picks, its size, and the least it
/// may be made.
fn window_config(entry: &WindowConfig, placement: &Placement) -> WindowConfig {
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
/// and whether it is in full screen.
fn seen<R: Runtime>(window: &WebviewWindow<R>) -> tauri::Result<Seen> {
    let scale = window.scale_factor()?;
    let at = window.outer_position()?.to_logical::<f64>(scale);
    let webview: &Webview<R> = window.as_ref();
    let view = webview.bounds()?.size.to_logical::<f64>(scale);
    Ok(Seen {
        at: Point { x: at.x, y: at.y },
        view: Size {
            width: view.width,
            height: view.height,
        },
        fullscreen: window.is_fullscreen()?,
    })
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
    match seen(&main) {
        Ok(seen) => window.state::<WindowFrame>().changed(seen),
        Err(error) => warn_of(Fault::NotRead, error),
    }
}

/// The window's machine of this run, started in `app`'s setup before
/// anything that needs the window: the slot the hook fills, managed, and
/// the machine, managed, reading the frame kept in the home at once and
/// asking for the window built from it — which the main thread builds once
/// setup is over. `screens` reads the screens connected as it is built. On
/// macOS, each change of the displays connected is told to the machine.
pub fn start<R: Runtime>(
    app: &tauri::App<R>,
    screens: impl Fn(&AppHandle<R>) -> Vec<Screen> + Send + Sync + 'static,
) -> Result<(), Fault> {
    let home = crate::paths::keepdeck_home().ok_or(Fault::NoHome)?;
    let slot = MainWindow::default();
    app.manage(slot.clone());
    let control = Arc::new(TauriWindow {
        app: app.handle().clone(),
        screens: Arc::new(screens),
        slot,
    });
    let machine =
        tauri::async_runtime::block_on(async move { WindowFrame::start_at(&home, control) });
    app.manage(machine);
    #[cfg(target_os = "macos")]
    follow_displays(app.handle().clone());
    Ok(())
}

/// Each change macOS makes to the displays connected — one plugged in or
/// out, a resolution or an arrangement changed — told to the window's
/// machine, managed in `app`, for the app's life, as it happens. Tauri's
/// window events name no display, and a change of scale comes only with
/// another scale: read from them, a display change would be known only at
/// the window's next change, perhaps one made by hand.
#[cfg(target_os = "macos")]
fn follow_displays<R: Runtime>(app: AppHandle<R>) {
    use block2::RcBlock;
    use objc2_app_kit::NSApplicationDidChangeScreenParametersNotification;
    use objc2_foundation::{NSNotification, NSNotificationCenter};
    use std::ptr::NonNull;

    let block = RcBlock::new(move |_: NonNull<NSNotification>| {
        app.state::<WindowFrame>().displays_changed();
    });
    // SAFETY: AppKit's constant, set before any code runs; the block takes
    // the notification as declared, and runs on the thread that posts it —
    // AppKit's main thread.
    let observer = unsafe {
        NSNotificationCenter::defaultCenter().addObserverForName_object_queue_usingBlock(
            Some(NSApplicationDidChangeScreenParametersNotification),
            None,
            None,
            &block,
        )
    };
    // The center holds the block for as long as the observer is not
    // removed, and it never is: the app has its one window for its life.
    std::mem::forget(observer);
}
