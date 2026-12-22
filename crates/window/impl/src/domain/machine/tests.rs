//! The window's rules on plain `update` and `work`, one test per rule.

use keepdeck_fsm::Work;

use super::*;
use crate::domain::frame::{Placement, Point, Rect, Size, DEFAULT_SIZE, MIN_FRAME};

const KEPT: Rect = Rect {
    x: 100.0,
    y: 50.0,
    width: 1000.0,
    height: 700.0,
};

/// The window out of full screen, read at `x`, `y` with a view of `width`
/// by `height`.
fn windowed(x: f64, y: f64, width: f64, height: f64) -> Seen {
    Seen {
        at: Point { x, y },
        view: Size { width, height },
        page: Size { width, height },
        fullscreen: false,
    }
}

/// The window in full screen, its view `width` by `height`.
fn full_screen(width: f64, height: f64) -> Seen {
    Seen {
        at: Point { x: 0.0, y: 0.0 },
        view: Size { width, height },
        page: Size { width, height },
        fullscreen: true,
    }
}

/// The window read just as [`KEPT`] says.
fn as_kept() -> Seen {
    windowed(KEPT.x, KEPT.y, KEPT.width, KEPT.height)
}

fn kept(fullscreen: bool) -> Frame {
    Frame {
        rect: Some(KEPT),
        fullscreen,
    }
}

fn rect_of(seen: Seen) -> Rect {
    Rect {
        x: seen.at.x,
        y: seen.at.y,
        width: seen.view.width,
        height: seen.view.height,
    }
}

/// The effects of `event`, and the state it leaves.
fn step(state: &State, event: Event) -> (State, Vec<Effect>) {
    let next = update(state, event);
    (next.state.unwrap_or_else(|| state.clone()), next.effects)
}

fn stays(state: &State, event: Event) {
    let next = update(state, event.clone());
    assert_eq!(
        (next.state, next.effects),
        (None, vec![]),
        "{event:?} changed {state:?}"
    );
}

/// The quiet a machine here is told: not the app's own.
const GIVEN: Duration = Duration::from_secs(1);

fn owed(state: &State) -> Vec<Work<Effect, Event>> {
    work(state).into_iter().collect()
}

/// The machine with `frame` read: the window is being built.
fn building(frame: Option<Frame>) -> State {
    let (state, effects) = step(&State::new(GIVEN), Event::Loaded(frame));
    assert_eq!(effects, []);
    state
}

/// The window built from `frame`, first read as `seen`: moving.
fn shown(frame: Option<Frame>, seen: Seen) -> State {
    step(&building(frame), Event::Built(seen)).0
}

fn moving(state: &State) -> bool {
    matches!(state.phase, Phase::Moving { .. })
}

/// The quiet the moving window waits for.
fn quiet_of(state: &State) -> Event {
    let Phase::Moving { quiet } = state.phase else {
        panic!("not moving: {state:?}")
    };
    Event::Quiet(quiet)
}

/// The window quiet: the state it settles in, and what it saved.
fn settle(state: &State) -> (State, Vec<Effect>) {
    let (state, effects) = step(state, quiet_of(state));
    assert_eq!(state.phase, Phase::Settled);
    (state, effects)
}

/// The window built in the frame it was kept in, and settled there.
fn settled_as_kept() -> State {
    let (state, effects) = settle(&shown(Some(kept(false)), as_kept()));
    assert_eq!(effects, []);
    state
}

/// The display change's grace the state is in.
fn grace_over(state: &State) -> Event {
    Event::GraceOver(state.grace.expect("in a grace"))
}

#[test]
fn loading_owes_only_the_load() {
    assert_eq!(owed(&State::new(GIVEN)), [Work::Run(Effect::Load)]);
}

#[test]
fn with_no_frame_kept_the_window_is_built_at_the_default_size() {
    let state = building(None);
    assert_eq!(state.phase, Phase::Building);
    assert_eq!(owed(&state), [Work::Run(Effect::Build(Frame::default()))]);
    assert_eq!(
        Frame::default().placement(&[]),
        Placement {
            at: None,
            size: DEFAULT_SIZE,
            min: MIN_FRAME
        }
    );
}

