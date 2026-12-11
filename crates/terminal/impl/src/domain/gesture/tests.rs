use super::*;
use crate::domain::scroll::{stops_after, MOMENTUM_MAX_VELOCITY};
use keepdeck_fsm::Work;

const PANE: ViewId = ViewId(1);
const OTHER: ViewId = ViewId(2);
const POINT: CssPoint = CssPoint { x: 10.0, y: 20.0 };

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

/// A trackpad's input: `delta` points in `phase`, at `at` ms.
fn touch(delta: f64, phase: Phase, at: u64) -> ScrollInput {
    ScrollInput {
        delta_px: delta,
        precise: true,
        phase,
        momentum_phase: Phase::None,
        at: ms(at),
        mods: Mods::default(),
    }
}

/// A wheel's input: no phases.
fn wheel(delta: f64, at: u64) -> ScrollInput {
    ScrollInput {
        precise: false,
        ..touch(delta, Phase::None, at)
    }
}

/// The system's momentum after a gesture.
fn system_momentum(delta: f64, at: u64) -> ScrollInput {
    ScrollInput {
        momentum_phase: Phase::Changed,
        ..touch(delta, Phase::None, at)
    }
}

fn with(input: ScrollInput, mods: Mods) -> ScrollInput {
    ScrollInput { mods, ..input }
}

/// `event` handled as the gesture's runner handles it: the state moves on,
/// and the effects asked for are returned.
fn on(gesture: &mut Gesture, event: Event) -> Vec<Effect> {
    let Next { state, effects } = update(gesture, event);
    if let Some(state) = state {
        *gesture = state;
    }
    effects
}

fn input(gesture: &mut Gesture, input: ScrollInput) -> Vec<Effect> {
    on(gesture, Event::Input(input))
}

fn claim(gesture: &mut Gesture, view: ViewId) -> Vec<Effect> {
    on(gesture, Event::Claim { view, point: POINT })
}

fn scrolled(by: f64, at: u64) -> Effect {
    Effect::Scroll {
        view: PANE,
        by,
        point: POINT,
        mods: Mods::default(),
        at: ms(at),
    }
}

/// A trackpad gesture begun at 0 ms with a point's movement and claimed
/// for `PANE`.
fn bound() -> Gesture {
    let mut gesture = Gesture::default();
    input(&mut gesture, touch(1.0, Phase::Began, 0));
    claim(&mut gesture, PANE);
    assert!(matches!(gesture.stage, Stage::Bound(_)), "{gesture:?}");
    gesture
}

/// `PANE` gliding on after a fast flick ended at 16 ms.
fn gliding() -> Gesture {
    let mut gesture = bound();
    input(&mut gesture, touch(100.0, Phase::Changed, 8));
    input(&mut gesture, touch(0.0, Phase::Ended, 16));
    assert!(
        matches!(gesture.stage, Stage::Gliding { .. }),
        "{gesture:?}"
    );
    gesture
}

fn speed(gesture: &Gesture) -> Option<f64> {
    match &gesture.stage {
        Stage::Bound(bound) => bound.sample.map(|sample| sample.velocity),
        _ => None,
    }
}

fn owed(gesture: &Gesture) -> Vec<Work<Effect, Event>> {
    work(gesture).into_iter().collect()
}

// ClaudeWrapper's five tests of its rules, ported; the fifth, its tick,
// is the closed form's, in `scroll`'s tests.

#[test]
fn a_precise_move_scrolls_and_records_its_speed() {
    let mut gesture = bound();
    let effects = input(&mut gesture, touch(120.0, Phase::Changed, 10));
    assert_eq!(effects, [scrolled(120.0, 10)]);
    let speed = speed(&gesture).expect("the move's speed is recorded");
    assert!(
        (speed - 12_000.0).abs() < 1e-6,
        "120 points over 10 ms: {speed}"
    );
    assert_eq!(
        owed(&gesture),
        [],
        "a trackpad's gesture ends with its phase"
    );
}

