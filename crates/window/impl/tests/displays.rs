//! macOS's word that the displays connected changed, heard by the window's
//! frame itself, on the runtime under paused time: what the window does
//! within 2 s of it is the system's, and not kept; once the window's frame
//! is dropped, it hears no more.
//!
//! The word is posted in this process, as AppKit posts it, so every
//! window's frame alive here hears it: the scenarios a display change
//! would spoil live in other files, and the ones here take turns.
#![cfg(target_os = "macos")]

mod support;

use std::time::Duration;

use objc2_app_kit::NSApplicationDidChangeScreenParametersNotification;
use objc2_foundation::NSNotificationCenter;
use support::*;
use tokio::sync::Mutex;
use tokio::time::{sleep_until, Instant};

/// Held by each scenario here for its whole run: one posting the word while
/// another's window is alive would change that one's displays too.
static ONE_AT_A_TIME: Mutex<()> = Mutex::const_new(());

/// macOS's word that the displays connected changed, posted as AppKit posts
/// it: the observers run on this thread before it returns.
fn displays_change() {
    // SAFETY: AppKit's constant, set before any code runs; posted with no
    // object, as AppKit posts its own.
    unsafe {
        NSNotificationCenter::defaultCenter()
            .postNotificationName_object(NSApplicationDidChangeScreenParametersNotification, None);
    }
}

/// What the window does within the first 2 s after a display change is the
/// system's, by hand too: not kept, even once it settles after them. The
/// first change after them is kept.
#[tokio::test(start_paused = true)]
async fn a_change_within_2_s_of_a_display_change_is_not_kept_and_the_next_one_is() {
    let _alone = ONE_AT_A_TIME.lock().await;
    let (run, _window) = Run::start(Some(WINDOWED));
    run.until(building).await;
    run.frame.built(seen(KEPT));
    run.until(settled(1)).await;

    let displays = Instant::now();
    displays_change();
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

/// The observer holds the machine's handle, and goes with the window's
/// frame: dropped, the machine ends, though the displays may change again.
#[tokio::test(start_paused = true)]
async fn a_window_s_frame_dropped_hears_the_displays_no_more_and_its_machine_ends() {
    let _alone = ONE_AT_A_TIME.lock().await;
    let (run, _window) = Run::start(None);
    run.until(building).await;
    let mut states = run.frame.state();
    drop(run);
    displays_change();
    let ended =
        tokio::time::timeout(PATIENCE, async { while states.changed().await.is_ok() {} }).await;
    assert!(ended.is_ok(), "the machine ended with its frame");
}