#[test]
fn a_kept_frame_is_built_where_and_as_large_as_it_was() {
    let state = building(Some(kept(false)));
    assert_eq!(state.saved, kept(false));
    assert_eq!(owed(&state), [Work::Run(Effect::Build(kept(false)))]);
    let placement = kept(false).placement(&[]);
    assert_eq!(
        (placement.at, placement.size),
        (
            Some(Point { x: 100.0, y: 50.0 }),
            Size {
                width: 1000.0,
                height: 700.0
            }
        )
    );
}

#[test]
fn full_screen_kept_is_entered_once_after_the_window_is_shown() {
    let state = building(Some(kept(true)));
    assert_eq!(
        owed(&state),
        [Work::Run(Effect::Build(kept(true)))],
        "building owes no full screen"
    );
    let (state, effects) = step(&state, Event::Built(as_kept()));
    assert_eq!(effects, [Effect::EnterFullscreen]);
    stays(&state, Event::Built(as_kept()));
    let (state, effects) = step(&state, Event::Changed(full_screen(1512.0, 982.0)));
    assert_eq!(effects, []);
    let (_, effects) = settle(&state);
    assert!(!effects.contains(&Effect::EnterFullscreen), "{effects:?}");
}

/// Asked into full screen, the window says so from that moment, while no
/// event comes until it changes: a quiet before its first reading in full
/// screen keeps the flag, not the frame it was built in. A reading out of
/// full screen after it — the window left it, or never got there — is kept.
#[test]
fn a_window_asked_into_full_screen_is_in_it_until_a_reading_says_otherwise() {
    let (state, _) = step(&building(Some(kept(true))), Event::Built(as_kept()));
    let (state, effects) = settle(&state);
    assert_eq!(effects, [], "the flag is kept already");
    assert_eq!(state.saved, kept(true));
    assert_eq!(state.phase().view, Some(as_kept().view), "the view as read");
    let (state, _) = step(&state, Event::Changed(as_kept()));
    let (_, effects) = settle(&state);
    assert_eq!(effects, [Effect::Save(kept(false))]);
}

#[test]
fn a_window_kept_out_of_full_screen_enters_none() {
    let (_, effects) = step(&building(Some(kept(false))), Event::Built(as_kept()));
    assert_eq!(effects, []);
    let (_, effects) = step(&building(None), Event::Built(as_kept()));
    assert_eq!(effects, []);
}

#[test]
fn once_built_no_state_builds_again() {
    let builds = |state: &State, effects: &[Effect]| {
        owed(state)
            .iter()
            .any(|work| matches!(work, Work::Run(Effect::Build(_))))
            || effects
                .iter()
                .any(|effect| matches!(effect, Effect::Build(_)))
    };
    let mut state = shown(None, as_kept());
    assert!(!builds(&state, &[]), "{state:?}");
    let walk = [
        Event::Loaded(Some(kept(true))),
        Event::Built(windowed(0.0, 0.0, 900.0, 600.0)),
        Event::Changed(windowed(5.0, 5.0, 900.0, 600.0)),
        Event::DisplaysChanged,
        Event::Changed(full_screen(1512.0, 982.0)),
    ];
    for event in walk {
        let (next, effects) = step(&state, event);
        assert!(!builds(&next, &effects), "{next:?} {effects:?}");
        state = next;
    }
    let (state, effects) = settle(&state);
    assert!(!builds(&state, &effects));
    let (state, effects) = step(&state, grace_over(&state));
    assert!(!builds(&state, &effects));
    assert_eq!(
        state.saved,
        Frame::default(),
        "a frame loaded after the window was built is not taken"
    );
}

