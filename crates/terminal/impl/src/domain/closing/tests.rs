use super::*;

const FIRST: Phase = Phase::Removing(Attempt::First);
const REPEAT: Phase = Phase::Removing(Attempt::Repeat);

fn left(attempt: Attempt, held: bool) -> Event {
    Event::Tried(attempt, Outcome::Left { held })
}

fn gone(attempt: Attempt) -> Event {
    Event::Tried(attempt, Outcome::Gone)
}

/// Where `phase` stands after `event`, no effect asked for beside its work.
fn after(phase: Phase, event: Event) -> Phase {
    let next = update(&phase, event);
    assert!(next.effects.is_empty(), "{:?}", next.effects);
    next.state.unwrap_or(phase)
}

#[test]
fn a_closing_begins_with_an_attempt_and_is_over_once_nothing_is_left() {
    assert_eq!(Phase::begun(), FIRST);
    assert_eq!(after(FIRST, gone(Attempt::First)), Phase::Gone);
    assert_eq!(after(REPEAT, gone(Attempt::Repeat)), Phase::Gone);
}

#[test]
fn files_left_that_no_read_holds_are_tried_once_more_and_then_retained() {
    assert_eq!(after(FIRST, left(Attempt::First, false)), REPEAT);
    for held in [false, true] {
        assert_eq!(after(REPEAT, left(Attempt::Repeat, held)), Phase::Retained);
    }
}

/// An attempt that failed under a read waits for it as one that did not fail:
/// its one repeat is not spent while the files are held.
#[test]
fn files_a_read_holds_are_tried_again_only_once_none_does() {
    assert_eq!(after(FIRST, left(Attempt::First, true)), Phase::Held);
    for held in [
        Event::Released { held: true },
        Event::Cleaned { held: true },
    ] {
        assert_eq!(after(Phase::Held, held), Phase::Held);
    }
    for free in [
        Event::Released { held: false },
        Event::Cleaned { held: false },
    ] {
        assert_eq!(after(Phase::Held, free), REPEAT);
    }
}

#[test]
fn what_is_retained_is_tried_again_only_as_a_clean_up_is_asked_for() {
    for held in [false, true] {
        assert_eq!(
            after(Phase::Retained, Event::Released { held }),
            Phase::Retained
        );
        assert_eq!(after(Phase::Retained, Event::Cleaned { held }), REPEAT);
    }
}

#[test]
fn nothing_has_a_closing_that_is_over_begin_again() {
    let told = [false, true].map(|held| {
        [
            Event::Released { held },
            Event::Cleaned { held },
            left(Attempt::First, held),
            left(Attempt::Repeat, held),
        ]
    });
    for event in told.into_iter().flatten() {
        assert_eq!(after(Phase::Gone, event), Phase::Gone, "{event:?}");
    }
}

#[test]
fn an_attempt_out_is_changed_only_by_what_came_of_it() {
    for (phase, other) in [(FIRST, Attempt::Repeat), (REPEAT, Attempt::First)] {
        for held in [false, true] {
            assert_eq!(after(phase, Event::Released { held }), phase);
            assert_eq!(after(phase, Event::Cleaned { held }), phase);
            assert_eq!(after(phase, left(other, held)), phase);
        }
        assert_eq!(after(phase, gone(other)), phase);
    }
}

#[test]
fn only_an_attempt_out_owes_work() {
    for attempt in [Attempt::First, Attempt::Repeat] {
        let owed = Owed::nothing().run(Effect::Remove(attempt));
        assert_eq!(work(&Phase::Removing(attempt)), owed);
    }
    for phase in [Phase::Held, Phase::Retained, Phase::Gone] {
        assert_eq!(work(&phase), Owed::nothing(), "{phase:?}");
    }
}
