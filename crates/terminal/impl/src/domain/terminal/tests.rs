use super::*;
use crate::domain::theme::Rgba;
use keepdeck_fsm::Work;

/// What a terminal here is told to wait: none of the app's own values.
const GIVEN: Waits = Waits {
    hold: Duration::from_secs(1),
    settle: Duration::from_secs(2),
    input: Duration::from_secs(3),
};

const START: Grid = Grid { cols: 80, rows: 24 };
const WIDE: Grid = Grid {
    cols: 120,
    rows: 40,
};
const NARROW: Grid = Grid { cols: 60, rows: 20 };

/// A piece of `read` bytes, read to its end.
fn output(read: usize) -> Event {
    Event::Fed {
        read,
        stopped: false,
        held: false,
    }
}

/// A piece of `read` bytes that ends with `?2026h`.
fn opening(read: usize) -> Event {
    Event::Fed {
        read,
        stopped: true,
        held: true,
    }
}

/// A piece of `read` bytes read inside an open update.
fn inside(read: usize) -> Event {
    Event::Fed {
        read,
        stopped: false,
        held: true,
    }
}

/// A piece of `read` bytes that ends with the update's `?2026l`.
fn closing(read: usize) -> Event {
    Event::Fed {
        read,
        stopped: true,
        held: false,
    }
}

/// `event` handled as its feeder handles it: the state moves on, and the
/// effects asked for are returned.
fn on(terminal: &mut Terminal, event: Event) -> Vec<Effect> {
    let Next { state, effects } = update(terminal, event);
    if let Some(state) = state {
        *terminal = state;
    }
    effects
}

/// The open update, if one is held.
fn hold(terminal: &Terminal) -> Option<Hold> {
    match terminal {
        Terminal::Running { hold, .. } => *hold,
        Terminal::Released => None,
    }
}

/// The attempt the hold's timer names: the one `work` owes.
fn hold_timer(terminal: &Terminal) -> Option<Attempt> {
    work(terminal).into_iter().find_map(|work| match work {
        Work::After(delay, Event::HoldOver(attempt)) => {
            assert_eq!(delay, GIVEN.hold, "how long an update is held");
            Some(attempt)
        }
        _ => None,
    })
}

/// The attempt the wait's timer names: the one `work` owes.
fn settle_timer(terminal: &Terminal) -> Option<Attempt> {
    work(terminal).into_iter().find_map(|work| match work {
        Work::After(delay, Event::Settled(attempt)) => {
            assert_eq!(delay, GIVEN.settle, "how long a size waits");
            Some(attempt)
        }
        _ => None,
    })
}

/// A terminal whose program has spoken, and that the deck's input no
/// longer waits for.
fn started() -> Terminal {
    let mut terminal = Terminal::new(START, GIVEN);
    on(&mut terminal, output(1));
    on(&mut terminal, Event::Ready);
    terminal
}

/// A terminal holding an update opened by a piece that ended with it.
fn held() -> Terminal {
    let mut terminal = Terminal::new(START, GIVEN);
    on(&mut terminal, opening(10));
    terminal
}

#[test]
fn a_new_history_limit_shows_the_screen_unless_an_update_is_held() {
    let mut terminal = started();
    assert_eq!(on(&mut terminal, Event::Limited), [Effect::Show]);
    let mut terminal = held();
    assert_eq!(on(&mut terminal, Event::Limited), []);
    assert_eq!(hold(&terminal).map(|hold| hold.read), Some(0), "held on");
}

#[test]
fn output_with_no_update_open_is_shown() {
    let mut terminal = started();
    assert_eq!(on(&mut terminal, output(5)), [Effect::Show]);
    assert_eq!(hold(&terminal), None);
}

#[test]
fn an_opening_shows_what_came_before_it_then_holds() {
    let mut terminal = started();
    assert_eq!(on(&mut terminal, opening(10)), [Effect::Show]);
    let open = hold(&terminal).expect("the update is held");
    assert_eq!(open.read, 0, "nothing of the update is read yet");
    assert_eq!(hold_timer(&terminal), Some(open.attempt));
}

