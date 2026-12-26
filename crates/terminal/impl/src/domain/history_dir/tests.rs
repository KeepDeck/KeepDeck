use super::*;

const LIVE: Option<Phase> = Some(Phase::Live);
const FIRST: Option<Phase> = Some(Phase::Removing(Attempt::First));
const REPEAT: Option<Phase> = Some(Phase::Removing(Attempt::Repeat));
const HELD: Option<Phase> = Some(Phase::Held);
const RETAINED: Option<Phase> = Some(Phase::Retained);

fn left(attempt: Attempt, held: bool) -> Event {
    Event::Tried(attempt, Outcome::Left { held })
}

fn gone(attempt: Attempt) -> Event {
    Event::Tried(attempt, Outcome::Gone)
}

/// Every event but the opening.
fn all_but_opened() -> Vec<Event> {
    let mut events = vec![Event::Closed, gone(Attempt::First), gone(Attempt::Repeat)];
    for held in [false, true] {
        events.extend([
            left(Attempt::First, held),
            left(Attempt::Repeat, held),
            Event::Released { held },
            Event::Cleaned { held },
        ]);
    }
    events
}

/// Where `phase` stands after `event`, no effect asked for beside its work.
fn after(phase: Option<Phase>, event: Event) -> Option<Phase> {
    let next = update(&phase, event);
    assert!(next.effects.is_empty(), "{:?}", next.effects);
    next.state.unwrap_or(phase)
}

#[test]
fn a_generation_is_known_from_its_opening_alone() {
    assert_eq!(after(None, Event::Opened), LIVE);
    for event in all_but_opened() {
        assert_eq!(after(None, event), None, "{event:?}");
    }
}

#[test]
fn an_opening_brings_back_none_that_is_leaving() {
    for phase in [LIVE, FIRST, REPEAT, HELD, RETAINED] {
        assert_eq!(after(phase, Event::Opened), phase);
    }
}

#[test]
fn only_its_closing_ends_a_live_one() {
    for event in all_but_opened() {
        let expected = if event == Event::Closed { FIRST } else { LIVE };
        assert_eq!(after(LIVE, event), expected, "{event:?}");
    }
}

#[test]
fn a_generation_is_forgotten_once_nothing_of_it_is_left() {
    assert_eq!(after(FIRST, gone(Attempt::First)), None);
    assert_eq!(after(REPEAT, gone(Attempt::Repeat)), None);
}

#[test]
fn files_left_that_no_read_holds_are_tried_once_more_and_then_retained() {
    assert_eq!(after(FIRST, left(Attempt::First, false)), REPEAT);
    for held in [false, true] {
        assert_eq!(after(REPEAT, left(Attempt::Repeat, held)), RETAINED);
    }
}

/// An attempt that failed under a read waits for it as one that did not fail:
/// its one repeat is not spent while the files are held.
#[test]
fn files_a_read_holds_are_tried_again_only_once_none_does() {
    assert_eq!(after(FIRST, left(Attempt::First, true)), HELD);
    assert_eq!(after(HELD, Event::Closed), HELD);
    assert_eq!(after(HELD, Event::Released { held: true }), HELD);
    assert_eq!(after(HELD, Event::Cleaned { held: true }), HELD);
    assert_eq!(after(HELD, Event::Released { held: false }), REPEAT);
    assert_eq!(after(HELD, Event::Cleaned { held: false }), REPEAT);
}

#[test]
fn what_is_retained_is_tried_again_only_as_a_clean_up_is_asked_for() {
    assert_eq!(after(RETAINED, Event::Closed), RETAINED);
    for held in [false, true] {
        assert_eq!(after(RETAINED, Event::Released { held }), RETAINED);
        assert_eq!(after(RETAINED, Event::Cleaned { held }), REPEAT);
    }
}

#[test]
fn an_attempt_out_is_changed_only_by_what_came_of_it() {
    for (phase, out) in [(FIRST, Attempt::First), (REPEAT, Attempt::Repeat)] {
        for event in all_but_opened() {
            if !matches!(event, Event::Tried(tried, _) if tried == out) {
                assert_eq!(after(phase, event), phase, "{event:?}");
            }
        }
    }
}

#[test]
fn only_an_attempt_out_owes_work() {
    for attempt in [Attempt::First, Attempt::Repeat] {
        let owed = Owed::nothing().run(Effect::Remove(attempt));
        assert_eq!(work(&Some(Phase::Removing(attempt))), owed);
    }
    for phase in [None, LIVE, HELD, RETAINED] {
        assert_eq!(work(&phase), Owed::nothing(), "{phase:?}");
    }
}
