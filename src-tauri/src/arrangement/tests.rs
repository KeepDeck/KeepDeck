//! The arrangement in the glue, on the app as `compose` builds it on Tauri's
//! test runtime: the machine its setup starts judges in the window's least
//! frame. The rules themselves are the crate's tests'.

use std::sync::{Arc, Mutex};

use keepdeck_arrangement::domain::chrome::Reference;
use keepdeck_arrangement::infrastructure::Arrangement;
use keepdeck_window::domain::frame::MIN_FRAME;
use tauri::test::MockRuntime;
use tauri::{AppHandle, Manager};

use crate::test_app;

/// What `read` makes of the app as `compose` builds it, once its setup has
/// run and its window came — as the page meets it.
fn in_the_app<T: Send + 'static>(read: impl FnOnce(&AppHandle<MockRuntime>) -> T + 'static) -> T {
    let home = tempfile::tempdir().unwrap();
    let app = crate::tests::mock_app(home.path(), test_app::screens);
    let met = Arc::new(Mutex::new(None));
    let meeting = Arc::clone(&met);
    test_app::run_with_main_window(
        app,
        move |app, _| *meeting.lock().unwrap() = Some(read(app)),
        |_, _| (),
    );
    let read = met.lock().unwrap().take();
    read.expect("the app came")
}

#[test]
fn the_machine_the_app_starts_judges_in_the_window_s_least_frame() {
    let reference = in_the_app(|app| app.state::<Arrangement>().state().borrow().value.reference);
    assert_eq!(
        reference,
        Reference {
            width: MIN_FRAME.width,
            height: MIN_FRAME.height,
        },
        "the window's own least frame, handed over as it is"
    );
}