#[test]
fn a_second_opening_rearms_the_timeout_and_keeps_the_count() {
    let mut terminal = held();
    on(&mut terminal, inside(100));
    let first = hold_timer(&terminal).expect("a timeout runs");
    assert_eq!(on(&mut terminal, opening(30)), [], "nothing is shown");
    let open = hold(&terminal).expect("still held");
    assert_ne!(
        open.attempt, first,
        "the timeout counts from the last opening"
    );
    assert_eq!(hold_timer(&terminal), Some(open.attempt));
    assert_eq!(open.read, 130, "the count goes on from the opening");
}

#[test]
fn output_inside_an_update_is_held_and_its_timeout_runs_on() {
    let mut terminal = held();
    let first = hold_timer(&terminal).expect("a timeout runs");
    assert_eq!(on(&mut terminal, inside(100)), []);
    assert_eq!(on(&mut terminal, inside(20)), []);
    let open = hold(&terminal).expect("still held");
    assert_eq!(open.attempt, first, "the same timeout");
    assert_eq!(hold_timer(&terminal), Some(first));
    assert_eq!(open.read, 120);
}

#[test]
fn reading_hold_bytes_inside_an_update_ends_it() {
    // One byte short still holds.
    let mut terminal = held();
    assert_eq!(on(&mut terminal, inside(HOLD_BYTES - 1)), []);
    assert!(hold(&terminal).is_some());
    // The limit read ends it, as its timeout does.
    assert_eq!(
        on(&mut terminal, inside(1)),
        [Effect::EndUpdate, Effect::Show]
    );
    assert_eq!(hold(&terminal), None);
    assert_eq!(hold_timer(&terminal), None);

    // At once, in one piece.
    let mut terminal = held();
    assert_eq!(
        on(&mut terminal, inside(HOLD_BYTES)),
        [Effect::EndUpdate, Effect::Show]
    );
    assert_eq!(hold(&terminal), None);
}

#[test]
fn a_rearm_does_not_reset_the_limit() {
    let mut terminal = held();
    on(&mut terminal, inside(HOLD_BYTES / 2));
    assert_eq!(on(&mut terminal, opening(8)), [], "re-armed");
    assert_eq!(
        on(&mut terminal, inside(HOLD_BYTES / 2 - 8)),
        [Effect::EndUpdate, Effect::Show],
        "the count went on across the re-arm"
    );
    assert_eq!(hold(&terminal), None);
}

#[test]
fn the_piece_that_reaches_the_limit_ending_with_an_opening_shows_and_holds_anew() {
    let mut terminal = held();
    on(&mut terminal, inside(HOLD_BYTES - 4));
    let first = hold_timer(&terminal).expect("a timeout runs");
    assert_eq!(
        on(&mut terminal, opening(8)),
        [Effect::Show],
        "what stands is shown; the mode stays set, so no EndUpdate"
    );
    let open = hold(&terminal).expect("a new update is held");
    assert_eq!(open.read, 0, "with its own count");
    assert_ne!(open.attempt, first, "and its own timeout");
    assert_eq!(hold_timer(&terminal), Some(open.attempt));
}

#[test]
fn a_count_past_the_largest_still_ends_the_update() {
    let mut terminal = held();
    on(&mut terminal, inside(HOLD_BYTES - 1));
    assert_eq!(
        on(&mut terminal, inside(usize::MAX)),
        [Effect::EndUpdate, Effect::Show],
        "the sum saturates"
    );
}

#[test]
fn a_closed_update_is_shown_whole() {
    let mut terminal = held();
    on(&mut terminal, inside(HOLD_BYTES - 100));
    assert_eq!(on(&mut terminal, closing(50)), [Effect::Show]);
    assert_eq!(hold(&terminal), None);
    assert_eq!(hold_timer(&terminal), None, "its timeout goes");
}

#[test]
fn an_update_not_seen_opening_is_held() {
    let mut terminal = started();
    assert_eq!(on(&mut terminal, inside(10)), [], "never shown half");
    let open = hold(&terminal).expect("held");
    assert_eq!(open.read, 0, "counted from here");
    assert_eq!(
        hold_timer(&terminal),
        Some(open.attempt),
        "its timeout ends it"
    );
}

