//! The window's machine at work on the runtime, under paused time: started
//! the way the app starts it, on a real `window.json` in a home of its own,
//! against a window that only says what it was asked. The window is built
//! once, in the frame kept; it settles and is saved by the clock; full
//! screen is entered once the window is shown. What a display change does
//! is in `displays.rs`. The rules themselves are tested on plain `update`
//! and `work`.
//!
//! Time moves only once the machine has said where it is.

mod support;

use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;

use keepdeck_window::domain::frame::{Frame, Point, Seen, Size};
use keepdeck_window::domain::machine::{State, QUIET};
use keepdeck_window::domain::port::{FrameStore, NotSaved, WindowControl};
use keepdeck_window::infrastructure::WindowFrame;
use support::*;
use tokio::time::{sleep, Instant};

impl Window {
    /// What the window was asked, in order.
    fn calls(&self) -> Vec<Call> {
        self.calls.lock().unwrap().clone()
    }
}

impl Run {
    /// The machine's state as it stands.
    fn now(&self) -> State {
        self.frame.state().borrow().value.clone()
    }
}

const FULL_SCREEN: &str =
    r#"{"v":1,"rect":{"x":10.0,"y":20.0,"width":1000.0,"height":700.0},"fullscreen":true}"#;

#[tokio::test(start_paused = true)]
async fn the_window_is_built_once_in_the_frame_kept_and_at_the_default_from_a_broken_file() {
    let (run, window) = Run::start(Some(WINDOWED));
    run.until(building).await;
    assert_eq!(window.calls(), [Call::Build(windowed(KEPT))]);
    run.frame.built(seen(KEPT));
    run.until(settled(1)).await;
    sleep(Duration::from_secs(5)).await;
    assert_eq!(window.calls(), [Call::Build(windowed(KEPT))], "built once");

    let (broken, broken_window) = Run::start(Some("not json"));
    broken.until(building).await;
    assert_eq!(broken_window.calls(), [Call::Build(Frame::default())]);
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
        QUIET,
    );
    until(&frame, building).await;
    assert_eq!(window.calls(), [Call::Build(Frame::default())]);
}

/// A store whose read says it was asked, then answers — the frame kept —
/// only once it is let go, or its gate is gone.
struct Hung {
    asked: tokio::sync::mpsc::UnboundedSender<()>,
    gate: Mutex<mpsc::Receiver<()>>,
}

impl FrameStore for Hung {
    fn load(&self) -> Option<Frame> {
        let _ = self.asked.send(());
        let _ = self.gate.lock().unwrap().recv();
        Some(windowed(KEPT))
    }

    fn save(&self, _: &Frame) -> Result<(), NotSaved> {
        Ok(())
    }
}

#[tokio::test(start_paused = true)]
async fn a_read_with_no_answer_builds_the_window_at_the_default_once_its_limit_passed() {
    let (answer, gate) = mpsc::channel();
    let (asked, mut read) = tokio::sync::mpsc::unbounded_channel();
    let window = Arc::new(Window::default());
    let frame = WindowFrame::start(
        Arc::clone(&window) as Arc<dyn WindowControl>,
        Arc::new(Hung {
            asked,
            gate: Mutex::new(gate),
        }),
        QUIET,
    );
    read.recv().await.expect("the frame is read");
    // Paused time does not move by itself while the read blocks: moved here,
    // by the clock and not by the limit, so the limit itself is held: 5 s.
    tokio::time::advance(Duration::from_millis(4999)).await;
    for _ in 0..8 {
        tokio::task::yield_now().await;
    }
    assert!(
        window.calls().is_empty(),
        "within the limit, the read is waited for"
    );
    tokio::time::advance(Duration::from_millis(1)).await;
    for _ in 0..8 {
        tokio::task::yield_now().await;
    }
    assert!(
        building(&frame.state().borrow().value),
        "built once the limit passed"
    );
    assert_eq!(window.calls(), [Call::Build(Frame::default())]);
    // The read answers late: the window stays as it was built.
    answer.send(()).unwrap();
    sleep(QUIET).await;
    assert!(
        building(&frame.state().borrow().value),
        "still the window built"
    );
    assert_eq!(window.calls(), [Call::Build(Frame::default())]);
}

#[tokio::test(start_paused = true)]
async fn a_built_window_settles_once_it_has_been_quiet_and_not_before() {
    let (run, _window) = Run::start(None);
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
    let (run, _window) = Run::start(None);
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

#[tokio::test(start_paused = true)]
async fn a_window_kept_in_full_screen_is_built_in_its_frame_and_turned_to_full_screen_once() {
    let (run, window) = Run::start(Some(FULL_SCREEN));
    run.until(building).await;
    let kept = Frame {
        rect: Some(KEPT),
        fullscreen: true,
    };
    assert_eq!(
        window.calls(),
        [Call::Build(kept)],
        "built in the windowed frame"
    );
    run.frame.built(seen(KEPT));
    run.until(moving).await;
    assert_eq!(window.calls(), [Call::Build(kept), Call::EnterFullscreen]);
    let full = Seen {
        at: Point { x: 0.0, y: 0.0 },
        view: Size {
            width: 1512.0,
            height: 982.0,
        },
        page: Size {
            width: 1512.0,
            height: 982.0,
        },
        fullscreen: true,
    };
    run.frame.changed(full);
    run.until(settled(1)).await;
    sleep(Duration::from_secs(5)).await;
    assert_eq!(
        window.calls(),
        [Call::Build(kept), Call::EnterFullscreen],
        "full screen entered once"
    );
}

/// Full screen is asked of the window once it is shown, and the window
/// tells of it only as it changes: with no reading in full screen within
/// the quiet, the file still keeps the flag.
#[tokio::test(start_paused = true)]
async fn a_window_kept_in_full_screen_keeps_the_flag_before_it_reads_in_full_screen() {
    let (run, window) = Run::start(Some(FULL_SCREEN));
    run.until(building).await;
    run.frame.built(seen(KEPT));
    run.until(settled(1)).await;
    assert_eq!(
        window.calls(),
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