#[test]
fn a_moving_window_owes_the_quiet_of_its_own_attempt() {
    let state = shown(None, as_kept());
    let Phase::Moving { quiet: first } = state.phase else {
        panic!("{state:?}")
    };
    assert_eq!(owed(&state), [Work::After(GIVEN, Event::Quiet(first))]);
    let (state, _) = step(&state, Event::Changed(windowed(0.0, 0.0, 900.0, 600.0)));
    let Phase::Moving { quiet: second } = state.phase else {
        panic!("{state:?}")
    };
    assert_ne!(first, second, "a change waits for quiet anew");
    assert_eq!(owed(&state), [Work::After(GIVEN, Event::Quiet(second))]);
    let (state, _) = settle(&state);
    assert_eq!(owed(&state), []);
}

#[test]
fn every_entry_into_settled_counts_once() {
    let state = shown(None, as_kept());
    assert_eq!(state.n, 0, "moving is not settled");
    let (state, _) = settle(&state);
    assert_eq!(state.n, 1);
    let (state, _) = step(&state, Event::Changed(windowed(0.0, 0.0, 900.0, 600.0)));
    assert_eq!(state.n, 1);
    let (state, _) = settle(&state);
    assert_eq!(state.n, 2);
    // Moved, not resized, is a change too.
    let (state, _) = step(&state, Event::Changed(windowed(40.0, 0.0, 900.0, 600.0)));
    let (state, _) = settle(&state);
    assert_eq!(state.n, 3);
}

#[test]
fn a_reading_equal_to_the_last_is_no_change() {
    let state = settled_as_kept();
    stays(&state, Event::Changed(as_kept()));
    let (moving, _) = step(&state, Event::Changed(windowed(0.0, 0.0, 900.0, 600.0)));
    stays(&moving, Event::Changed(windowed(0.0, 0.0, 900.0, 600.0)));
}

#[test]
fn a_quiet_of_another_attempt_changes_nothing() {
    let state = shown(None, as_kept());
    let stale = quiet_of(&state);
    let (state, _) = step(&state, Event::Changed(windowed(0.0, 0.0, 900.0, 600.0)));
    stays(&state, stale.clone());
    let (state, _) = settle(&state);
    stays(&state, stale);
    stays(&building(None), Event::Quiet(0));
}

#[test]
fn a_reading_before_the_window_is_asked_for_is_not_taken() {
    stays(&State::new(GIVEN), Event::Changed(as_kept()));
}

/// The reading taken as the window was built did not come: the first one
/// after the window changed shows it, as `Built` would have — or the
/// machine would wait in building for good, with no view.
#[test]
fn the_first_reading_of_the_built_window_shows_it_whichever_way_it_comes() {
    for frame in [None, Some(kept(false)), Some(kept(true))] {
        let state = building(frame);
        let first = windowed(5.0, 5.0, 900.0, 600.0);
        let built = update(&state, Event::Built(first));
        let changed = update(&state, Event::Changed(first));
        assert_eq!(changed, built, "{frame:?}");
    }
    let (state, effects) = step(&building(Some(kept(true))), Event::Changed(as_kept()));
    assert!(moving(&state), "{state:?}");
    assert_eq!(state.phase().view, Some(as_kept().view));
    assert_eq!(effects, [Effect::EnterFullscreen]);
    // Shown once: a reading taken as it was built, come late, is no second.
    stays(&state, Event::Built(as_kept()));
}

#[test]
fn before_the_window_is_built_the_phase_is_unsettled_with_no_view() {
    let none = WindowPhase {
        settled: false,
        n: 0,
        view: None,
    };
    assert_eq!(State::new(GIVEN).phase(), none);
    assert_eq!(building(Some(kept(false))).phase(), none);
}