#[test]
fn the_timeout_ends_the_update_and_shows() {
    let mut terminal = held();
    let attempt = hold_timer(&terminal).expect("a timeout runs");
    assert_eq!(
        on(&mut terminal, Event::HoldOver(attempt)),
        [Effect::EndUpdate, Effect::Show]
    );
    assert_eq!(hold(&terminal), None);
    assert_eq!(hold_timer(&terminal), None);
}

#[test]
fn a_late_timeout_changes_nothing() {
    // Of a hold re-armed.
    let mut terminal = held();
    let first = hold_timer(&terminal).expect("a timeout runs");
    on(&mut terminal, opening(8));
    let before = terminal;
    assert_eq!(on(&mut terminal, Event::HoldOver(first)), []);
    assert_eq!(terminal, before);

    // Of a hold ended.
    on(&mut terminal, closing(8));
    let before = terminal;
    assert_eq!(on(&mut terminal, Event::HoldOver(first)), []);
    assert_eq!(terminal, before);
}

#[test]
fn a_resize_waits_for_quiet_and_the_screen_keeps_its_size_meanwhile() {
    let mut terminal = Terminal::new(START, GIVEN);
    assert_eq!(on(&mut terminal, Event::Resized(WIDE)), []);
    assert!(settle_timer(&terminal).is_some(), "the size waits");

    let mut terminal = held();
    assert_eq!(on(&mut terminal, Event::Resized(WIDE)), []);
    assert!(settle_timer(&terminal).is_some());
    assert!(hold(&terminal).is_some(), "the hold stays");
}

#[test]
fn each_resize_restarts_the_wait() {
    let mut terminal = Terminal::new(START, GIVEN);
    on(&mut terminal, Event::Resized(WIDE));
    let first = settle_timer(&terminal).expect("a wait runs");
    on(&mut terminal, Event::Resized(NARROW));
    let second = settle_timer(&terminal).expect("a wait runs");
    assert_ne!(second, first, "a new wait, counted from now");
    assert_eq!(
        on(&mut terminal, Event::Settled(second)),
        [
            Effect::Resize(NARROW),
            Effect::PtySize(NARROW),
            Effect::Show
        ],
        "the last size"
    );
}

#[test]
fn quiet_gives_the_screen_and_the_pty_the_size_together() {
    let mut terminal = Terminal::new(START, GIVEN);
    on(&mut terminal, Event::Resized(WIDE));
    let attempt = settle_timer(&terminal).expect("a wait runs");
    assert_eq!(
        on(&mut terminal, Event::Settled(attempt)),
        [Effect::Resize(WIDE), Effect::PtySize(WIDE), Effect::Show]
    );
    assert_eq!(settle_timer(&terminal), None, "the wait is over");

    // While an update is held, nothing is shown: its Show does.
    let mut terminal = held();
    on(&mut terminal, Event::Resized(WIDE));
    let attempt = settle_timer(&terminal).expect("a wait runs");
    assert_eq!(
        on(&mut terminal, Event::Settled(attempt)),
        [Effect::Resize(WIDE), Effect::PtySize(WIDE)]
    );
    assert!(hold(&terminal).is_some(), "the hold stays");
}

#[test]
fn a_size_back_before_quiet_leaves_the_screen_and_the_pty_as_they_are() {
    // The screen never stood at a size its program did not hear: rows the
    // program fills at its width have nothing to wrap into the next row.
    let mut terminal = Terminal::new(START, GIVEN);
    on(&mut terminal, Event::Resized(NARROW));
    let first = settle_timer(&terminal).expect("a wait runs");
    assert_eq!(on(&mut terminal, Event::Resized(START)), []);
    assert_eq!(settle_timer(&terminal), None, "nothing waits");
    assert_eq!(on(&mut terminal, Event::Settled(first)), [], "a late wait");
    assert_eq!(
        on(&mut terminal, Event::Resized(START)),
        [],
        "no wait for it"
    );
    assert_eq!(settle_timer(&terminal), None);
}

