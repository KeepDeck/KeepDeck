//! The app on Tauri's test runtime, as the host harness and the tests build
//! it — never part of a release. Its context declares the window
//! tauri.conf.json declares, so the window is built as in the app: by its
//! machine, through the hook. Its screens are none known — the test runtime
//! has no monitors — so the window is built as kept. Its window is the one
//! the machine built, taken once the machine says it is built.

use std::time::Duration;

use keepdeck_window::domain::frame::{Screen, Size};
use keepdeck_window::infrastructure::WindowFrame;
use tauri::test::{mock_context, noop_assets, MockRuntime};
use tauri::{AppHandle, Manager, Runtime, WebviewWindow};

use crate::window_frame::MainWindow;

/// How long the window may take to come before a wait for it fails rather
/// than hang.
const PATIENCE: Duration = Duration::from_secs(30);

/// The test runtime's context, with the windows tauri.conf.json declares —
/// read from the file itself: the test runtime's own context declares none.
pub fn context() -> tauri::Context<MockRuntime> {
    let mut context = mock_context(noop_assets());
    let conf: serde_json::Value =
        serde_json::from_str(include_str!("../tauri.conf.json")).expect("tauri.conf.json is JSON");
    context.config_mut().app.windows = serde_json::from_value(conf["app"]["windows"].clone())
        .expect("its windows, as Tauri reads them");
    context
}

/// The screens connected, on the test runtime: none known.
pub fn screens<R: Runtime>(_: &AppHandle<R>) -> Vec<Screen> {
    Vec::new()
}

/// The page, on the test runtime: laid out in the whole web view — its
/// window has no title bar to leave out, nor an NSWindow to say one.
pub fn page<R: Runtime>(_: &WebviewWindow<R>, view: Size) -> tauri::Result<Size> {
    Ok(view)
}

/// The window the app's machine built, once the machine says so — its
/// phase has a view — from the slot the hook filled before it told the
/// machine. Asked off the main thread, where the hook runs, once the app's
/// setup has run.
pub fn main_window<R: Runtime>(app: &AppHandle<R>) -> WebviewWindow<R> {
    let mut states = app.state::<WindowFrame>().state();
    let told = tauri::async_runtime::block_on(async move {
        let built = states.wait_for(|at| at.value.phase().view.is_some());
        tokio::time::timeout(PATIENCE, built)
            .await
            .map(|told| told.map(|_| ()))
    });
    assert!(
        matches!(told, Ok(Ok(()))),
        "the window's machine never said its window is built"
    );
    app.state::<MainWindow<R>>()
        .get()
        .cloned()
        .expect("the window is in its slot before the machine is told")
}

/// `app` run on the test runtime until `with` has had the window its
/// machine built, `on_event` hearing every event as the app's run handler
/// does; then the window goes, and with the test runtime's last window, the
/// run. A window that never comes fails the run rather than hang it.
#[cfg(test)]
pub fn run_with_main_window(
    app: tauri::App<MockRuntime>,
    with: impl FnOnce(&AppHandle<MockRuntime>, &WebviewWindow<MockRuntime>) + 'static,
    mut on_event: impl FnMut(&AppHandle<MockRuntime>, tauri::RunEvent) + 'static,
) {
    use std::sync::mpsc::{channel, TryRecvError};
    let (came, window) = channel();
    let mut came = Some(came);
    let mut with = Some(with);
    app.run(move |app, event| {
        match event {
            tauri::RunEvent::Ready => {
                if let Some(came) = came.take() {
                    let app = app.clone();
                    std::thread::spawn(move || {
                        let _ = came.send(main_window(&app));
                    });
                }
            }
            tauri::RunEvent::MainEventsCleared if with.is_some() => match window.try_recv() {
                Ok(main) => {
                    if let Some(with) = with.take() {
                        with(app, &main);
                    }
                    main.destroy().expect("the window goes");
                }
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => panic!("the machine's window never came"),
            },
            _ => {}
        }
        on_event(app, event);
    });
}