#[test]
fn the_view_is_the_last_reading_and_settled_only_when_settled() {
    let state = shown(None, windowed(0.0, 0.0, 1280.0, 800.0));
    assert_eq!(
        state.phase(),
        WindowPhase {
            settled: false,
            n: 0,
            view: Some(Size {
                width: 1280.0,
                height: 800.0
            })
        }
    );
    let (state, _) = step(&state, Event::Changed(windowed(0.0, 0.0, 1000.0, 700.0)));
    let (state, _) = step(&state, Event::Changed(windowed(0.0, 0.0, 900.5, 600.25)));
    let last = Some(Size {
        width: 900.5,
        height: 600.25,
    });
    assert_eq!(
        state.phase(),
        WindowPhase {
            settled: false,
            n: 0,
            view: last
        }
    );
    let (state, _) = settle(&state);
    assert_eq!(
        state.phase(),
        WindowPhase {
            settled: true,
            n: 1,
            view: last
        }
    );
    let (state, _) = step(&state, Event::Changed(full_screen(1512.0, 982.0)));
    assert_eq!(
        state.phase(),
        WindowPhase {
            settled: false,
            n: 1,
            view: Some(Size {
                width: 1512.0,
                height: 982.0
            })
        }
    );
}

/// The window's web view runs under its title bar: the page is laid out in
/// the view less the bar, the window is built in the whole view.
#[test]
fn the_page_stands_in_the_part_of_the_view_it_is_laid_out_in_and_the_view_is_kept() {
    let page = Size {
        width: 1280.0,
        height: 772.0,
    };
    let seen = Seen {
        page,
        ..windowed(10.0, 20.0, 1280.0, 800.0)
    };
    let (state, effects) = settle(&shown(None, seen));
    assert_eq!(
        state.phase(),
        WindowPhase {
            settled: true,
            n: 1,
            view: Some(page)
        }
    );
    let kept = Frame {
        rect: Some(Rect {
            x: 10.0,
            y: 20.0,
            width: 1280.0,
            height: 800.0,
        }),
        fullscreen: false,
    };
    assert_eq!(effects, [Effect::Save(kept)]);
}

#[test]
fn a_window_quiet_out_of_full_screen_saves_the_frame_read() {
    let seen = windowed(10.0, 20.0, 900.5, 600.25);
    let (state, effects) = settle(&shown(None, seen));
    let frame = Frame {
        rect: Some(rect_of(seen)),
        fullscreen: false,
    };
    assert_eq!(effects, [Effect::Save(frame)]);
    assert_eq!(state.saved, frame);
}

#[test]
fn the_frame_kept_already_is_not_saved_again() {
    let (_, effects) = settle(&shown(Some(kept(false)), as_kept()));
    assert_eq!(effects, []);
    // Moved away and back before it was quiet: the same frame.
    let state = settled_as_kept();
    let (state, _) = step(&state, Event::Changed(windowed(0.0, 0.0, 900.0, 600.0)));
    let (state, _) = step(&state, Event::Changed(as_kept()));
    let (_, effects) = settle(&state);
    assert_eq!(effects, []);
}

#[test]
fn in_full_screen_only_the_flag_is_saved() {
    let (state, _) = step(
        &settled_as_kept(),
        Event::Changed(full_screen(1512.0, 982.0)),
    );
    let (state, effects) = settle(&state);
    assert_eq!(
        effects,
        [Effect::Save(kept(true))],
        "the frame kept stays the windowed one"
    );
    assert_eq!(state.saved, kept(true));
    // Out of it again: the windowed frame read, and no flag.
    let (state, _) = step(&state, Event::Changed(as_kept()));
    let (_, effects) = settle(&state);
    assert_eq!(effects, [Effect::Save(kept(false))]);
}

#[test]
fn a_flag_kept_already_is_not_saved_again_whatever_the_view() {
    let (state, effects) = settle(&shown(Some(kept(true)), full_screen(1512.0, 982.0)));
    assert_eq!(effects, []);
    let (state, _) = step(&state, Event::Changed(full_screen(1920.0, 1080.0)));
    let (_, effects) = settle(&state);
    assert_eq!(effects, []);
}