#[test]
fn a_late_wait_changes_nothing() {
    let mut terminal = Terminal::new(START, GIVEN);
    on(&mut terminal, Event::Resized(WIDE));
    let first = settle_timer(&terminal).expect("a wait runs");
    on(&mut terminal, Event::Resized(NARROW));
    let before = terminal;
    assert_eq!(on(&mut terminal, Event::Settled(first)), []);
    assert_eq!(terminal, before);
}

#[test]
fn an_exit_gives_the_screen_the_size_waiting_and_keeps_the_hold() {
    let mut terminal = held();
    on(&mut terminal, Event::Resized(WIDE));
    let open = hold(&terminal);
    assert_eq!(
        on(&mut terminal, Event::Exited),
        [Effect::Resize(WIDE)],
        "no PTY to wait for; an exit frees nothing"
    );
    assert_eq!(settle_timer(&terminal), None, "no PTY to tell");
    assert_eq!(hold(&terminal), open, "its timeout or the limit ends it");
    assert!(matches!(terminal, Terminal::Running { exited: true, .. }));

    let mut terminal = started();
    on(&mut terminal, Event::Resized(WIDE));
    assert_eq!(
        on(&mut terminal, Event::Exited),
        [Effect::Resize(WIDE), Effect::Show]
    );

    let mut terminal = started();
    assert_eq!(on(&mut terminal, Event::Exited), [], "no size waiting");
}

#[test]
fn after_an_exit_a_resize_shows_and_waits_for_nothing() {
    let mut terminal = Terminal::new(START, GIVEN);
    on(&mut terminal, Event::Exited);
    assert_eq!(
        on(&mut terminal, Event::Resized(WIDE)),
        [Effect::Resize(WIDE), Effect::Show]
    );
    assert_eq!(settle_timer(&terminal), None);
    assert_eq!(
        on(&mut terminal, Event::Resized(WIDE)),
        [],
        "the size it has"
    );

    let mut terminal = held();
    on(&mut terminal, Event::Exited);
    assert_eq!(
        on(&mut terminal, Event::Resized(WIDE)),
        [Effect::Resize(WIDE)],
        "nothing shown while held"
    );
    assert_eq!(settle_timer(&terminal), None);
}

/// `by` freezes the size, or no longer.
fn freeze(by: FreezeBy, on: bool) -> Event {
    Event::Freeze { by, on }
}

#[test]
fn a_frozen_size_is_only_remembered_and_the_program_hears_nothing() {
    for by in [FreezeBy::Window, FreezeBy::Gesture] {
        let mut terminal = started();
        assert_eq!(on(&mut terminal, freeze(by, true)), [], "{by:?}");
        assert_eq!(on(&mut terminal, Event::Resized(WIDE)), [], "{by:?}");
        assert_eq!(on(&mut terminal, Event::Resized(NARROW)), [], "{by:?}");
        assert_eq!(settle_timer(&terminal), None, "{by:?}: nothing waits");
    }

    // Frozen while a size waits: its wait is no longer owed.
    let mut terminal = started();
    on(&mut terminal, Event::Resized(WIDE));
    assert!(settle_timer(&terminal).is_some());
    assert_eq!(on(&mut terminal, freeze(FreezeBy::Window, true)), []);
    assert_eq!(settle_timer(&terminal), None, "the wait is dropped");
}

#[test]
fn the_last_reason_lifted_waits_for_quiet_anew_then_resizes_once() {
    let mut terminal = started();
    on(&mut terminal, freeze(FreezeBy::Window, true));
    on(&mut terminal, Event::Resized(WIDE));
    on(&mut terminal, Event::Resized(NARROW));
    assert_eq!(on(&mut terminal, freeze(FreezeBy::Window, false)), []);
    let attempt = settle_timer(&terminal).expect("the size remembered waits");
    assert_eq!(
        on(&mut terminal, Event::Settled(attempt)),
        [
            Effect::Resize(NARROW),
            Effect::PtySize(NARROW),
            Effect::Show
        ],
        "the last size, once"
    );
    assert_eq!(settle_timer(&terminal), None);
}

