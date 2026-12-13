//! The arrangement in the glue, on the app as `compose` builds it on Tauri's
//! test runtime: the machine its setup starts judges in the window's least
//! frame, and the chrome the page feeds through the feed door is what the
//! frame door lays frames with. The rules themselves are the crate's tests'.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use keepdeck_arrangement::domain::chrome::{Chrome, Padding, Reference};
use keepdeck_arrangement::domain::frame::{frame, FrameAsk, FrameRefusal, StageView};
use keepdeck_arrangement::domain::machine::Feed;
use keepdeck_arrangement::infrastructure::Arrangement;
use keepdeck_lifecycle_api::{PaneId, TeamId};
use keepdeck_window::domain::frame::MIN_FRAME;
use tauri::test::MockRuntime;
use tauri::{AppHandle, Manager};

use super::{arrangement_feed, arrangement_frame};
use crate::test_app;

/// How long the machine may take to say it took a message before the wait
/// for it fails rather than hang.
const PATIENCE: Duration = Duration::from_secs(10);

/// The page's chrome, as its cascade holds it.
const CHROME: Chrome = Chrome {
    gap: 6.0,
    padding: Padding {
        top: 0.0,
        right: 6.0,
        bottom: 6.0,
        left: 6.0,
    },
    header: 28.0,
    border: 1.0,
    tray_row: 30.0,
    dock: 341.0,
};

/// A team of two, both shown.
fn ask() -> FrameAsk {
    FrameAsk {
        team: TeamId("team-1".into()),
        members: vec![PaneId(1), PaneId(2)],
        view: StageView {
            hidden: Vec::new(),
            maximized: None,
        },
    }
}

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

#[test]
fn the_chrome_fed_through_the_door_is_what_the_frame_door_lays_with() {
    let (unfed, took, fed) = in_the_app(|app| {
        let unfed = arrangement_frame(app.state(), vec![ask()]);
        let n = arrangement_feed(app.state(), Feed::Chrome { chrome: CHROME });
        let mut states = app.state::<Arrangement>().state();
        let took = tauri::async_runtime::block_on(async move {
            let took = states.wait_for(|at| at.value.seen >= n);
            tokio::time::timeout(PATIENCE, took)
                .await
                .is_ok_and(|took| took.is_ok())
        });
        (unfed, took, arrangement_frame(app.state(), vec![ask()]))
    });

    assert_eq!(unfed, Err(FrameRefusal::NoChrome), "nothing fed yet");
    assert!(took, "the machine never said it took the page's chrome");
    let fed = fed.expect("a frame, the chrome in");
    assert_eq!(
        fed.frames,
        [frame(&CHROME, &ask())],
        "laid with the chrome fed"
    );
}