#[test]
fn a_display_change_owes_the_end_of_its_grace() {
    assert_eq!(
        DISPLAY_GRACE,
        Duration::from_secs(2),
        "the first 2 s after a display change are the system's"
    );
    let (state, effects) = step(&settled_as_kept(), Event::DisplaysChanged);
    assert_eq!(effects, []);
    assert_eq!(
        owed(&state),
        [Work::After(DISPLAY_GRACE, grace_over(&state))]
    );
    let (moving, _) = step(&state, Event::Changed(windowed(0.0, 0.0, 900.0, 600.0)));
    assert_eq!(
        owed(&moving),
        [
            Work::After(GIVEN, quiet_of(&moving)),
            Work::After(DISPLAY_GRACE, grace_over(&state))
        ]
    );
    let (over, effects) = step(&state, grace_over(&state));
    assert_eq!((over.grace, effects), (None, vec![]));
    assert_eq!(owed(&over), []);
    // Told before the window was built, too.
    let (loading, _) = step(&State::new(GIVEN), Event::DisplaysChanged);
    assert_eq!(
        owed(&loading),
        [
            Work::Run(Effect::Load),
            Work::After(DISPLAY_GRACE, grace_over(&loading))
        ]
    );
}

#[test]
fn a_change_within_the_grace_settles_unsaved_and_stays_unsaved_after_it() {
    let (state, _) = step(&settled_as_kept(), Event::DisplaysChanged);
    let (state, _) = step(&state, Event::Changed(windowed(0.0, 25.0, 1000.0, 700.0)));
    let (state, effects) = settle(&state);
    assert_eq!((state.n, effects), (2, vec![]), "settled, not saved");
    let (state, effects) = step(&state, grace_over(&state));
    assert_eq!(effects, []);
    assert_eq!(state.saved, kept(false));
}

#[test]
fn a_change_within_the_grace_still_waiting_when_it_ends_is_not_saved() {
    let (state, _) = step(&settled_as_kept(), Event::DisplaysChanged);
    let (state, _) = step(&state, Event::Changed(windowed(0.0, 25.0, 1000.0, 700.0)));
    let (state, _) = step(&state, grace_over(&state));
    let (state, effects) = settle(&state);
    assert_eq!(effects, []);
    assert_eq!(state.saved, kept(false));
}

#[test]
fn a_change_after_the_grace_is_saved() {
    let (state, _) = step(&settled_as_kept(), Event::DisplaysChanged);
    let (state, _) = step(&state, Event::Changed(windowed(0.0, 25.0, 1000.0, 700.0)));
    let (state, _) = settle(&state);
    let (state, _) = step(&state, grace_over(&state));
    let by_hand = windowed(300.0, 200.0, 1000.0, 700.0);
    let (state, _) = step(&state, Event::Changed(by_hand));
    let (_, effects) = settle(&state);
    assert_eq!(
        effects,
        [Effect::Save(Frame {
            rect: Some(rect_of(by_hand)),
            fullscreen: false
        })]
    );
}

#[test]
fn a_change_waiting_when_the_display_change_is_told_is_not_saved() {
    let (state, _) = step(
        &settled_as_kept(),
        Event::Changed(windowed(0.0, 25.0, 1000.0, 700.0)),
    );
    let (state, _) = step(&state, Event::DisplaysChanged);
    let (state, effects) = settle(&state);
    assert_eq!(effects, []);
    assert_eq!(state.saved, kept(false));
}

#[test]
fn a_second_display_change_starts_a_new_grace() {
    let (first, _) = step(&settled_as_kept(), Event::DisplaysChanged);
    let (second, _) = step(&first, Event::DisplaysChanged);
    assert_ne!(first.grace, second.grace);
    assert_eq!(
        owed(&second),
        [Work::After(DISPLAY_GRACE, grace_over(&second))]
    );
    stays(&second, grace_over(&first));
    // A change now is still the system's.
    let (state, _) = step(&second, Event::Changed(windowed(0.0, 25.0, 1000.0, 700.0)));
    let (_, effects) = settle(&state);
    assert_eq!(effects, []);
}