#[test]
fn a_lift_at_the_size_the_terminal_has_does_nothing() {
    let mut terminal = started();
    on(&mut terminal, freeze(FreezeBy::Gesture, true));
    on(&mut terminal, Event::Resized(WIDE));
    on(&mut terminal, Event::Resized(START));
    assert_eq!(on(&mut terminal, freeze(FreezeBy::Gesture, false)), []);
    assert_eq!(settle_timer(&terminal), None, "nothing to wait for");
}

#[test]
fn two_reasons_hold_until_both_are_lifted() {
    let mut terminal = started();
    on(&mut terminal, freeze(FreezeBy::Window, true));
    on(&mut terminal, freeze(FreezeBy::Gesture, true));
    on(&mut terminal, Event::Resized(WIDE));
    assert_eq!(on(&mut terminal, freeze(FreezeBy::Window, false)), []);
    assert_eq!(settle_timer(&terminal), None, "the gesture still holds");
    on(&mut terminal, Event::Resized(NARROW));
    assert_eq!(settle_timer(&terminal), None, "the gesture still holds");
    assert_eq!(on(&mut terminal, freeze(FreezeBy::Gesture, false)), []);
    let attempt = settle_timer(&terminal).expect("both lifted");
    assert_eq!(
        on(&mut terminal, Event::Settled(attempt)),
        [
            Effect::Resize(NARROW),
            Effect::PtySize(NARROW),
            Effect::Show
        ]
    );
}

#[test]
fn the_same_reason_again_or_one_not_given_lifted_changes_nothing() {
    let mut terminal = started();
    on(&mut terminal, freeze(FreezeBy::Window, true));
    on(&mut terminal, Event::Resized(WIDE));
    let before = terminal;
    assert_eq!(on(&mut terminal, freeze(FreezeBy::Window, true)), []);
    assert_eq!(terminal, before, "frozen once");
    assert_eq!(on(&mut terminal, freeze(FreezeBy::Gesture, false)), []);
    assert_eq!(terminal, before, "the gesture never froze it");
    assert_eq!(settle_timer(&terminal), None, "the window still holds");

    // Nothing frozen: a lift leaves the wait running as it runs.
    let mut terminal = started();
    on(&mut terminal, Event::Resized(WIDE));
    let before = terminal;
    assert_eq!(on(&mut terminal, freeze(FreezeBy::Window, false)), []);
    assert_eq!(terminal, before, "the wait goes on, not anew");
}

#[test]
fn a_wait_s_timer_that_fires_while_frozen_changes_nothing() {
    let mut terminal = started();
    on(&mut terminal, Event::Resized(WIDE));
    let first = settle_timer(&terminal).expect("a wait runs");
    on(&mut terminal, freeze(FreezeBy::Window, true));
    let before = terminal;
    assert_eq!(on(&mut terminal, Event::Settled(first)), [], "frozen");
    assert_eq!(terminal, before);
    on(&mut terminal, freeze(FreezeBy::Window, false));
    let second = settle_timer(&terminal).expect("the lift's own wait");
    assert_ne!(second, first, "a new wait, counted from the lift");
    assert_eq!(on(&mut terminal, Event::Settled(first)), [], "a late one");
    assert_eq!(
        on(&mut terminal, Event::Settled(second)),
        [Effect::Resize(WIDE), Effect::PtySize(WIDE), Effect::Show]
    );
}

#[test]
fn an_exited_terminal_holds_too_and_takes_the_size_at_once_on_the_lift() {
    let mut terminal = started();
    on(&mut terminal, Event::Exited);
    on(&mut terminal, freeze(FreezeBy::Gesture, true));
    assert_eq!(on(&mut terminal, Event::Resized(WIDE)), [], "held");
    assert_eq!(settle_timer(&terminal), None, "no PTY to wait for");
    assert_eq!(
        on(&mut terminal, freeze(FreezeBy::Gesture, false)),
        [Effect::Resize(WIDE), Effect::Show],
        "at once: no PTY to tell"
    );
    assert_eq!(settle_timer(&terminal), None);

    // While an update is held, nothing is shown: its Show does.
    let mut terminal = held();
    on(&mut terminal, Event::Exited);
    on(&mut terminal, freeze(FreezeBy::Window, true));
    on(&mut terminal, Event::Resized(WIDE));
    assert_eq!(
        on(&mut terminal, freeze(FreezeBy::Window, false)),
        [Effect::Resize(WIDE)]
    );
}