#[test]
fn a_phaseless_input_owes_the_silence() {
    let mut gesture = Gesture::default();
    input(&mut gesture, wheel(40.0, 0));
    let first = gesture.attempt;
    assert_eq!(
        owed(&gesture),
        [Work::After(GESTURE_END_TIMEOUT, Event::Silence(first))]
    );
    claim(&mut gesture, PANE);
    assert_eq!(
        owed(&gesture),
        [Work::After(GESTURE_END_TIMEOUT, Event::Silence(first))],
        "the claim does not restart it: the silence is the last input's"
    );
    input(&mut gesture, wheel(40.0, 30));
    assert_ne!(gesture.attempt, first, "each input re-arms it");
    assert_eq!(
        owed(&gesture),
        [Work::After(
            GESTURE_END_TIMEOUT,
            Event::Silence(gesture.attempt)
        )]
    );
}

#[test]
fn a_cancelled_gesture_drops_its_speed() {
    let mut gesture = bound();
    input(&mut gesture, touch(100.0, Phase::Changed, 8));
    let effects = input(&mut gesture, touch(0.0, Phase::Cancelled, 16));
    assert_eq!(effects, [], "no glide");
    assert_eq!(gesture.stage, Stage::Idle);
    assert_eq!(owed(&gesture), []);
}

#[test]
fn the_end_glides_only_when_fast() {
    let mut fast = bound();
    input(&mut fast, touch(100.0, Phase::Changed, 8));
    let effects = input(&mut fast, touch(0.0, Phase::Ended, 16));
    assert_eq!(
        effects,
        [Effect::Glide {
            view: PANE,
            v: MOMENTUM_MAX_VELOCITY,
            at: ms(16)
        }],
        "12 500 points a second, clamped"
    );
    let lasts = stops_after(MOMENTUM_MAX_VELOCITY);
    assert_eq!(fast.stage, Stage::Gliding { view: PANE, lasts });
    assert_eq!(
        owed(&fast),
        [Work::After(lasts, Event::TailOver(fast.attempt))]
    );

    let mut slow = bound();
    input(&mut slow, touch(0.3, Phase::Changed, 8));
    let effects = input(&mut slow, touch(0.0, Phase::Ended, 16));
    assert_eq!(effects, [], "37.5 points a second: under the threshold");
    assert_eq!(slow.stage, Stage::Idle);
}

#[test]
fn a_pause_before_the_fingers_lift_ends_with_no_glide() {
    let mut paused = bound();
    input(&mut paused, touch(100.0, Phase::Changed, 8));
    assert_eq!(
        input(&mut paused, touch(0.0, Phase::Ended, 80)),
        [],
        "still for 72 ms before the end: nothing to glide on"
    );
    assert_eq!(paused.stage, Stage::Idle);

    let mut lifted = bound();
    input(&mut lifted, touch(100.0, Phase::Changed, 8));
    let effects = input(&mut lifted, touch(0.0, Phase::Ended, 20));
    assert!(
        matches!(effects[..], [Effect::Glide { view: PANE, .. }]),
        "lifted 12 ms after the flick: {effects:?}"
    );
}

#[test]
fn a_wheel_ends_after_its_silence_and_glides_from_then() {
    let mut gesture = Gesture::default();
    input(&mut gesture, wheel(40.0, 100));
    claim(&mut gesture, PANE);
    let silence = Event::Silence(gesture.attempt);
    let effects = on(&mut gesture, silence);
    assert_eq!(
        effects,
        [Effect::Glide {
            view: PANE,
            v: MOMENTUM_MAX_VELOCITY,
            at: ms(150)
        }],
        "one notch: 40 points over the first 8 ms, clamped; from 50 ms after it"
    );
    assert!(matches!(gesture.stage, Stage::Gliding { view: PANE, .. }));
}

#[test]
fn the_systems_momentum_is_ignored_in_every_stage() {
    let mut waiting = Gesture::default();
    input(&mut waiting, touch(5.0, Phase::Began, 0));
    let unbound = Gesture::default();
    for gesture in [unbound, waiting, bound(), gliding()] {
        let next = update(&gesture, Event::Input(system_momentum(30.0, 400)));
        assert_eq!(next, stay(), "{gesture:?}");
    }
}

#[test]
fn inputs_are_held_until_the_claim_then_replayed_in_order() {
    let mut gesture = Gesture::default();
    assert_eq!(input(&mut gesture, touch(10.0, Phase::Began, 0)), []);
    assert_eq!(input(&mut gesture, touch(20.0, Phase::Changed, 8)), []);
    let effects = claim(&mut gesture, PANE);
    assert_eq!(effects, [scrolled(10.0, 0), scrolled(20.0, 8)]);
    let speed = speed(&gesture).expect("measured as they came");
    assert!(
        (speed - 2500.0).abs() < 1e-6,
        "20 points over 8 ms: {speed}"
    );
    assert_eq!(
        input(&mut gesture, touch(4.0, Phase::Changed, 16)),
        [scrolled(4.0, 16)],
        "and on at once"
    );
}

