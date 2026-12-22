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
/// machine. Asked once the app's setup has run: off the main thread, where
/// the hook runs, or on it once the hook has.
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

/// What `read` makes of the app `build` builds on a home of its own, once
/// its setup has run and its window came — as the page meets it. The app
/// runs on a thread of its own, its main thread, where `build` and `read`
/// run too; a test's home (`paths::keepdeck_home`) is that thread's.
/// Answered as soon as `read` is done: the test runtime's loop sleeps a
/// second after each message it takes, and its end is waited for by nobody.
/// So what the main thread is asked after the window was built is not seen
/// here — a test of that runs the loop to its end
/// ([`run_with_main_window`]) — and an app still up as the test process
/// ends leaves its temporary folders behind.
#[cfg(test)]
pub fn meet<T: Send + 'static>(
    build: impl FnOnce(&std::path::Path) -> tauri::App<MockRuntime> + Send + 'static,
    read: impl FnOnce(&AppHandle<MockRuntime>, &WebviewWindow<MockRuntime>) -> T + Send + 'static,
) -> T {
    let (tell, told) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let home = tempfile::tempdir().expect("a home for the app");
        let app = build(home.path());
        run_with_main_window(
            app,
            move |app, window| {
                let _ = tell.send(read(app, window));
            },
            |_, _| (),
        );
    });
    told.recv().expect("the app came and was read: its thread says why not")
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
    let mut with = Some(with);
    let started = std::time::Instant::now();
    app.run(move |app, event| {
        if matches!(event, tauri::RunEvent::Ready) {
            asked_for(app);
        }
        if matches!(event, tauri::RunEvent::MainEventsCleared) && with.is_some() {
            // Once the hook, on this thread, has filled the slot, the
            // machine has only to say so: waited for here, not a pass of
            // the loop later. A machine told with the slot unfilled is
            // `main_window`'s to refuse.
            let slotted = app.state::<MainWindow<MockRuntime>>().get().is_some();
            let states = app.state::<WindowFrame>().state();
            let told = states.borrow().value.phase().view.is_some();
            if slotted || told {
                let main = main_window(app);
                if let Some(with) = with.take() {
                    with(app, &main);
                }
                main.destroy().expect("the window goes");
            } else {
                assert!(started.elapsed() < PATIENCE, "the machine's window never came");
            }
        }
        on_event(app, event);
    });
}

/// Waits until the window's machine has read the frame kept and asks for
/// its window, so that the loop's first pass most often finds the build
/// queued: missed by that pass, it waits out the loop's second.
#[cfg(test)]
fn asked_for(app: &AppHandle<MockRuntime>) {
    use keepdeck_window::domain::machine::Phase;
    let mut states = app.state::<WindowFrame>().state();
    let _ = tauri::async_runtime::block_on(async move {
        let read = states.wait_for(|at| at.value.phase != Phase::Loading);
        tokio::time::timeout(PATIENCE, read).await.map(|_| ())
    });
}