#[test]
fn an_exit_while_frozen_keeps_the_size_remembered() {
    let mut terminal = started();
    on(&mut terminal, freeze(FreezeBy::Window, true));
    on(&mut terminal, Event::Resized(WIDE));
    assert_eq!(on(&mut terminal, Event::Exited), [], "no resize while held");
    assert!(matches!(terminal, Terminal::Running { exited: true, .. }));
    assert_eq!(settle_timer(&terminal), None, "no PTY to wait for");
    assert_eq!(
        on(&mut terminal, freeze(FreezeBy::Window, false)),
        [Effect::Resize(WIDE), Effect::Show],
        "the size remembered, at once"
    );
}

#[test]
fn a_second_exit_changes_nothing() {
    let mut terminal = Terminal::new(START, GIVEN);
    on(&mut terminal, Event::Exited);
    let before = terminal;
    assert_eq!(on(&mut terminal, Event::Exited), []);
    assert_eq!(terminal, before);
}

#[test]
fn the_lifecycle_s_release_and_its_page_life_s_end_are_the_two_ways_out() {
    for way in [Event::Release, Event::PageGone] {
        for exited in [false, true] {
            let mut terminal = held();
            on(&mut terminal, Event::Resized(WIDE));
            if exited {
                on(&mut terminal, Event::Exited);
            }
            assert_eq!(on(&mut terminal, way), [Effect::Free], "{way:?}");
            assert_eq!(terminal, Terminal::Released, "{way:?}");
        }
    }
}

#[test]
fn a_released_terminal_takes_no_event() {
    let mut terminal = held();
    let open = hold_timer(&terminal).expect("a timeout runs");
    on(&mut terminal, Event::Release);
    for event in [
        output(1),
        opening(1),
        inside(1),
        closing(1),
        Event::HoldOver(open),
        Event::Resized(WIDE),
        Event::Settled(open),
        freeze(FreezeBy::Window, true),
        Event::Exited,
        Event::Release,
        Event::PageGone,
        Event::Copy,
    ] {
        assert_eq!(on(&mut terminal, event), [], "{event:?}");
        assert_eq!(terminal, Terminal::Released, "{event:?}");
    }
}

#[test]
fn whether_an_update_is_held_is_the_terminal_s_fact() {
    let mut terminal = Terminal::new(START, GIVEN);
    assert!(!terminal.holds());
    on(&mut terminal, opening(10));
    assert!(terminal.holds());
    on(&mut terminal, closing(10));
    assert!(!terminal.holds());
}

#[test]
fn a_copy_with_no_update_held_is_read_at_once() {
    let mut terminal = started();
    assert_eq!(on(&mut terminal, Event::Copy), [Effect::Copy]);
    assert_eq!(on(&mut terminal, output(5)), [Effect::Show], "and once");
}

#[test]
fn a_copy_waits_for_the_held_update_to_be_shown() {
    let mut terminal = held();
    assert_eq!(on(&mut terminal, Event::Copy), [], "never half an update");
    assert_eq!(on(&mut terminal, Event::Copy), [], "one read for both");
    assert_eq!(on(&mut terminal, inside(100)), []);
    assert_eq!(on(&mut terminal, Event::Resized(WIDE)), []);
    assert_eq!(
        on(&mut terminal, closing(10)),
        [Effect::Show, Effect::Copy],
        "right after the update's show"
    );
    assert_eq!(on(&mut terminal, output(5)), [Effect::Show], "and once");
    // An update ended by its timeout.
    on(&mut terminal, opening(10));
    on(&mut terminal, Event::Copy);
    let open = hold_timer(&terminal).expect("a timeout runs");
    assert_eq!(
        on(&mut terminal, Event::HoldOver(open)),
        [Effect::EndUpdate, Effect::Show, Effect::Copy]
    );
}