#[test]
fn a_gesture_that_ends_unclaimed_drops_its_inputs() {
    let mut gesture = Gesture::default();
    input(&mut gesture, touch(10.0, Phase::Began, 0));
    input(&mut gesture, touch(20.0, Phase::Changed, 8));
    input(&mut gesture, touch(0.0, Phase::Ended, 16));
    assert_eq!(gesture.stage, Stage::Idle);
    assert_eq!(claim(&mut gesture, PANE), [], "a late claim finds nothing");

    let mut turned = Gesture::default();
    input(&mut turned, wheel(40.0, 0));
    let silence = Event::Silence(turned.attempt);
    on(&mut turned, silence);
    assert_eq!(turned.stage, Stage::Idle, "a wheel's, after its silence");
    assert_eq!(claim(&mut turned, PANE), []);
}

#[test]
fn a_stray_end_begins_no_gesture() {
    let mut gesture = Gesture::default();
    input(&mut gesture, touch(0.0, Phase::Ended, 0));
    assert_eq!(gesture.stage, Stage::Idle);
    input(&mut gesture, touch(0.0, Phase::Cancelled, 0));
    assert_eq!(gesture.stage, Stage::Idle);
}

#[test]
fn a_bound_gesture_ignores_a_claim_for_another_view() {
    let mut gesture = bound();
    assert_eq!(
        update(
            &gesture,
            Event::Claim {
                view: OTHER,
                point: POINT
            }
        ),
        stay()
    );
    let moved = CssPoint { x: 50.0, y: 60.0 };
    on(
        &mut gesture,
        Event::Claim {
            view: PANE,
            point: moved,
        },
    );
    assert_eq!(
        input(&mut gesture, touch(3.0, Phase::Changed, 8)),
        [Effect::Scroll {
            view: PANE,
            by: 3.0,
            point: moved,
            mods: Mods::default(),
            at: ms(8)
        }],
        "its own view's claim moves the pointer"
    );
    let glide = gliding();
    assert_eq!(
        update(
            &glide,
            Event::Claim {
                view: OTHER,
                point: POINT
            }
        ),
        stay(),
        "nor while its glide goes on"
    );
}

#[test]
fn a_new_gesture_halts_the_glide() {
    let mut gesture = gliding();
    let effects = input(&mut gesture, touch(0.0, Phase::MayBegin, 500));
    assert_eq!(
        effects,
        [Effect::Halt {
            view: PANE,
            at: ms(500)
        }]
    );
    assert!(matches!(gesture.stage, Stage::Waiting { .. }));
    input(&mut gesture, touch(3.0, Phase::Began, 510));
    claim(&mut gesture, OTHER);
    assert!(
        matches!(gesture.stage, Stage::Bound(Bound { view: OTHER, .. })),
        "and may go to another view"
    );

    let mut turned = gliding();
    let effects = input(&mut turned, wheel(40.0, 700));
    assert_eq!(
        effects,
        [Effect::Halt {
            view: PANE,
            at: ms(700)
        }]
    );
}

#[test]
fn a_claim_before_the_gesture_has_moved_binds_nothing() {
    // The glide's momentum keeps the page claiming PANE; its last claim
    // reaches the machine after a new touch.
    let mut gesture = gliding();
    input(&mut gesture, touch(0.0, Phase::MayBegin, 500));
    assert_eq!(claim(&mut gesture, PANE), [], "a claim of the glide's");
    input(&mut gesture, touch(0.0, Phase::Began, 520));
    assert_eq!(claim(&mut gesture, PANE), [], "nor before any movement");
    assert!(matches!(gesture.stage, Stage::Waiting { .. }));
    input(&mut gesture, touch(6.0, Phase::Changed, 540));
    assert_eq!(
        claim(&mut gesture, OTHER),
        [Effect::Scroll {
            view: OTHER,
            by: 6.0,
            point: POINT,
            mods: Mods::default(),
            at: ms(540)
        }],
        "the new gesture's own claim binds it"
    );
}

