//! The window's machine at work on the runtime, under paused time: started
//! the way the app starts it, on a real `window.json` in a home of its own,
//! against a window that only says what it was asked. The window is built
//! once, in the frame kept; it settles and is saved by the clock; a change
//! after a display change is not kept; full screen is entered once the
//! window is shown. The rules themselves are tested on plain `update` and
//! `work`.
//!
//! Time moves only once the machine has said where it is.

mod support;

use std::sync::Arc;
use std::time::Duration;

use keepdeck_window::domain::frame::{Frame, Point, Seen, Size};
use keepdeck_window::domain::machine::QUIET;
use keepdeck_window::domain::port::{FrameStore, NotSaved, WindowControl};
use keepdeck_window::infrastructure::WindowFrame;
use support::*;
use tokio::time::{sleep, sleep_until, Instant};

const FULL_SCREEN: &str =
    r#"{"v":1,"rect":{"x":10.0,"y":20.0,"width":1000.0,"height":700.0},"fullscreen":true}"#;

#[tokio::test(start_paused = true)]
async fn the_window_is_built_once_in_the_frame_kept_and_at_the_default_from_a_broken_file() {
    let run = Run::start(Some(WINDOWED));
    run.until(building).await;
    assert_eq!(run.window.calls(), [Call::Build(windowed(KEPT))]);
    run.frame.built(seen(KEPT));
    run.until(settled(1)).await;
    sleep(Duration::from_secs(5)).await;
    assert_eq!(
        run.window.calls(),
        [Call::Build(windowed(KEPT))],
        "built once"
    );

    let broken = Run::start(Some("not json"));
    broken.until(building).await;
    assert_eq!(broken.window.calls(), [Call::Build(Frame::default())]);
}

/// A store whose every call panics.
struct Broken;

impl FrameStore for Broken {
    fn load(&self) -> Option<Frame> {
        panic!("the store panicked on its read");
    }

    fn save(&self, _: &Frame) -> Result<(), NotSaved> {
        panic!("the store panicked on its save");
    }
}

#[tokio::test(start_paused = true)]
async fn a_read_that_panicked_builds_the_window_at_the_default() {
    let window = Arc::new(Window::default());
    let frame = WindowFrame::start(
        Arc::clone(&window) as Arc<dyn WindowControl>,
        Arc::new(Broken),
    );
    until(&frame, building).await;
    assert_eq!(window.calls(), [Call::Build(Frame::default())]);
}

#[tokio::test(start_paused = true)]
async fn a_built_window_settles_once_it_has_been_quiet_and_not_before() {
    let run = Run::start(None);
    run.until(building).await;
    let built = Instant::now();
    run.frame.built(seen(KEPT));
    run.until(moving).await;
    sleep(QUIET - MS).await;
    assert!(!run.now().phase().settled, "not settled at 499 ms");
    let state = run.until(settled(1)).await;
    assert_eq!(built.elapsed(), QUIET, "settled at 500 ms");
    assert!(state.phase().settled);
    assert_eq!(state.phase().n, 1);
}

#[tokio::test(start_paused = true)]
async fn changes_every_300_ms_keep_the_window_moving_and_the_last_frame_is_kept() {
    let run = Run::start(None);
    run.until(building).await;
    run.frame.built(seen(KEPT));
    run.until(moving).await;
    let mut last = KEPT;
    for x in [100.0, 200.0, 300.0] {
        sleep(Duration::from_millis(300)).await;
        assert!(moving(&run.now()), "still moving at x = {x}");
        assert_eq!(run.now().n, 0);
        last = moved(x);
        run.frame.changed(seen(last));
        run.until(|state| state.seen == Some(seen(last))).await;
    }
    let changed = Instant::now();
    run.until(settled(1)).await;
    assert_eq!(
        changed.elapsed(),
        QUIET,
        "settled 500 ms after the last change"
    );
    assert_eq!(run.kept().await, Some(windowed(last)));
}

/// What the window does within the first 2 s after a display change is the
/// system's, by hand too: not kept, even once it settles after them. The
/// first change after them is kept.
#[tokio::test(start_paused = true)]
async fn a_change_within_2_s_of_a_display_change_is_not_kept_and_the_next_one_is() {
    let run = Run::start(Some(WINDOWED));
    run.until(building).await;
    run.frame.built(seen(KEPT));
    run.until(settled(1)).await;

    let displays = Instant::now();
    run.frame.displays_changed();
    run.frame.changed(seen(moved(1600.0)));
    run.until(|state| state.grace.is_some() && moving(state))
        .await;
    run.until(settled(2)).await;
    assert_eq!(
        run.kept().await,
        Some(windowed(KEPT)),
        "the system's change is not kept"
    );

    sleep_until(displays + Duration::from_millis(1900)).await;
    run.frame.changed(seen(moved(800.0)));
    run.until(moving).await;
    run.until(settled(3)).await;
    assert_eq!(displays.elapsed(), Duration::from_millis(2400));
    assert_eq!(
        run.kept().await,
        Some(windowed(KEPT)),
        "a change at 1.9 s is not kept, though it settles at 2.4 s"
    );

    sleep_until(displays + Duration::from_millis(2500)).await;
    let by_hand = moved(400.0);
    run.frame.changed(seen(by_hand));
    run.until(moving).await;
    run.until(settled(4)).await;
    assert_eq!(displays.elapsed(), Duration::from_secs(3));
    assert_eq!(
        run.kept().await,
        Some(windowed(by_hand)),
        "the change at 2.5 s is kept at 3 s"
    );
}

#[tokio::test(start_paused = true)]
async fn a_window_kept_in_full_screen_is_built_in_its_frame_and_turned_to_full_screen_once() {
    let run = Run::start(Some(FULL_SCREEN));
    run.until(building).await;
    let kept = Frame {
        rect: Some(KEPT),
        fullscreen: true,
    };
    assert_eq!(
        run.window.calls(),
        [Call::Build(kept)],
        "built in the windowed frame"
    );
    run.frame.built(seen(KEPT));
    run.until(moving).await;
    assert_eq!(
        run.window.calls(),
        [Call::Build(kept), Call::EnterFullscreen]
    );
    let full = Seen {
        at: Point { x: 0.0, y: 0.0 },
        view: Size {
            width: 1512.0,
            height: 982.0,
        },
        fullscreen: true,
    };
    run.frame.changed(full);
    run.until(settled(1)).await;
    sleep(Duration::from_secs(5)).await;
    assert_eq!(
        run.window.calls(),
        [Call::Build(kept), Call::EnterFullscreen],
        "full screen entered once"
    );
}

/// Full screen is asked of the window once it is shown, and the window
/// tells of it only as it changes: with no reading in full screen within
/// the quiet, the file still keeps the flag.
#[tokio::test(start_paused = true)]
async fn a_window_kept_in_full_screen_keeps_the_flag_before_it_reads_in_full_screen() {
    let run = Run::start(Some(FULL_SCREEN));
    run.until(building).await;
    run.frame.built(seen(KEPT));
    run.until(settled(1)).await;
    assert_eq!(
        run.window.calls(),
        [
            Call::Build(Frame {
                rect: Some(KEPT),
                fullscreen: true
            }),
            Call::EnterFullscreen
        ]
    );
    assert_eq!(
        run.kept().await,
        Some(Frame {
            rect: Some(KEPT),
            fullscreen: true
        }),
        "the flag is kept"
    );
}