#[test]
fn a_copy_waiting_is_read_once_the_limit_shows_the_update() {
    let mut terminal = held();
    on(&mut terminal, Event::Copy);
    // The limit, reached by a piece that opens a new update: what stands
    // is shown, and held anew.
    assert_eq!(
        on(&mut terminal, opening(HOLD_BYTES)),
        [Effect::Show, Effect::Copy]
    );
    assert!(terminal.holds());
    assert_eq!(on(&mut terminal, closing(1)), [Effect::Show]);
}

#[test]
fn a_terminal_released_before_its_update_is_shown_copies_nothing() {
    let mut terminal = held();
    on(&mut terminal, Event::Copy);
    on(&mut terminal, Event::Exited);
    assert_eq!(on(&mut terminal, Event::Release), [Effect::Free]);
}

#[test]
fn work_owes_the_hold_and_the_wait_and_nothing_once_released() {
    let mut terminal = started();
    assert_eq!(
        work(&terminal),
        Owed::nothing(),
        "nothing held or waited for"
    );
    on(&mut terminal, opening(1));
    on(&mut terminal, Event::Resized(WIDE));
    let open = hold(&terminal).expect("held").attempt;
    let waited = settle_timer(&terminal).expect("a wait runs");
    assert_eq!(
        work(&terminal),
        Owed::nothing()
            .after(GIVEN.hold, Event::HoldOver(open))
            .after(GIVEN.settle, Event::Settled(waited))
    );
    on(&mut terminal, Event::Release);
    assert_eq!(work(&terminal), Owed::nothing());
}

#[test]
fn setup_gives_the_grid_the_history_the_palette_and_the_panes_options() {
    let colour = |n: u8| Rgba {
        r: n,
        g: n,
        b: n,
        a: 255,
    };
    let theme = TerminalTheme {
        foreground: colour(1),
        background: colour(2),
        cursor: colour(3),
        selection: colour(5),
        found: colour(6),
        found_current: colour(7),
        scrollbar: colour(8),
        ansi: std::array::from_fn(|i| colour(10 + i as u8)),
    };
    assert_eq!(
        setup(WIDE, 10_000, &theme),
        Setup {
            cols: 120,
            rows: 40,
            scrollback: 10_000,
            palette: theme.palette(),
            new_line_mode: true,
            cursor_blink: true,
        }
    );
}

#[test]
fn the_programs_first_bytes_say_it_is_launched_once_before_what_they_ask() {
    let mut terminal = Terminal::new(START, GIVEN);
    assert_eq!(on(&mut terminal, output(0)), [Effect::Show], "no bytes yet");
    assert_eq!(on(&mut terminal, output(5)), [Effect::Spoke, Effect::Show]);
    assert_eq!(on(&mut terminal, output(5)), [Effect::Show], "once");
    // Its first bytes the start of an update held: launched all the same.
    let mut terminal = Terminal::new(START, GIVEN);
    assert_eq!(on(&mut terminal, inside(10)), [Effect::Spoke]);
    assert_eq!(on(&mut terminal, closing(10)), [Effect::Show]);
}

#[test]
fn the_decks_input_waits_for_the_program_to_read_input_and_the_persons_never_does() {
    let mut terminal = Terminal::new(START, GIVEN);
    assert_eq!(
        work(&terminal),
        Owed::nothing().after(GIVEN.input, Event::Ready),
        "the wait runs from the open"
    );
    let deck = Event::Input(Writer::Deck);
    let person = Event::Input(Writer::Person);
    assert_eq!(on(&mut terminal, deck), [Effect::Hold]);
    assert_eq!(on(&mut terminal, person), [Effect::Write]);
    assert_eq!(on(&mut terminal, deck), [Effect::Hold]);
    assert_eq!(on(&mut terminal, Event::Ready), [Effect::WriteHeld]);
    assert_eq!(work(&terminal), Owed::nothing(), "the wait is over");
    assert_eq!(on(&mut terminal, deck), [Effect::Write]);
    assert_eq!(on(&mut terminal, Event::Ready), [], "a late timer");
    on(&mut terminal, Event::Release);
    assert_eq!(on(&mut terminal, person), [], "nothing once released");
}