#[test]
fn a_touch_and_the_start_after_it_are_one_gesture() {
    let mut gesture = Gesture::default();
    input(&mut gesture, touch(0.0, Phase::MayBegin, 0));
    input(&mut gesture, touch(0.0, Phase::MayBegin, 4));
    input(&mut gesture, touch(6.0, Phase::Began, 20));
    assert_eq!(claim(&mut gesture, PANE), [scrolled(6.0, 20)]);
    assert_eq!(
        input(&mut gesture, touch(0.0, Phase::Ended, 24)),
        [Effect::Glide {
            view: PANE,
            v: 375.0,
            at: ms(24)
        }],
        "the start's speed is measured from the touch: 6 points over 16 ms"
    );
}

#[test]
fn a_gesture_whose_end_was_lost_gives_way_to_the_next() {
    // Bound: a new touch ends it at rest, and is held for its own claim.
    let mut gesture = bound();
    input(&mut gesture, touch(100.0, Phase::Changed, 8));
    assert_eq!(
        input(&mut gesture, touch(0.0, Phase::MayBegin, 900)),
        [],
        "neither a glide nor a scroll of the old view"
    );
    assert_eq!(input(&mut gesture, touch(6.0, Phase::Began, 910)), []);
    assert_eq!(
        claim(&mut gesture, OTHER),
        [Effect::Scroll {
            view: OTHER,
            by: 6.0,
            point: POINT,
            mods: Mods::default(),
            at: ms(910)
        }],
        "the next gesture's own claim binds it"
    );
    // A start with no touch before it does the same.
    let mut started = bound();
    input(&mut started, touch(100.0, Phase::Changed, 8));
    assert_eq!(input(&mut started, touch(6.0, Phase::Began, 900)), []);
    assert!(
        matches!(&started.stage, Stage::Waiting { held } if held.len() == 1),
        "{started:?}"
    );
    // Held: the old gesture's inputs are dropped, never replayed.
    let mut waiting = Gesture::default();
    input(&mut waiting, touch(10.0, Phase::Began, 0));
    input(&mut waiting, touch(20.0, Phase::Changed, 8));
    input(&mut waiting, touch(5.0, Phase::Began, 900));
    assert_eq!(claim(&mut waiting, PANE), [scrolled(5.0, 900)]);
}

#[test]
fn the_glide_is_over_on_its_timer() {
    let mut gesture = gliding();
    let over = Event::TailOver(gesture.attempt);
    assert_eq!(on(&mut gesture, over), []);
    assert_eq!(gesture.stage, Stage::Idle);
}

#[test]
fn a_zero_delta_ended_keeps_the_last_movements_speed() {
    let mut gesture = bound();
    input(&mut gesture, touch(4.0, Phase::Changed, 8));
    let effects = input(&mut gesture, touch(0.0, Phase::Ended, 30));
    assert_eq!(
        effects,
        [Effect::Glide {
            view: PANE,
            v: 500.0,
            at: ms(30)
        }],
        "4 points over 8 ms; the end's own nothing over 22 ms is no movement"
    );
}

#[test]
fn option_scrolls_and_glides_five_times_as_far() {
    let option = Mods {
        alt: true,
        ..Mods::default()
    };
    let mut fast = bound();
    let effects = input(&mut fast, with(touch(1.0, Phase::Changed, 8), option));
    assert_eq!(
        effects,
        [Effect::Scroll {
            view: PANE,
            by: 5.0,
            point: POINT,
            mods: option,
            at: ms(8)
        }]
    );
    let effects = input(&mut fast, with(touch(0.0, Phase::Ended, 16), option));
    assert_eq!(
        effects,
        [Effect::Glide {
            view: PANE,
            v: 625.0,
            at: ms(16)
        }]
    );
}

#[test]
fn a_late_timer_changes_nothing() {
    let mut gesture = Gesture::default();
    input(&mut gesture, wheel(40.0, 0));
    let first = gesture.attempt;
    input(&mut gesture, wheel(40.0, 20));
    assert_eq!(update(&gesture, Event::Silence(first)), stay(), "waiting");
    claim(&mut gesture, PANE);
    assert_eq!(update(&gesture, Event::Silence(first)), stay(), "bound");

    let mut glide = gliding();
    let tail = glide.attempt;
    input(&mut glide, touch(0.0, Phase::MayBegin, 500));
    claim(&mut glide, PANE);
    assert_eq!(update(&glide, Event::TailOver(tail)), stay(), "halted");
    assert_eq!(update(&glide, Event::Silence(tail)), stay());
}
