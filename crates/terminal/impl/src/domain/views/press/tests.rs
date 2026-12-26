//! What the pointer does in a view, on the views' machine alone: what lies
//! under the pointer is given as the feeder reads it.

use keepdeck_fsm::Work;
use keepdeck_lifecycle_api::SessionId;
use keepdeck_vt::{LineNo, Mods, MouseAction, MouseButton, MouseEvent};

use super::super::*;
use crate::domain::copies::rectangle;
use crate::domain::display::{DrawnThumb, FrameSource};
use crate::domain::frame::TextPoint;
use crate::domain::jumps::{self, Refusal};
use crate::domain::layout::Measure;
use crate::domain::links::{Found, Link, LinkKind};
use crate::domain::pointer::{Action, Button, CursorKind, Hit, Pointer, TextHit};
use crate::domain::screen_for_tests;
use crate::domain::selection::{Kind, Unit, Word, LINE_END};
use crate::domain::theme::Rgba;
use crate::domain::under::LinkTold;

const SIZE: Grid = Grid { cols: 80, rows: 24 };
const V: ViewId = ViewId(1);
/// 8 × 10 px cells at 2×: a cell 4 points wide, a row 5 tall — the grid
/// 320 × 120 points.
const METRICS: Metrics = Metrics {
    cell: CellMetrics {
        width: 8,
        height: 10,
    },
    scale: 2.0,
};
const ROW_PT: f64 = 5.0;
/// The lower half of the grid: from 60 points down to 120.
const THUMB: Thumb = Thumb {
    top: 0.5,
    height: 0.5,
    shown: true,
    color: Rgba {
        r: 1,
        g: 2,
        b: 3,
        a: 255,
    },
};

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

/// A hole that holds `grid` exactly on [`METRICS`]' cells, beside the
/// track of a scrollbar of `style`.
fn hole(grid: Grid, style: ScrollerStyle) -> Measure {
    let cell = |px: u32| f64::from(px) / METRICS.scale;
    Measure::Rect {
        width: f64::from(grid.cols) * cell(METRICS.cell.width) + style.track(),
        height: f64::from(grid.rows) * cell(METRICS.cell.height),
    }
}

/// The reports asked for written, each press of them told to the views.
fn written(views: &mut Views, effects: &[Effect]) {
    for effect in effects {
        if let Effect::Report {
            press: Some((view, button)),
            ..
        } = *effect
        {
            assert!(on(views, Event::Heard { view, button }).is_empty());
        }
    }
}

/// The layout lists `listed`, each view in a hole that holds its size
/// beside a scrollbar of `style`, taking input.
fn laid(style: ScrollerStyle, listed: Vec<(ViewId, Grid)>) -> Event {
    Event::Laid(
        listed
            .into_iter()
            .map(|(view, grid)| Listed {
                view,
                measure: hole(grid, style),
                input: true,
            })
            .collect(),
    )
}

fn on(views: &mut Views, event: Event) -> Vec<Effect> {
    let Next { state, effects } = update(views, event);
    if let Some(state) = state {
        *views = state;
    }
    effects
}

/// Every draw asked for answered at the bottom, owing nothing, its thumb
/// at [`THUMB`].
fn seat(views: &mut Views, effects: &[Effect]) {
    seat_with(views, effects, Some(THUMB));
}

/// Every draw asked for answered at the bottom, owing nothing, its thumb
/// at `thumb`.
fn seat_with(views: &mut Views, effects: &[Effect], thumb: Option<Thumb>) {
    for effect in effects {
        if let Effect::Draw(draw) = effect {
            on(
                views,
                Event::Seated {
                    view: draw.view,
                    attempt: draw.attempt,
                    position: Position::Follow,
                    used: draw.by,
                    caret: None,
                    thumb,
                },
            );
        }
    }
}

/// `V` shown at `SIZE`, at the bottom, its scrollbar in `style`.
fn shown(style: ScrollerStyle) -> Views {
    let mut views = Views::new(SIZE, BLINK);
    on(&mut views, Event::Metrics(METRICS));
    on(&mut views, Event::Scroller(style));
    let effects = on(&mut views, laid(style, vec![(V, SIZE)]));
    seat(&mut views, &effects);
    views
}

fn legacy() -> Views {
    shown(ScrollerStyle::Legacy)
}

fn point(line: u64, col: u32) -> TextPoint {
    TextPoint {
        line: LineNo(line),
        col,
    }
}

fn unit(line: u64, start: u32, end: u32) -> Unit {
    Unit {
        start: point(line, start),
        end: point(line, end),
    }
}

/// Text under the pointer at `line`, `col`: the word `col..col + 3`, the
/// whole line, a drag `beyond` lines a tick past the view.
fn text(line: u64, col: u32, beyond: i32) -> TextHit {
    TextHit {
        point: point(line, col),
        row: unit(line, 0, LINE_END),
        beyond,
        word: Some(Word {
            unit: unit(line, col, col + 3),
            blank: false,
        }),
        line: Some(unit(line, 0, LINE_END)),
    }
}

/// The pointer at `x`, `y` points: `button` did `action`, `clicks` in a
/// row, `mods` held.
fn press(action: Action, button: Button, clicks: u32, mods: Mods, x: f64, y: f64) -> Pointer {
    Pointer {
        at: CssPoint { x, y },
        button,
        action,
        clicks,
        mods,
    }
}

/// `pointer` over `V`, over `text`, the program hearing the mouse or not;
/// a press sees the thumb at [`THUMB`], the view at the bottom.
fn over(pointer: Pointer, text: Option<TextHit>, tracking: bool) -> Event {
    over_with(pointer, text, tracking, Some(THUMB))
}

/// The same, the frame on screen with its thumb at `thumb`, or with none.
fn over_with(
    pointer: Pointer,
    text: Option<TextHit>,
    tracking: bool,
    thumb: Option<Thumb>,
) -> Event {
    let thumb = thumb.filter(|_| pointer.action == Action::Down);
    Event::Pointer {
        view: V,
        pointer,
        hit: Box::new(Hit { text, link: None }),
        tracking,
        thumb: thumb.is_some(),
        seen: thumb.map(|thumb| Seen {
            thumb,
            position: Position::Follow,
        }),
    }
}

const NONE: Mods = Mods {
    shift: false,
    alt: false,
    ctrl: false,
    meta: false,
};
const SHIFT: Mods = Mods {
    shift: true,
    ..NONE
};
const ALT: Mods = Mods { alt: true, ..NONE };

fn down(clicks: u32, mods: Mods, at: TextHit) -> Event {
    over(
        press(Action::Down, Button::Left, clicks, mods, 10.0, 10.0),
        Some(at),
        false,
    )
}

fn drag(at: TextHit) -> Event {
    over(
        press(Action::Move, Button::Left, 0, NONE, 10.0, 10.0),
        Some(at),
        false,
    )
}

fn up(mods: Mods, at: TextHit) -> Event {
    over(
        press(Action::Up, Button::Left, 0, mods, 10.0, 10.0),
        Some(at),
        false,
    )
}

/// How `V` is drawn whole.
fn draw_of(effects: &[Effect]) -> Draw {
    effects
        .iter()
        .find_map(|effect| match effect {
            Effect::Draw(draw) => Some(draw.clone()),
            _ => None,
        })
        .unwrap_or_else(|| panic!("a draw: {effects:?}"))
}

/// How `V`'s frame on screen is drawn again, `V` not drawn whole.
fn refresh_of(effects: &[Effect]) -> Draw {
    let whole = effects
        .iter()
        .any(|effect| matches!(effect, Effect::Draw(_)));
    assert!(!whole, "the view stands: {effects:?}");
    effects
        .iter()
        .find_map(|effect| match effect {
            Effect::Refresh(draw) => Some(draw.clone()),
            _ => None,
        })
        .unwrap_or_else(|| panic!("a refresh: {effects:?}"))
}

fn selected(effects: &[Effect]) -> Option<bool> {
    effects.iter().find_map(|effect| match effect {
        Effect::Selected { has, .. } => Some(*has),
        _ => None,
    })
}

fn hovered(effects: &[Effect]) -> Option<Hover> {
    effects.iter().find_map(|effect| match effect {
        Effect::Hovered { hover, .. } => Some(*hover),
        _ => None,
    })
}

/// The selection `V` draws over the rows it shows: its kind, shape and
/// points.
fn drawn_selection(effects: &[Effect]) -> Option<Highlight> {
    refresh_of(effects)
        .highlights
        .into_iter()
        .find(|highlight| highlight.kind == HighlightKind::Selection)
}

fn selection_of(views: &Views) -> Option<Selection> {
    views.rows.get(&V).and_then(|row| row.selection)
}

/// The timer `views` owes that `pick` names, its delay and its attempt.
fn timer(views: &Views, pick: impl Fn(&Event) -> Option<Attempt>) -> Option<(Duration, Attempt)> {
    work(views).into_iter().find_map(|work| match work {
        Work::After(after, event) => pick(&event).map(|attempt| (after, attempt)),
        Work::Run(_) => None,
    })
}

fn dragging(event: &Event) -> Option<Attempt> {
    match event {
        Event::Dragging { view: V, attempt } => Some(*attempt),
        _ => None,
    }
}

fn lapsed(event: &Event) -> Option<Attempt> {
    match event {
        Event::Lapsed { view: V, attempt } => Some(*attempt),
        _ => None,
    }
}

fn faded(event: &Event) -> Option<Attempt> {
    match event {
        Event::Faded { view: V, attempt } => Some(*attempt),
        _ => None,
    }
}

// ---- selecting ----

#[test]
fn a_click_starts_a_selection_that_selects_nothing_until_a_drag() {
    let mut views = legacy();
    let effects = on(&mut views, down(1, NONE, text(3, 5, 0)));
    assert_eq!(selected(&effects), None, "nothing selected yet");
    let effects = on(&mut views, drag(text(4, 2, 0)));
    assert_eq!(selected(&effects), Some(true));
    let highlight = drawn_selection(&effects).expect("drawn");
    assert_eq!(
        (highlight.start, highlight.end, highlight.shape),
        (point(3, 5), point(4, 2), Shape::Linear)
    );
    // Released, it stays.
    let effects = on(&mut views, up(NONE, text(4, 2, 0)));
    assert_eq!(selected(&effects), None);
    assert!(selection_of(&views).is_some_and(|selection| selection.has()));
}

#[test]
fn a_double_click_takes_the_word_and_a_triple_one_the_line_and_a_drag_snaps() {
    let mut views = legacy();
    on(&mut views, down(1, NONE, text(3, 5, 0)));
    let effects = on(&mut views, down(2, NONE, text(3, 5, 0)));
    assert_eq!(selected(&effects), Some(true));
    assert_eq!(
        selection_of(&views).map(|s| s.range()),
        Some((point(3, 5), point(3, 8)))
    );
    // A drag takes whole words.
    on(&mut views, drag(text(5, 1, 0)));
    assert_eq!(
        selection_of(&views).map(|s| s.range()),
        Some((point(3, 5), point(5, 4)))
    );
    let effects = on(&mut views, down(3, NONE, text(7, 2, 0)));
    assert_eq!(selected(&effects), None, "it still selects");
    let lines = selection_of(&views).expect("a selection");
    assert_eq!(lines.kind, Kind::Lines);
    assert_eq!(lines.range(), (point(7, 0), point(7, LINE_END)));
}

#[test]
fn option_selects_a_rectangle_which_keeps_its_column_past_the_view() {
    let mut views = legacy();
    on(&mut views, down(1, ALT, text(3, 5, 0)));
    let effects = on(&mut views, drag(text(6, 9, 2)));
    let highlight = drawn_selection(&effects).expect("drawn");
    assert_eq!(
        (highlight.start, highlight.end, highlight.shape),
        (point(3, 5), point(6, 9), Shape::Rect)
    );
    // A run past the view's bottom takes the edge row to its end.
    let mut views = legacy();
    on(&mut views, down(1, NONE, text(3, 5, 0)));
    on(&mut views, drag(text(6, 9, 2)));
    assert_eq!(
        selection_of(&views).map(|s| s.range().1),
        Some(point(6, LINE_END))
    );
}

/// The right edge of a row its line goes on from and the start of the next
/// row are one place in the line, and two in the view.
#[test]
fn a_rectangle_from_the_right_edge_of_a_wrapped_row_keeps_that_row_and_column() {
    let line = "0123456789".repeat(16);
    let mut em = screen_for_tests::screen(80, 24, line.as_bytes());
    let upper = |col| TextHit {
        row: unit(0, 0, 80),
        ..text(0, col, 0)
    };
    let lower_start = TextHit {
        row: unit(0, 80, LINE_END),
        ..text(0, 80, 0)
    };
    let mut views = legacy();
    on(&mut views, down(1, ALT, upper(80)));
    on(&mut views, drag(upper(10)));
    let (rect, width) = selection(&views, V).expect("something in it");
    let corners = rect.corners().expect("a rectangle");
    let clip = rectangle::one_line(&mut em, corners, width, 1_000).expect("the line is held");
    assert_eq!(clip.expect("some text").text, &line[10..80]);

    // Where it began in the line, but on the row below: both rows whole, not
    // a click.
    on(&mut views, drag(lower_start));
    assert!(selection(&views, V).is_some(), "something in it");
    let effects = on(&mut views, up(ALT, lower_start));
    let walks = |effect: &Effect| matches!(effect, Effect::Cursor(_));
    assert!(!effects.iter().any(walks), "{effects:?}");
    let before = selection_of(&views);
    let right = press(Action::Down, Button::Right, 1, NONE, 160.0, 0.0);
    on(&mut views, over(right, Some(upper(40)), false));
    assert_eq!(selection_of(&views), before, "it holds the pointer");
}

#[test]
fn shift_moves_the_selection_s_end_and_bypasses_the_program_s_mouse() {
    let mut views = legacy();
    on(&mut views, down(1, NONE, text(3, 5, 0)));
    on(&mut views, up(NONE, text(3, 5, 0)));
    let effects = on(&mut views, down(1, SHIFT, text(5, 2, 0)));
    assert_eq!(selected(&effects), Some(true));
    assert_eq!(
        selection_of(&views).map(|s| s.range()),
        Some((point(3, 5), point(5, 2)))
    );
    // With the program hearing the mouse, Shift starts a new one.
    let tracked = over(
        press(Action::Down, Button::Left, 1, SHIFT, 10.0, 10.0),
        Some(text(8, 1, 0)),
        true,
    );
    let effects = on(&mut views, tracked);
    assert!(!effects
        .iter()
        .any(|effect| matches!(effect, Effect::Report { .. })));
    assert_eq!(
        selection_of(&views).map(|s| s.range()),
        Some((point(8, 1), point(8, 1)))
    );
}

#[test]
fn the_right_button_takes_the_word_unless_the_selection_holds_it_or_it_is_spaces() {
    let right = |at: TextHit, tracking| {
        over(
            press(Action::Down, Button::Right, 1, NONE, 10.0, 10.0),
            Some(at),
            tracking,
        )
    };
    let mut views = legacy();
    on(&mut views, right(text(3, 5, 0), false));
    assert_eq!(
        selection_of(&views).map(|s| s.range()),
        Some((point(3, 5), point(3, 8)))
    );
    // Inside the selection: it stays.
    on(&mut views, right(text(3, 6, 0), false));
    assert_eq!(
        selection_of(&views).map(|s| s.range()),
        Some((point(3, 5), point(3, 8)))
    );
    // Spaces: nothing.
    let mut blank = text(9, 0, 0);
    blank.word = Some(Word {
        unit: unit(9, 0, 4),
        blank: true,
    });
    on(&mut views, right(blank, false));
    assert_eq!(selection_of(&views).map(|s| s.range().0), Some(point(3, 5)));
    // The program hearing the mouse: it hears it instead.
    let mut views = legacy();
    let effects = on(&mut views, right(text(3, 5, 0), true));
    assert_eq!(selection_of(&views), None);
    assert!(
        matches!(effects[..], [Effect::Report { .. }, Effect::Hovered { .. }]),
        "{effects:?}"
    );
}

#[test]
fn select_all_selects_the_buffer() {
    let mut views = legacy();
    let effects = on(
        &mut views,
        Event::SelectAll {
            view: V,
            first: LineNo(2),
            last: LineNo(40),
        },
    );
    assert_eq!(selected(&effects), Some(true));
    assert_eq!(
        selection_of(&views).map(|s| s.range()),
        Some((point(2, 0), point(40, LINE_END)))
    );
}

// ---- a drag past the view ----

#[test]
fn a_drag_past_the_view_scrolls_it_each_tick_until_the_release() {
    let mut views = legacy();
    on(&mut views, down(1, NONE, text(3, 5, 0)));
    assert_eq!(work(&views), Owed::nothing());
    on(&mut views, drag(text(26, 0, 3)));
    let (after, attempt) = timer(&views, dragging).expect("a tick owed");
    assert_eq!(after, DRAG_TICK);
    // Moves past it keep the tick's time.
    on(&mut views, drag(text(26, 0, 5)));
    assert_eq!(timer(&views, dragging), Some((DRAG_TICK, attempt)));
    let effects = on(&mut views, Event::Dragging { view: V, attempt });
    assert_eq!(draw_of(&effects).by, 5.0 * ROW_PT, "five lines down");
    assert!(
        matches!(effects.last(), Some(Effect::Hit { view: V, .. })),
        "read again where it stands: {effects:?}"
    );
    let next = timer(&views, dragging).expect("its next tick");
    assert_ne!(next.1, attempt);
    on(&mut views, up(NONE, text(26, 0, 5)));
    assert_eq!(timer(&views, dragging), None, "a release stops it");
    // A late tick does nothing.
    let late = Event::Dragging {
        view: V,
        attempt: next.1,
    };
    assert!(on(&mut views, late).is_empty());
}

// ---- what clears it ----

/// `V` with lines 3 to 5 selected.
fn selecting() -> Views {
    let mut views = legacy();
    on(&mut views, down(1, NONE, text(3, 0, 0)));
    on(&mut views, drag(text(5, 2, 0)));
    on(&mut views, up(NONE, text(5, 2, 0)));
    views
}

#[test]
fn the_person_s_input_clears_the_selection_and_the_deck_s_does_not() {
    let mut views = selecting();
    assert!(on(&mut views, Event::Wrote(Writer::Deck)).is_empty());
    let effects = on(&mut views, Event::Wrote(Writer::Person));
    assert_eq!(selected(&effects), Some(false));
    assert!(draw_of(&effects).highlights.is_empty());
}

#[test]
fn a_resize_keeps_the_selection_and_a_copy_reads_it_at_the_new_width() {
    let mut views = selecting();
    let narrow = Grid { cols: 40, rows: 24 };
    on(&mut views, laid(ScrollerStyle::Legacy, vec![(V, narrow)]));
    assert_eq!(
        selection_of(&views).map(|s| s.range()),
        Some((point(3, 0), point(5, 2)))
    );
    assert_eq!(selection(&views, V).map(|(_, width)| width), Some(40));
}

#[test]
fn a_switch_of_the_screens_clears_it_and_eviction_moves_or_drops_it() {
    let buffer = |alt, first| Event::Buffer {
        alt,
        history: History {
            first: LineNo(first),
            live: LineNo(first),
            wipes: 0,
            lost: false,
        },
        shifts: Vec::new(),
        at: Duration::ZERO,
    };
    let mut views = selecting();
    on(&mut views, buffer(false, 0));
    on(&mut views, buffer(false, 4));
    assert_eq!(
        selection_of(&views).map(|s| s.range()),
        Some((point(4, 0), point(5, 2)))
    );
    let effects = on(&mut views, buffer(false, 6));
    assert_eq!(selected(&effects), Some(false));
    let mut views = selecting();
    on(&mut views, buffer(false, 0));
    let effects = on(&mut views, buffer(true, 0));
    assert_eq!(selected(&effects), Some(false));
    // The screen's change that comes next draws it.
    assert!(!effects
        .iter()
        .any(|effect| matches!(effect, Effect::Draw(_))));
}

// ---- the program's mouse ----

#[test]
fn the_program_hears_the_pointer_at_its_cell_unless_shift_is_held() {
    let mut views = legacy();
    // 10, 10 points: cell 2 of row 2.
    let tracked = |action, button, mods| {
        over(
            press(action, button, 1, mods, 10.0, 10.0),
            Some(text(3, 2, 0)),
            true,
        )
    };
    let effects = on(&mut views, tracked(Action::Down, Button::Left, NONE));
    assert_eq!(
        effects[..1],
        [Effect::Report {
            event: MouseEvent {
                col: 2,
                row: 2,
                x: 10,
                y: 10,
                button: MouseButton::Left,
                action: MouseAction::Down,
                mods: NONE,
            },
            press: Some((V, Button::Left)),
        }]
    );
    written(&mut views, &effects);
    // Its cursor turns the default one as it hears it.
    assert_eq!(
        effects[1],
        Effect::Hovered {
            view: V,
            hover: Hover {
                cursor: CursorKind::Default,
                link: false,
            },
        }
    );
    assert_eq!(selection_of(&views), None);
    let effects = on(&mut views, tracked(Action::Move, Button::None, NONE));
    assert!(matches!(effects[..], [Effect::Report { .. }]), "{effects:?}");
    let effects = on(&mut views, tracked(Action::Up, Button::Left, NONE));
    assert!(matches!(effects[..], [Effect::Report { .. }]), "{effects:?}");
    // Not with Shift, nor while it does not track the mouse.
    let effects = on(&mut views, tracked(Action::Move, Button::None, SHIFT));
    assert!(!effects
        .iter()
        .any(|effect| matches!(effect, Effect::Report { .. })));
    let effects = on(&mut views, down(1, NONE, text(3, 2, 0)));
    assert!(!effects
        .iter()
        .any(|effect| matches!(effect, Effect::Report { .. })));
}

// ---- Option+click ----

fn cursor_moved(effects: &[Effect]) -> bool {
    effects
        .iter()
        .any(|effect| matches!(effect, Effect::Cursor(GridPoint { col: 2, row: 2 })))
}

#[test]
fn an_option_click_walks_the_cursor_to_its_cell_before_its_time_is_over() {
    let mut views = legacy();
    on(&mut views, down(1, ALT, text(3, 2, 0)));
    let (after, _) = timer(&views, lapsed).expect("its time owed");
    assert_eq!(after, ALT_CLICK);
    assert!(cursor_moved(&on(&mut views, up(ALT, text(3, 2, 0)))));
    // After its time: nothing.
    on(&mut views, down(1, ALT, text(3, 2, 0)));
    let (_, attempt) = timer(&views, lapsed).expect("its time owed");
    on(&mut views, Event::Lapsed { view: V, attempt });
    assert!(!cursor_moved(&on(&mut views, up(ALT, text(3, 2, 0)))));
    // After a drag that selects more than a cell: nothing.
    on(&mut views, down(1, ALT, text(3, 2, 0)));
    on(&mut views, drag(text(4, 7, 0)));
    assert!(!cursor_moved(&on(&mut views, up(ALT, text(4, 7, 0)))));
    // Option let go first: nothing.
    on(&mut views, down(1, ALT, text(3, 2, 0)));
    assert!(!cursor_moved(&on(&mut views, up(NONE, text(3, 2, 0)))));
}

#[test]
fn an_option_click_moves_no_cursor_while_the_view_is_scrolled_or_the_program_hears_the_mouse() {
    let mut views = legacy();
    on(
        &mut views,
        Event::Scrolled {
            view: V,
            by: 10.0,
            at: ms(1),
        },
    );
    on(&mut views, down(1, ALT, text(3, 2, 0)));
    assert!(!cursor_moved(&on(&mut views, up(ALT, text(3, 2, 0)))));
    let mut views = legacy();
    let shifted = Mods { alt: true, ..SHIFT };
    let tracked = |action| {
        over(
            press(action, Button::Left, 1, shifted, 10.0, 10.0),
            Some(text(3, 2, 0)),
            true,
        )
    };
    on(&mut views, tracked(Action::Down));
    assert!(!cursor_moved(&on(&mut views, tracked(Action::Up))));
}

// ---- the link and the cursor ----

fn hover(views: &mut Views, mods: Mods, x: f64, link: bool, tracking: bool) -> Vec<Effect> {
    let found = Found {
        start: point(3, 4),
        end: point(3, 9),
        link: Link {
            kind: LinkKind::Url,
            target: "https://x.dev".into(),
        },
    };
    on(
        views,
        Event::Pointer {
            view: V,
            pointer: press(Action::Move, Button::None, 0, mods, x, 10.0),
            hit: Box::new(Hit {
                text: Some(text(3, 5, 0)),
                link: link.then_some(found),
            }),
            tracking,
            thumb: false,
            seen: None,
        },
    )
}

#[test]
fn the_link_under_the_pointer_is_underlined_and_shows_a_pointer() {
    let mut views = legacy();
    let effects = hover(&mut views, NONE, 10.0, true, false);
    assert_eq!(
        hovered(&effects),
        Some(Hover {
            cursor: CursorKind::Pointer,
            link: true,
        })
    );
    let underline = refresh_of(&effects).highlights;
    assert_eq!(underline.len(), 1);
    assert_eq!(
        (underline[0].kind, underline[0].start, underline[0].end),
        (HighlightKind::Link, point(3, 4), point(3, 9))
    );
    // Off it: the text's cursor, nothing underlined.
    let effects = hover(&mut views, NONE, 10.0, false, false);
    assert_eq!(hovered(&effects), Some(Hover::default()));
    assert!(refresh_of(&effects).highlights.is_empty());
    // The same again tells nothing.
    assert!(hover(&mut views, NONE, 10.0, false, false).is_empty());
}

#[test]
fn the_cursor_is_the_default_one_for_the_program_s_mouse_and_a_crosshair_with_option_in_focus() {
    let mut views = legacy();
    let cursor = |effects: &[Effect]| hovered(effects).map(|hover| hover.cursor);
    assert_eq!(
        cursor(&hover(&mut views, NONE, 10.0, false, true)),
        Some(CursorKind::Default)
    );
    // Option over a view without the focus: the text's.
    assert_eq!(
        cursor(&hover(&mut views, ALT, 10.0, false, false)),
        Some(CursorKind::Text)
    );
    on(&mut views, Event::Focus { view: V, on: true });
    assert_eq!(
        cursor(&hover(&mut views, ALT, 10.0, false, false)),
        Some(CursorKind::Crosshair)
    );
    // Over the track beside the grid: the default one, no link.
    let effects = hover(&mut views, NONE, 325.0, true, false);
    assert_eq!(
        hovered(&effects),
        Some(Hover {
            cursor: CursorKind::Default,
            link: false,
        })
    );
}

/// A click's link read past the frame opens only as the very one [`hover`] had
/// underlined: no other address, and no other cells. One seen whole needs no
/// link under the pointer.
#[test]
fn a_link_not_seen_whole_opens_only_as_the_one_underlined_under_the_pointer() {
    let click = opening::ClickId(7);
    let (address, other) = ("https://x.dev", "https://y.dev");
    let cases = [
        ("the same", true, address, (4, 9), false, true),
        ("none underlined", false, address, (4, 9), false, false),
        ("another address", true, other, (4, 9), false, false),
        ("another start", true, address, (3, 9), false, false),
        ("another end", true, address, (4, 10), false, false),
        ("whole, none underlined", false, address, (4, 9), true, true),
    ];
    for (what, underlined, target, (start, end), whole, opens) in cases {
        let mut views = legacy();
        hover(&mut views, NONE, 10.0, underlined, false);
        let shown = views.draw_of(V, &views.rows[&V]).link;
        let view = V;
        on(&mut views, Event::Clicked { view, click, shown });
        let link = Link {
            kind: LinkKind::Url,
            target: target.into(),
        };
        let found = Found {
            start: point(3, start),
            end: point(3, end),
            link: link.clone(),
        };
        let came = opening::Came::Told(Some(LinkTold { found, whole }));
        let told = Event::LinkCame {
            view: V,
            click,
            came,
        };
        let mut answers = on(&mut views, told);
        answers.retain(|effect| matches!(effect, Effect::Opened { .. }));
        let link = opens.then_some(link);
        assert_eq!(answers, [Effect::Opened { click, link }], "{what}");
    }
}

// ---- the scrollbar ----

#[test]
fn a_scrollbar_beside_the_grid_takes_its_track_and_always_shows() {
    let mut views = legacy();
    let effects = on(&mut views, Event::Scroller(ScrollerStyle::Overlay));
    let overlay = draw_of(&effects).bar;
    assert_eq!((overlay.track_px, overlay.shown), (0, false));
    let effects = on(&mut views, Event::Scroller(ScrollerStyle::Legacy));
    let bar = draw_of(&effects).bar;
    // 15 points at 2×; a thumb no shorter than 20 of the grid's 120.
    assert_eq!((bar.track_px, bar.shown), (30, true));
    assert!((bar.least - 20.0 / 120.0).abs() < 1e-6);
    on(
        &mut views,
        Event::Scrolled {
            view: V,
            by: 10.0,
            at: ms(1),
        },
    );
    assert_eq!(work(&views), Owed::nothing(), "no fade");
}

#[test]
fn a_scrollbar_over_the_grid_shows_as_it_scrolls_a_second_after_and_under_the_pointer() {
    let mut views = shown(ScrollerStyle::Overlay);
    let effects = on(
        &mut views,
        Event::Scrolled {
            view: V,
            by: 10.0,
            at: ms(1),
        },
    );
    assert!(draw_of(&effects).bar.shown);
    let (after, attempt) = timer(&views, faded).expect("a fade owed");
    assert_eq!(after, FADE);
    let effects = on(&mut views, Event::Faded { view: V, attempt });
    assert!(!refresh_of(&effects).bar.shown);
    // The pointer over the right 15 points shows it, and takes no link
    // there; off them it goes.
    let effects = hover(&mut views, NONE, 310.0, true, false);
    assert!(refresh_of(&effects).bar.shown);
    assert_eq!(
        hovered(&effects),
        Some(Hover {
            cursor: CursorKind::Default,
            link: false,
        })
    );
    let effects = hover(&mut views, NONE, 300.0, false, false);
    assert!(!refresh_of(&effects).bar.shown);
}

#[test]
fn a_scrollbar_over_the_grid_shows_while_its_thumb_is_dragged_off_it_and_fades_after() {
    let mut views = shown(ScrollerStyle::Overlay);
    let at = |action, x| over(press(action, Button::Left, 1, NONE, x, 70.0), None, false);
    on(&mut views, at(Action::Down, 310.0));
    let effects = on(&mut views, at(Action::Move, 100.0));
    assert!(refresh_of(&effects).bar.shown, "dragged off the bar");
    on(&mut views, at(Action::Up, 100.0));
    let (after, _) = timer(&views, faded).expect("a fade owed");
    assert_eq!(after, FADE);
}

fn bar_press(action: Action, y: f64) -> Event {
    left_over(action, (325.0, y), false)
}

/// The left button at `x`, `y` points, over text, the program hearing the
/// mouse or not.
fn left_over(action: Action, (x, y): (f64, f64), tracking: bool) -> Event {
    over(
        press(action, Button::Left, 1, NONE, x, y),
        Some(text(3, 2, 0)),
        tracking,
    )
}

#[test]
fn the_thumb_drags_the_view_down_the_rows_held_and_the_track_pages() {
    let mut views = legacy();
    // The thumb is the grid's lower half, grabbed 10 points below its top.
    on(&mut views, bar_press(Action::Down, 70.0));
    assert_eq!(selection_of(&views), None, "no selection");
    let effects = on(&mut views, bar_press(Action::Move, 40.0));
    // Its top at 30 of the 60 it moves along: halfway down.
    assert_eq!(draw_of(&effects).jump, Some(0.5));
    let effects = on(&mut views, bar_press(Action::Move, -500.0));
    assert_eq!(draw_of(&effects).jump, Some(0.0));
    seat(&mut views, &effects);
    on(&mut views, bar_press(Action::Up, -500.0));
    // A press on the track above the thumb pages up: the rows less one.
    let effects = on(&mut views, bar_press(Action::Down, 10.0));
    assert_eq!(draw_of(&effects).by, -23.0 * ROW_PT);
    assert_eq!(draw_of(&effects).jump, None);
}

/// `V` shown at `grid`, standing at `position`, its thumb dragged halfway
/// down; and the height it waits for since.
fn dragged(grid: Grid, position: Position) -> (Views, jump::Wanted) {
    let mut views = Views::new(grid, BLINK);
    on(&mut views, Event::Metrics(METRICS));
    on(&mut views, Event::Scroller(ScrollerStyle::Legacy));
    let effects = on(&mut views, laid(ScrollerStyle::Legacy, vec![(V, grid)]));
    stand(&mut views, &draw_of(&effects), position);
    let height = f64::from(grid.rows) * ROW_PT;
    // Grabbed in its middle, its top moved from half the height to a quarter.
    on(&mut views, bar_press(Action::Down, 0.75 * height));
    let effects = on(&mut views, bar_press(Action::Move, 0.5 * height));
    assert_eq!(draw_of(&effects).jump, Some(0.5));
    let wanted = views.wanted(V).expect("a height to wait for");
    (views, wanted)
}

/// `draw` answered: its view stands at `position`, all it owed seated.
fn stand(views: &mut Views, draw: &Draw, position: Position) -> Vec<Effect> {
    let seated = Event::Seated {
        view: draw.view,
        attempt: draw.attempt,
        position,
        used: draw.by,
        caret: None,
        thumb: Some(THUMB),
    };
    on(views, seated)
}

/// The place `V` stands at in the drags below: into the second row of a line.
const HOME: Position = Position::Pinned {
    top: RowId {
        line: LineNo(100),
        sub: 1,
    },
    cell: Some(80),
    into: 2.0,
    wipes: 0,
    revealed: false,
};

/// `V` at [`HOME`] on a screen `cols` wide, and its thumb, `height` of the
/// grid tall, grabbed 50 points down, halfway down its track.
fn grabbed(cols: usize, height: f32) -> Views {
    let mut views = Views::new(SIZE, BLINK);
    on(&mut views, Event::Metrics(METRICS));
    on(&mut views, Event::Scroller(ScrollerStyle::Legacy));
    observed(&mut views, cols, 0);
    let effects = on(&mut views, laid(ScrollerStyle::Legacy, vec![(V, SIZE)]));
    stand(&mut views, &draw_of(&effects), HOME);
    let mut event = bar_press(Action::Down, 50.0);
    if let Event::Pointer { seen, .. } = &mut event {
        let top = (1.0 - height) / 2.0;
        *seen = Some(Seen {
            thumb: Thumb {
                top,
                height,
                ..THUMB
            },
            position: HOME,
        });
    }
    let draw = refresh_of(&on(&mut views, event));
    assert_eq!((draw.jump, draw.position, draw.by), (None, HOME, 0.0));
    assert_eq!(views.wanted(V), None, "a grab counts nothing");
    views
}

fn observed(views: &mut Views, cols: usize, wipes: u64) {
    views.observe(seating::Screen {
        alt: false,
        wipes,
        pending: false,
        cols,
        rows: 24,
    });
}

#[test]
fn a_thumb_back_where_it_was_grabbed_puts_the_view_back_and_drops_the_count() {
    let mut views = grabbed(80, 0.5);
    let placed = |wanted| Event::Jumped {
        wanted,
        answer: jump::Answer::Placed(jump::Place::Oldest),
    };
    // Once while the height is counted, once with the view already moved, and
    // once after the count was refused.
    for (y, down, ends) in [(56.0, 0.6, 0), (44.0, 0.4, 1), (56.0, 0.6, 2)] {
        let draw = draw_of(&on(&mut views, bar_press(Action::Move, y)));
        assert_eq!(draw.jump, Some(down));
        let wanted = views.wanted(V).expect("a height to wait for");
        assert_eq!(wanted.top(), Some((LineNo(100), 80)), "the row grabbed at");
        let counting = views.clone();
        match ends {
            0 => {}
            1 => {
                let draw = draw_of(&on(&mut views, placed(wanted)));
                stand(&mut views, &draw, pinned(40));
            }
            _ => {
                let answer = jump::Answer::Refused(Refusal::Untold);
                let draw = draw_of(&on(&mut views, Event::Jumped { wanted, answer }));
                assert_eq!((draw.jump, draw.position), (None, HOME));
                let told = jump::told(&counting, &views);
                assert_eq!(told, [jumps::Event::Unwanted(V)], "no count anew");
            }
        }

        let before = views.clone();
        let effects = on(&mut views, bar_press(Action::Move, 50.0));
        // A refusal has put it back already.
        let back = match ends {
            2 => refresh_of(&effects),
            _ => draw_of(&effects),
        };
        assert_eq!((back.jump, back.position, back.by), (None, HOME, 0.0));
        assert_eq!(views.wanted(V), None, "nothing to count");
        if ends == 0 {
            let told = jump::told(&before, &views);
            assert_eq!(told, [jumps::Event::Unwanted(V)], "its count is dropped");
        }
        assert!(on(&mut views, placed(wanted)).is_empty(), "a late height");
        assert!(stand(&mut views, &draw, pinned(0)).is_empty(), "a late frame");
        stand(&mut views, &back, HOME);
    }
    // The ends take no count.
    for (y, down) in [(-500.0, 0.0), (500.0, 1.0)] {
        let draw = draw_of(&on(&mut views, bar_press(Action::Move, y)));
        assert_eq!((draw.jump, views.wanted(V)), (Some(down), None));
    }
}

#[test]
fn a_thumb_with_no_way_to_go_leaves_the_view_where_it_stood() {
    let mut views = grabbed(80, 1.0);
    let draw = refresh_of(&on(&mut views, bar_press(Action::Move, 90.0)));
    assert_eq!((draw.jump, draw.position), (None, HOME));
    assert_eq!(views.wanted(V), None);
}

#[test]
fn a_drag_goes_by_the_thumb_as_grabbed_off_its_strip_and_whatever_height_frames_give_it() {
    let shorter = Thumb {
        height: 0.25,
        ..THUMB
    };
    let mut views = grabbed(80, 0.5);
    // The frame the press asks for, once output made the history longer.
    let refreshed = Event::Refreshed {
        view: V,
        caret: None,
        thumb: Some(shorter),
    };
    on(&mut views, refreshed);
    // 6 of the 60 points it had to go, over the text and past the view.
    for (x, y, down) in [(10.0, 56.0, 0.6), (900.0, 44.0, 0.4)] {
        let moved = left_over(Action::Move, (x, y), false);
        assert_eq!(draw_of(&on(&mut views, moved)).jump, Some(down));
        assert_eq!(selection_of(&views), None, "no selection");
        let wanted = views.wanted(V).expect("a height to wait for");
        let answer = jump::Answer::Placed(jump::Place::Oldest);
        let effects = on(&mut views, Event::Jumped { wanted, answer });
        seat_with(&mut views, &effects, Some(shorter));
    }
    // Once what it was grabbed as is gone, it goes by the thumb last drawn:
    // its top at 45 of the 90 points that one has to go.
    observed(&mut views, 60, 0);
    let draw = draw_of(&on(&mut views, bar_press(Action::Move, 65.0)));
    assert_eq!(draw.jump, Some(0.5));
}

#[test]
fn a_drag_forgets_its_row_once_the_width_the_screen_or_the_history_is_another() {
    let narrow = Grid { cols: 60, ..SIZE };
    let changes: [fn(&mut Views, Grid); 3] = [
        |views, narrow| {
            on(views, laid(ScrollerStyle::Legacy, vec![(V, narrow)]));
        },
        |views, _| observed(views, 60, 0),
        |views, _| observed(views, 80, 1),
    ];
    for change in changes {
        let mut views = grabbed(80, 0.5);
        on(&mut views, bar_press(Action::Move, 56.0));
        change(&mut views, narrow);
        let wanted = views.wanted(V).expect("it waits on");
        assert_eq!((wanted.down, wanted.top()), (0.6, None));
        // Where it was grabbed is a share of all the rows as any other now.
        let draw = draw_of(&on(&mut views, bar_press(Action::Move, 50.0)));
        assert_eq!(draw.jump, Some(0.5));
        let wanted = views.wanted(V).expect("a height to wait for");
        assert_eq!(wanted.top(), None);
    }

    // Twice the rows, so a track twice as tall, and nothing else changed.
    let mut views = grabbed(80, 0.5);
    on(&mut views, bar_press(Action::Move, 56.0));
    let revision = views.revision();
    let tall = Grid { rows: 48, ..SIZE };
    on(&mut views, laid(ScrollerStyle::Legacy, vec![(V, tall)]));
    assert_eq!(views.revision(), revision, "the same screen");
    // Where it was grabbed is 30 of the 120 points its top has to go now.
    let draw = draw_of(&on(&mut views, bar_press(Action::Move, 50.0)));
    assert_eq!(draw.jump, Some(0.25));
    let wanted = views.wanted(V).expect("a height to wait for");
    assert_eq!(wanted.top(), None);
}

/// The thumb `V` was drawn with at [`HOME`], `views` as they are now.
fn drawn_home(views: &Views) -> DrawnThumb {
    DrawnThumb {
        thumb: THUMB,
        rows: SIZE.rows,
        top: RowId {
            line: LineNo(100),
            sub: 1,
        },
        start: 80,
        offset_px: 4.0,
        source: FrameSource {
            session: SessionId(1),
            revision: views.revision(),
            buffer: views.buffer(),
            cut_from: None,
            cols: SIZE.cols,
            rows: SIZE.rows,
            metrics: Some(METRICS),
        },
    }
}

#[test]
fn a_thumb_is_not_seen_once_the_screen_the_view_or_its_top_row_is_another() {
    let mut views = legacy();
    observed(&mut views, 80, 0);
    let drawn = drawn_home(&views);
    // Its top row is of the first line held.
    let first = LineNo(100);
    let seen = Seen {
        thumb: THUMB,
        position: HOME,
    };
    assert_eq!(views.seen(V, drawn, first), Some(seen));

    type Change = (&'static str, fn(&mut Views));
    let changes: [Change; 4] = [
        ("the screen", |views| observed(views, 80, 1)),
        ("the width", |views| {
            let narrow = Grid { cols: 60, ..SIZE };
            on(views, laid(ScrollerStyle::Legacy, vec![(V, narrow)]));
        }),
        ("the height", |views| {
            let short = Grid { rows: 12, ..SIZE };
            on(views, laid(ScrollerStyle::Legacy, vec![(V, short)]));
        }),
        // As many points on a finer screen, so as many cells.
        ("the cell", |views| {
            let cell = CellMetrics {
                width: 16,
                height: 20,
            };
            on(views, Event::Metrics(Metrics { cell, scale: 4.0 }));
            assert_eq!(views.rows[&V].grid, SIZE, "the same grid");
        }),
    ];
    for (changed, change) in changes {
        let mut views = views.clone();
        change(&mut views);
        assert_eq!(views.seen(V, drawn, first), None, "{changed}");
    }
    // Fewer rows drawn than the view has.
    let fewer = DrawnThumb { rows: 23, ..drawn };
    assert_eq!(views.seen(V, fewer, first), None);
    assert_eq!(views.seen(V, drawn, LineNo(101)), None, "its row left");
}

#[test]
fn a_frame_has_a_drawn_thumb_only_with_rows_above_the_bottom_s() {
    let thumb_of = |lines: usize| {
        let mut em = screen_for_tests::screen(80, 24, "\r\n".repeat(lines - 1).as_bytes());
        let drawn = screen_for_tests::drawn(&mut em, 80, 24, Viewport::Bottom, METRICS);
        DrawnThumb::of(&drawn)
    };
    assert_eq!(thumb_of(24), None);
    let thumb = thumb_of(30).expect("six lines above");
    assert_eq!((thumb.top.line, thumb.start), (LineNo(6), 0));
    assert_eq!(thumb.rows, 24);
}

#[test]
fn a_press_on_a_scrollbar_not_known_as_it_is_seen_moves_nothing() {
    let mut views = legacy();
    let mut unseen = bar_press(Action::Down, 70.0);
    if let Event::Pointer { seen, .. } = &mut unseen {
        *seen = None;
    }
    for event in [unseen, bar_press(Action::Move, 40.0)] {
        let effects = on(&mut views, event);
        let drawn = effects
            .iter()
            .any(|effect| matches!(effect, Effect::Draw(_) | Effect::Refresh(_)));
        assert!(!drawn, "{effects:?}");
        assert_eq!(views.wanted(V), None);
    }
    let draw = refresh_of(&on(&mut views, bar_press(Action::Up, 40.0)));
    let stands = (None, Position::Follow, 0.0);
    assert_eq!((draw.jump, draw.position, draw.by), stands);
}

fn page(toward: Page) -> Event {
    Event::Page {
        view: V,
        toward,
        at: ms(1),
    }
}

fn pinned(line: u64) -> Position {
    Position::Pinned {
        top: RowId {
            line: LineNo(line),
            sub: 0,
        },
        cell: None,
        into: 0.0,
        wipes: 0,
        revealed: false,
    }
}

#[test]
fn a_page_key_takes_the_view_from_a_jump_not_shown_yet_and_moves_it_once() {
    let rows = 23.0 * ROW_PT;
    for (toward, by) in [(Page::Up, -rows), (Page::Down, rows)] {
        // While its height is counted, and once its place is chosen.
        for chosen in [false, true] {
            for shown in [pinned(100), Position::Follow] {
                let (mut views, wanted) = dragged(SIZE, shown);
                let answer = Event::Jumped {
                    wanted,
                    answer: jump::Answer::Placed(jump::Place::Oldest),
                };
                let mut jumping = draw_of(&on(&mut views, Event::Changed { at: ms(0) }));
                if chosen {
                    jumping = draw_of(&on(&mut views, answer.clone()));
                }
                assert_eq!((jumping.jump, jumping.by), (Some(0.5), 0.0));
                views.rows.get_mut(&V).expect("shown").owed = 3.0;

                let paged = draw_of(&on(&mut views, page(toward)));
                assert_eq!((paged.jump, paged.position), (None, shown));
                assert_eq!(paged.by, by, "one page, from where it stands");
                assert_eq!(views.wanted(V), None, "no height to count");
                // The height, and the jump's frame, come late.
                assert!(on(&mut views, answer).is_empty());
                assert!(stand(&mut views, &jumping, pinned(0)).is_empty());

                stand(&mut views, &paged, pinned(50));
                let after = draw_of(&on(&mut views, Event::Changed { at: ms(2) }));
                assert_eq!((after.jump, after.position), (None, pinned(50)));
                assert_eq!(after.by, 0.0, "the page is spent");
            }
        }
    }
}

#[test]
fn a_page_of_no_rows_leaves_the_jump_and_what_is_owed_but_not_a_hit_to_show() {
    let one = Grid { cols: 80, rows: 1 };
    for toward in [Page::Up, Page::Down] {
        let (mut views, wanted) = dragged(one, pinned(100));
        on(&mut views, page(toward));
        assert_eq!(views.wanted(V), Some(wanted), "it waits on");

        let row = views.rows.get_mut(&V).expect("shown");
        row.owed = 3.0;
        row.reveal = Some(Reveal {
            hit: search::Hit {
                line: LineNo(7),
                start: 0,
                end: 5,
            },
            from: None,
            replaced: false,
        });
        let paged = draw_of(&on(&mut views, page(toward)));
        assert_eq!((paged.jump, paged.by), (Some(0.5), 3.0));
        assert_eq!(paged.reveal, None);
    }
}

/// The views drawn whole.
fn draws(effects: &[Effect]) -> usize {
    let whole = |effect: &&Effect| matches!(effect, Effect::Draw(_));
    effects.iter().filter(whole).count()
}

#[test]
fn a_refused_jump_draws_its_view_once_where_it_stood_owing_what_it_did() {
    // A way up, which a view at the bottom owes too: it has none down.
    let owed = -3.0;
    for (held, refusal) in [
        (false, Refusal::Unread),
        (false, Refusal::Untold),
        (true, Refusal::Unread),
        (true, Refusal::Untold),
    ] {
        for shown in [pinned(100), Position::Follow] {
            let (mut views, wanted) = dragged(SIZE, shown);
            views.rows.get_mut(&V).expect("shown").owed = owed;
            // Output the view does not show while it waits.
            let waiting = draw_of(&on(&mut views, Event::Changed { at: ms(0) }));
            assert_eq!(waiting.jump, Some(0.5));
            on(&mut views, Event::Undrawn { view: V });
            on(&mut views, Event::Held(held));

            let refused = Event::Jumped {
                wanted,
                answer: jump::Answer::Refused(refusal),
            };
            let before = views.clone();
            let mut effects = on(&mut views, refused.clone());
            let told = jump::told(&before, &views);
            assert_eq!(told, [jumps::Event::Unwanted(V)], "no count anew");
            // Told at once, held or not, and only of a failed read.
            let unreached = |effects: &[Effect]| {
                let told = Effect::Unreached { view: V };
                effects.iter().filter(|effect| **effect == told).count()
            };
            assert_eq!(unreached(&effects), usize::from(refusal == Refusal::Unread));
            if held {
                assert_eq!(draws(&effects), 0, "the update's end draws it");
                on(&mut views, Event::Held(false));
                effects = on(&mut views, Event::Changed { at: ms(1) });
                assert_eq!(unreached(&effects), 0, "told once");
            }
            assert_eq!(draws(&effects), 1, "{effects:?}");
            let draw = draw_of(&effects);
            assert_eq!((draw.jump, draw.position, draw.by), (None, shown, owed));

            // The same answer, another one and the jump's frame come late.
            assert!(on(&mut views, refused).is_empty());
            let placed = Event::Jumped {
                wanted,
                answer: jump::Answer::Placed(jump::Place::Oldest),
            };
            assert!(on(&mut views, placed).is_empty());
            assert!(stand(&mut views, &waiting, pinned(0)).is_empty());

            stand(&mut views, &draw, pinned(50));
            let paged = draw_of(&on(&mut views, page(Page::Up)));
            assert_eq!((paged.jump, paged.position), (None, pinned(50)));
            assert_eq!(paged.by, -23.0 * ROW_PT, "what it owed is spent");
        }
    }
}

/// `views` told that the screen changed, its history wiped `wipes` times by
/// then.
fn wiped(views: &mut Views, wipes: u64) -> Vec<Effect> {
    observed(views, 80, wipes);
    on(views, Event::Changed { at: ms(1) })
}

/// [`dragged`] by one more move of the thumb, the history wiped `wipes` times
/// by then.
fn dragged_after(wipes: u64) -> Views {
    let (mut views, before) = dragged(SIZE, pinned(100));
    observed(&mut views, 80, wipes);
    on(&mut views, bar_press(Action::Move, 50.0));
    let wanted = views.wanted(V).expect("a height to wait for");
    assert_ne!(wanted.down, before.down, "moved");
    views
}

#[test]
fn a_jump_waits_three_wipes_out_and_ends_at_the_fourth_where_its_view_stood() {
    // Its place told after so many wipes, or never; never shown.
    for told in [None, Some(0), Some(2), Some(3)] {
        let mut views = dragged_after(7);
        views.rows.get_mut(&V).expect("shown").owed = 3.0;
        let mut late = None;
        for wipes in 0..=3 {
            let draw = draw_of(&wiped(&mut views, 7 + wipes));
            let wanted = views.wanted(V).expect("it waits on");
            assert_eq!(draw.jump, Some(wanted.down), "{wipes} wipes, told {told:?}");
            let placed = Event::Jumped {
                wanted,
                answer: jump::Answer::Placed(jump::Place::Oldest),
            };
            if told == Some(wipes) {
                let draw = draw_of(&on(&mut views, placed.clone()));
                assert_eq!(draw.jump, Some(wanted.down));
                assert!(views.placed(V), "told, and not shown yet");
            }
            late = Some((placed, draw));
        }

        let before = views.clone();
        let effects = wiped(&mut views, 7 + 4);
        assert_eq!(draws(&effects), 1, "{effects:?}");
        assert!(
            !effects.contains(&Effect::Unreached { view: V }),
            "said nothing"
        );
        let draw = draw_of(&effects);
        let stands = (None, pinned(100), 3.0);
        assert_eq!((draw.jump, draw.position, draw.by), stands);
        assert_eq!(views.wanted(V), None);
        let told = jump::told(&before, &views);
        assert_eq!(told, [jumps::Event::Unwanted(V)], "its count is dropped");
        // The height counted before, and the jump's frame, come late.
        let (placed, jumping) = late.expect("it waited");
        assert!(on(&mut views, placed).is_empty());
        assert!(stand(&mut views, &jumping, pinned(0)).is_empty());
    }
}

#[test]
fn wipes_between_two_changes_of_the_screen_are_all_counted() {
    for (wipes, waits) in [(3, true), (4, false)] {
        let mut views = dragged_after(7);
        wiped(&mut views, 7 + wipes);
        assert_eq!(views.wanted(V).is_some(), waits, "{wipes} at once");
    }
}

#[test]
fn only_another_move_of_the_thumb_gives_a_jump_its_wipes_anew() {
    let mut views = dragged_after(7);
    wiped(&mut views, 7 + 3);
    // Output, frames opened and closed, another height, and the thumb let go
    // take none of them, and give none back.
    for pending in [true, false].repeat(3) {
        views.observe(seating::Screen {
            alt: false,
            wipes: 7 + 3,
            pending,
            cols: 80,
            rows: 24,
        });
        on(&mut views, Event::Changed { at: ms(1) });
    }
    let tall = Grid { rows: 48, ..SIZE };
    on(&mut views, laid(ScrollerStyle::Legacy, vec![(V, tall)]));
    on(&mut views, laid(ScrollerStyle::Legacy, vec![(V, SIZE)]));
    let mut moved = views.clone();
    on(&mut views, bar_press(Action::Up, 50.0));
    assert!(views.wanted(V).is_some(), "it waits on");
    wiped(&mut views, 7 + 4);
    assert_eq!(views.wanted(V), None, "the fourth since the move");

    on(&mut moved, bar_press(Action::Move, 55.0));
    wiped(&mut moved, 7 + 6);
    assert!(moved.wanted(V).is_some(), "the third since the last move");
    wiped(&mut moved, 7 + 7);
    assert_eq!(moved.wanted(V), None);
}

#[test]
fn a_jump_to_an_end_of_the_track_is_ended_by_no_wipe() {
    for (y, down) in [(-500.0, 0.0), (500.0, 1.0)] {
        let mut views = dragged_after(7);
        on(&mut views, bar_press(Action::Move, y));
        let draw = draw_of(&wiped(&mut views, 7 + 4));
        assert_eq!(draw.jump, Some(down));
    }
}

/// A record its place took could not be read: ended by the wipes, the jump
/// leaves its view free to read what it shows where it stands.
#[test]
fn a_jump_ended_by_wipes_leaves_no_failed_read_to_its_view() {
    let mut views = dragged_after(7);
    let need = Need {
        reserve: Reserve {
            session: 0,
            generation: 0,
            id: 0,
        },
        kind: keepdeck_vt::ReadKind::Full,
    };
    let failed = FrameRead::Failed {
        need,
        dropped: false,
    };
    views.rows.get_mut(&V).expect("shown").read = failed;
    wiped(&mut views, 7 + 3);
    assert!(views.refused_frame(V), "output asks for it no more");
    wiped(&mut views, 7 + 4);
    assert!(!views.refused_frame(V));
}

/// The program goes to the alternate screen in an update still open, which
/// the views are told only as it ends.
#[test]
fn a_jump_refused_as_the_screens_switch_leaves_the_view_its_place_on_the_main_one() {
    let buffer = |alt| Event::Buffer {
        alt,
        history: History {
            first: LineNo(0),
            live: LineNo(200),
            wipes: 0,
            lost: false,
        },
        shifts: Vec::new(),
        at: ms(1),
    };
    let (mut views, _) = dragged(SIZE, pinned(100));
    on(&mut views, buffer(false));
    on(&mut views, Event::Changed { at: ms(1) });
    views.rows.get_mut(&V).expect("shown").owed = 3.0;
    on(&mut views, Event::Held(true));
    views.observe(seating::Screen {
        alt: true,
        wipes: 0,
        pending: false,
        cols: 80,
        rows: 24,
    });
    let wanted = views.wanted(V).expect("the switch is not told yet");
    let refused = Event::Jumped {
        wanted,
        answer: jump::Answer::Refused(Refusal::Untold),
    };
    assert_eq!(draws(&on(&mut views, refused.clone())), 0);

    on(&mut views, Event::Held(false));
    assert_eq!(draws(&on(&mut views, buffer(true))), 0);
    let effects = on(&mut views, Event::Changed { at: ms(2) });
    assert_eq!(draws(&effects), 1);
    let draw = draw_of(&effects);
    assert_eq!((draw.jump, draw.position), (None, Position::Follow));
    assert!(on(&mut views, refused).is_empty(), "late");
    stand(&mut views, &draw, Position::Follow);

    on(&mut views, buffer(false));
    let back = draw_of(&on(&mut views, Event::Changed { at: ms(3) }));
    assert_eq!((back.jump, back.position, back.by), (None, pinned(100), 3.0));
}

// ---- the strip a scrollbar over the grid takes ----

/// `V` shown with its scrollbar over the grid, the screen holding no row
/// above the view's: no thumb.
fn thumbless() -> Views {
    let mut views = Views::new(SIZE, BLINK);
    on(&mut views, Event::Metrics(METRICS));
    on(&mut views, Event::Scroller(ScrollerStyle::Overlay));
    let effects = on(&mut views, laid(ScrollerStyle::Overlay, vec![(V, SIZE)]));
    seat_with(&mut views, &effects, None);
    views
}

/// The left button at `x`, 10 points down, over text, the frame on screen
/// with its thumb at `thumb`, or with none.
fn left_at(action: Action, x: f64, tracking: bool, thumb: Option<Thumb>) -> Event {
    over_with(
        press(action, Button::Left, 1, NONE, x, 10.0),
        Some(text(2, 77, 0)),
        tracking,
        thumb,
    )
}

fn reported(effects: &[Effect]) -> bool {
    effects
        .iter()
        .any(|effect| matches!(effect, Effect::Report { .. }))
}

#[test]
fn the_strip_over_the_grid_with_no_thumb_is_the_text_s() {
    // The program hears a press there.
    let mut views = thumbless();
    let effects = on(&mut views, left_at(Action::Down, 310.0, true, None));
    assert!(reported(&effects), "{effects:?}");
    written(&mut views, &effects);
    let effects = on(&mut views, left_at(Action::Up, 310.0, true, None));
    assert!(reported(&effects), "{effects:?}");
    // Without it, the press starts a selection.
    let mut views = thumbless();
    on(&mut views, left_at(Action::Down, 310.0, false, None));
    assert_eq!(
        selection_of(&views).map(|s| s.range().0),
        Some(point(2, 77))
    );
    // The pointer over it shows the text's cursor.
    let mut views = thumbless();
    let effects = hover(&mut views, NONE, 310.0, true, false);
    assert_eq!(
        hovered(&effects),
        Some(Hover {
            cursor: CursorKind::Pointer,
            link: true,
        })
    );
}

#[test]
fn a_thumb_not_on_screen_yet_leaves_the_strip_to_the_text() {
    // The last frame seated has a thumb, the one on screen has none.
    let views = shown(ScrollerStyle::Overlay);
    let pointer = press(Action::Down, Button::Left, 1, NONE, 310.0, 10.0);
    assert!(reads_text(&views, V, pointer, false, false), "a press");
    assert!(over_text(&views, V, pointer.at, false, false), "a click");
    let mut pressed = views.clone();
    on(&mut pressed, left_at(Action::Down, 310.0, false, None));
    let selection = selection_of(&pressed).expect("started on the text");
    assert_eq!(selection.range().0, point(2, 77));
    // With no frame on screen there is no text to start on either.
    let mut pressed = views;
    on(&mut pressed, over_with(pointer, None, false, None));
    assert_eq!(selection_of(&pressed), None);
    assert_eq!(pressed.rows[&V].press, None);
}

#[test]
fn a_thumb_still_on_screen_takes_the_press_though_the_next_frame_has_none() {
    let views = thumbless();
    let pointer = press(Action::Down, Button::Left, 1, NONE, 310.0, 70.0);
    assert!(!reads_text(&views, V, pointer, false, true), "a press");
    assert!(!over_text(&views, V, pointer.at, false, true), "a click");
    let on_thumb = left_over(Action::Down, (310.0, 70.0), false);
    let mut pressed = views.clone();
    on(&mut pressed, on_thumb.clone());
    assert_eq!(selection_of(&pressed), None);
    let press = pressed.rows[&V].press;
    assert!(matches!(press, Some(Press::Thumb { .. })), "{press:?}");
    // Where the view stood is not known any more: held, and nothing moves.
    let mut unplaced = on_thumb;
    if let Event::Pointer { seen, .. } = &mut unplaced {
        *seen = None;
    }
    let mut pressed = views;
    let dragged = left_over(Action::Move, (310.0, 40.0), false);
    for event in [unplaced, dragged] {
        let effects = on(&mut pressed, event);
        let drawn = effects
            .iter()
            .any(|effect| matches!(effect, Effect::Draw(_) | Effect::Refresh(_)));
        assert!(!drawn, "{effects:?}");
        assert_eq!(selection_of(&pressed), None);
        assert_eq!(pressed.rows[&V].press, Some(Press::Track));
    }
}

#[test]
fn the_strip_over_the_grid_is_the_program_s_while_it_hears_the_mouse() {
    let mut views = shown(ScrollerStyle::Overlay);
    // On the thumb, the grid's lower half.
    let effects = on(&mut views, left_at(Action::Down, 310.0, true, Some(THUMB)));
    assert!(reported(&effects), "{effects:?}");
    written(&mut views, &effects);
    let effects = on(&mut views, left_at(Action::Move, 310.0, true, Some(THUMB)));
    assert!(reported(&effects), "{effects:?}");
    assert!(views.rows[&V].jump.is_none(), "no thumb dragged");
    // Beside the grid the track is the scrollbar's all the same, to the
    // release: pressed on the thumb, which drags, or above it.
    for (y, jump) in [(70.0, Some(0.5)), (10.0, None)] {
        let mut views = legacy();
        for (action, y) in [(Action::Down, y), (Action::Move, 40.0), (Action::Up, 40.0)] {
            let effects = on(&mut views, left_over(action, (325.0, y), true));
            assert!(!reported(&effects), "{action:?}: {effects:?}");
            if action == Action::Move {
                let to = views.rows[&V].jump.map(|intent| intent.down());
                assert_eq!(to, jump, "pressed at {y}");
            }
        }
        assert_eq!(views.rows[&V].press, None, "let go");
    }
}

#[test]
fn a_thumb_grabbed_before_the_program_hears_the_mouse_is_the_view_s_to_its_release() {
    for (style, x) in [
        (ScrollerStyle::Legacy, 325.0),
        (ScrollerStyle::Overlay, 310.0),
    ] {
        let mut views = shown(style);
        on(&mut views, left_over(Action::Down, (x, 70.0), false));
        // The program starts to track the mouse with the thumb held.
        let effects = on(&mut views, left_over(Action::Move, (x, 40.0), true));
        assert!(!reported(&effects), "{style:?}: {effects:?}");
        assert_eq!(draw_of(&effects).jump, Some(0.5), "{style:?}: dragged");
        // Its release, and one more that comes late.
        for _ in 0..2 {
            let effects = on(&mut views, left_over(Action::Up, (x, 40.0), true));
            assert!(!reported(&effects), "{style:?}: {effects:?}");
            assert_eq!(views.rows[&V].press, None, "{style:?}: let go");
        }
    }
}

// ---- a press the program heard ----

#[test]
fn a_press_the_program_heard_is_its_to_the_release_whatever_shift_does() {
    let mut views = legacy();
    let tracked = |action, button, mods| {
        over(
            press(action, button, 1, mods, 10.0, 10.0),
            Some(text(3, 2, 0)),
            true,
        )
    };
    let effects = on(&mut views, tracked(Action::Down, Button::Left, NONE));
    assert!(reported(&effects), "{effects:?}");
    written(&mut views, &effects);
    // Shift held from now on: the drag and the release are still its.
    assert!(reported(&on(
        &mut views,
        tracked(Action::Move, Button::Left, SHIFT)
    )));
    let effects = on(&mut views, tracked(Action::Up, Button::Left, SHIFT));
    assert!(reported(&effects), "{effects:?}");
    assert_eq!(selection_of(&views), None, "nothing selected");
    // Then a move with Shift is the view's.
    assert!(!reported(&on(
        &mut views,
        tracked(Action::Move, Button::None, SHIFT)
    )));
    // A press with Shift is the view's to its release, Shift or not.
    on(&mut views, tracked(Action::Down, Button::Left, SHIFT));
    assert!(!reported(&on(
        &mut views,
        tracked(Action::Move, Button::Left, NONE)
    )));
    assert!(!reported(&on(
        &mut views,
        tracked(Action::Up, Button::Left, NONE)
    )));
}

#[test]
fn a_press_with_no_report_written_is_nobody_s_and_leaves_the_ones_heard() {
    let tracked = |action, button, mods| {
        over(
            press(action, button, 1, mods, 10.0, 10.0),
            Some(text(3, 2, 0)),
            true,
        )
    };
    let mut views = legacy();
    // Asked for, and not written: its drag and its release are not the
    // program's, nor the view's.
    let effects = on(&mut views, tracked(Action::Down, Button::Left, NONE));
    assert!(reported(&effects), "{effects:?}");
    for action in [Action::Move, Action::Up] {
        let effects = on(&mut views, tracked(action, Button::Left, NONE));
        assert!(effects.is_empty(), "{effects:?}");
    }
    assert_eq!(selection_of(&views), None, "nothing selected");
    let effects = on(&mut views, tracked(Action::Move, Button::None, NONE));
    assert!(reported(&effects), "a free move goes by no press");

    // Both buttons heard, then the left one pressed again with no report.
    for button in [Button::Left, Button::Right] {
        let effects = on(&mut views, tracked(Action::Down, button, NONE));
        written(&mut views, &effects);
    }
    on(&mut views, tracked(Action::Down, Button::Left, NONE));
    for button in [Button::Left, Button::Right] {
        for heard in [true, false] {
            let effects = on(&mut views, tracked(Action::Up, button, NONE));
            assert_eq!(reported(&effects), heard, "{button:?}: {effects:?}");
        }
    }

    // The view's own press of a button ends the one heard before.
    let effects = on(&mut views, tracked(Action::Down, Button::Left, NONE));
    written(&mut views, &effects);
    on(&mut views, tracked(Action::Down, Button::Left, SHIFT));
    let effects = on(&mut views, tracked(Action::Up, Button::Left, NONE));
    assert!(!reported(&effects), "{effects:?}");
}

#[test]
fn only_the_rest_of_a_press_heard_is_told_at_the_edge_of_the_screen_as_it_is_now() {
    let screen = |views: &mut Views, cols, rows| {
        views.observe(seating::Screen {
            alt: false,
            wipes: 0,
            pending: false,
            cols,
            rows,
        });
    };
    // Where the pointer's report says it is: its cell and its point.
    let told = |views: &mut Views, action, button, (x, y)| {
        let pointer = press(action, button, 1, NONE, x, y);
        let effects = on(views, over(pointer, Some(text(3, 2, 0)), true));
        let event = effects.iter().find_map(|effect| match effect {
            Effect::Report { event, .. } => Some(*event),
            _ => None,
        });
        let event = event.unwrap_or_else(|| panic!("a report: {effects:?}"));
        (event.col, event.row, event.x, event.y)
    };
    let hear = |views: &mut Views| {
        let button = Button::Left;
        let near = (10.0, 10.0);
        assert_eq!(told(views, Action::Down, button, near), (2, 2, 10, 10));
        on(views, Event::Heard { view: V, button });
    };
    // The view is 80 × 24 cells of 4 × 5 points, the screen half of it.
    let mut views = legacy();
    screen(&mut views, 40, 12);
    let far = (300.0, 100.0);
    for (action, button) in [(Action::Down, Button::Left), (Action::Move, Button::None)] {
        assert_eq!(told(&mut views, action, button, far), (75, 20, 300, 100));
    }
    hear(&mut views);
    let left = Button::Left;
    for action in [Action::Move, Action::Up] {
        assert_eq!(told(&mut views, action, left, far), (39, 11, 159, 59));
    }
    // The size reaches the screen while the button is held.
    hear(&mut views);
    screen(&mut views, 80, 24);
    for action in [Action::Move, Action::Up] {
        assert_eq!(told(&mut views, action, left, far), (75, 20, 300, 100));
    }
    // Past the view, only an axis the screen is smaller along moves the
    // point; the cell is on the screen and the view along both.
    let past = (400.0, 200.0);
    for (cols, rows, at) in [
        (40, 24, (39, 23, 159, 200)),
        (80, 12, (79, 11, 400, 59)),
        (80, 24, (79, 23, 400, 200)),
        (100, 30, (79, 23, 400, 200)),
        (40, 30, (39, 23, 159, 200)),
    ] {
        hear(&mut views);
        screen(&mut views, cols, rows);
        for action in [Action::Move, Action::Up] {
            let edge = told(&mut views, action, left, past);
            assert_eq!(edge, at, "{action:?} on {cols} by {rows}");
        }
    }
}

// ---- a release lost ----

#[test]
fn a_move_with_no_button_lets_go_of_a_press_whose_release_was_lost() {
    let mut views = legacy();
    on(&mut views, down(1, NONE, text(3, 5, 0)));
    on(&mut views, drag(text(26, 0, 3)));
    assert!(timer(&views, dragging).is_some());
    let free = over(
        press(Action::Move, Button::None, 0, NONE, 10.0, 10.0),
        Some(text(5, 1, 0)),
        false,
    );
    on(&mut views, free);
    assert_eq!(timer(&views, dragging), None, "no tick");
    assert_eq!(views.rows[&V].press, None);
    // What it selected stays, and moves no further.
    let selected = selection_of(&views);
    on(&mut views, drag(text(9, 9, 0)));
    assert_eq!(selection_of(&views), selected);
    // A thumb let go so fades.
    let mut views = shown(ScrollerStyle::Overlay);
    let at = |action, button, x| over(press(action, button, 1, NONE, x, 70.0), None, false);
    on(&mut views, at(Action::Down, Button::Left, 310.0));
    on(&mut views, at(Action::Move, Button::None, 100.0));
    assert_eq!(views.rows[&V].press, None);
    assert!(timer(&views, faded).is_some(), "a fade owed");
}

#[test]
fn a_thumb_grabbed_after_a_heard_press_lost_its_release_is_the_view_s() {
    let mut views = legacy();
    // Heard over the text; its release never comes.
    let effects = on(&mut views, left_over(Action::Down, (10.0, 10.0), true));
    assert!(reported(&effects), "{effects:?}");
    written(&mut views, &effects);
    // The same button on the thumb: the drag moves the view, and neither it
    // nor the release is the program's.
    let effects = on(&mut views, left_over(Action::Down, (325.0, 70.0), true));
    assert!(!reported(&effects), "{effects:?}");
    let effects = on(&mut views, left_over(Action::Move, (325.0, 40.0), true));
    assert!(!reported(&effects), "{effects:?}");
    assert_eq!(draw_of(&effects).jump, Some(0.5), "dragged");
    let effects = on(&mut views, left_over(Action::Up, (325.0, 40.0), true));
    assert!(!reported(&effects), "{effects:?}");
    assert_eq!(views.rows[&V].press, None, "let go");
}

#[test]
fn a_drag_past_a_hidden_view_scrolls_nothing() {
    let mut views = legacy();
    on(&mut views, down(1, NONE, text(3, 5, 0)));
    on(&mut views, drag(text(26, 0, 3)));
    let (_, attempt) = timer(&views, dragging).expect("a tick owed");
    on(&mut views, laid(ScrollerStyle::Legacy, Vec::new()));
    let effects = on(&mut views, Event::Dragging { view: V, attempt });
    assert!(effects.is_empty(), "{effects:?}");
    assert_eq!(views.rows[&V].owed, 0.0);
    assert_eq!(timer(&views, dragging), None, "no more ticks");
}

// ---- the link under a still pointer ----

/// What lies under the still pointer of [`hover`] at 10 points, read again:
/// a link there or not.
fn under(views: &mut Views, link: bool, tracking: bool) -> Vec<Effect> {
    let found = Found {
        start: point(3, 4),
        end: point(3, 9),
        link: Link {
            kind: LinkKind::Url,
            target: "https://x.dev".into(),
        },
    };
    on(
        views,
        Event::Under {
            view: V,
            pointer: press(Action::Move, Button::None, 0, NONE, 10.0, 10.0),
            hit: Box::new(Hit {
                text: Some(text(3, 5, 0)),
                link: link.then_some(found),
            }),
            tracking,
        },
    )
}

fn asks_under(effects: &[Effect]) -> bool {
    effects
        .iter()
        .any(|effect| matches!(effect, Effect::Under { view: V, .. }))
}

#[test]
fn a_view_drawn_anew_under_a_still_pointer_reads_again_what_lies_under_it() {
    let mut views = legacy();
    let effects = hover(&mut views, NONE, 10.0, true, false);
    assert!(!asks_under(&effects), "a move reads it itself");
    // A scroll moves the text under it: read again.
    let effects = on(
        &mut views,
        Event::Scrolled {
            view: V,
            by: 10.0,
            at: ms(1),
        },
    );
    assert!(asks_under(&effects), "{effects:?}");
    seat(&mut views, &effects);
    // No link there now: it goes, and the pointer is the text's again.
    let effects = under(&mut views, false, false);
    assert_eq!(hovered(&effects), Some(Hover::default()));
    assert!(refresh_of(&effects).highlights.is_empty());
    assert!(!asks_under(&effects));
    // The program hearing the mouse since: its cursor.
    let effects = under(&mut views, false, true);
    assert_eq!(
        hovered(&effects).map(|hover| hover.cursor),
        Some(CursorKind::Default)
    );
    // So too for the screen's change, and the person's input that brings
    // a view not seated yet back down.
    assert!(asks_under(&on(&mut views, Event::Changed { at: ms(2) })));
    on(
        &mut views,
        Event::Scrolled {
            view: V,
            by: 10.0,
            at: ms(3),
        },
    );
    assert!(asks_under(&on(&mut views, Event::Wrote(Writer::Person))));
}

/// The link under a still pointer waits for a record as its view is drawn anew,
/// and what is read there then does without that record, or waits for another.
/// What the first one's read comes to after is nothing to the view.
#[test]
fn an_answer_to_what_a_still_pointer_waited_for_before_a_new_frame_changes_nothing() {
    let cell = point(3, 5);
    let missing = |id| over::Came::Missing {
        cell,
        reserve: Reserve {
            session: 0,
            generation: 0,
            id,
        },
    };
    let sought = |views: &mut Views, came| {
        let told = Event::Sought {
            view: V,
            pointer: press(Action::Move, Button::None, 0, NONE, 10.0, 10.0),
            came,
        };
        on(views, told)
    };
    let asked = |effects: &[Effect]| {
        effects.iter().find_map(|effect| match effect {
            Effect::ReadText { request, .. } => Some(*request),
            _ => None,
        })
    };
    for (came, waits) in [(over::Came::Told(cell), false), (missing(1), true)] {
        let mut views = legacy();
        hover(&mut views, NONE, 10.0, false, false);
        let first = asked(&sought(&mut views, missing(0))).expect("its record asked for");
        assert_eq!(views.awaited(V, cell), Some(first));

        let effects = on(&mut views, Event::Changed { at: ms(1) });
        assert!(asks_under(&effects), "{effects:?}");
        seat(&mut views, &effects);
        under(&mut views, false, false);
        let effects = sought(&mut views, came);
        let second = asked(&effects);
        assert_eq!(second.is_some(), waits, "{effects:?}");
        assert_ne!(second, Some(first), "a request of its own");
        assert_eq!(views.awaited(V, cell), second);
        assert_eq!(views.known(V, cell), Some(None), "no link there");
        if !waits {
            let dropped = Effect::DropText {
                view: V,
                request: Some(first),
            };
            assert!(effects.contains(&dropped), "{effects:?}");
        }

        for late in [
            Event::TextLoaded {
                view: V,
                request: first,
            },
            Event::TextFailed {
                view: V,
                request: first,
            },
        ] {
            let next = update(&views, late.clone());
            assert_eq!(next, stay(), "{late:?}, waits: {waits}");
        }
    }
}

#[test]
fn a_pointer_that_pressed_or_left_is_not_read_again() {
    let mut views = legacy();
    hover(&mut views, NONE, 10.0, true, false);
    on(&mut views, down(1, NONE, text(3, 5, 0)));
    assert!(!asks_under(&on(&mut views, Event::Changed { at: ms(1) })));
    // A read that comes after the pointer went on changes nothing.
    assert!(under(&mut views, false, false).is_empty());
    // Off the text, past the view's edge.
    let mut views = legacy();
    hover(&mut views, NONE, 10.0, true, false);
    hover(&mut views, NONE, 500.0, false, false);
    assert!(!asks_under(&on(&mut views, Event::Changed { at: ms(1) })));
}

#[test]
fn a_gliding_view_underlines_no_link_until_it_stops() {
    let mut views = legacy();
    // Scrolled up, the screen said: it may glide.
    let effects = on(
        &mut views,
        Event::Scrolled {
            view: V,
            by: 50.0,
            at: ms(1),
        },
    );
    for effect in &effects {
        if let Effect::Draw(draw) = effect {
            let pinned = Position::Pinned {
                top: keepdeck_vt::RowId {
                    line: LineNo(10),
                    sub: 0,
                },
                cell: None,
                into: 0.0,
                wipes: 0,
                revealed: false,
            };
            on(
                &mut views,
                Event::Seated {
                    view: draw.view,
                    attempt: draw.attempt,
                    position: pinned,
                    used: draw.by,
                    caret: None,
                    thumb: Some(THUMB),
                },
            );
        }
    }
    hover(&mut views, NONE, 10.0, true, false);
    let effects = on(
        &mut views,
        Event::Glided {
            view: V,
            v: 400.0,
            at: ms(2),
        },
    );
    assert!(asks_under(&effects));
    let effects = under(&mut views, true, false);
    assert_eq!(hovered(&effects), Some(Hover::default()), "the link goes");
    assert!(refresh_of(&effects).highlights.is_empty());
    let effects = on(&mut views, Event::Halted { view: V, at: ms(3) });
    assert!(asks_under(&effects));
    let effects = under(&mut views, true, false);
    assert_eq!(
        hovered(&effects),
        Some(Hover {
            cursor: CursorKind::Pointer,
            link: true,
        })
    );
}

#[test]
fn a_hidden_view_forgets_the_pointer_over_it() {
    let mut views = legacy();
    hover(&mut views, NONE, 10.0, true, false);
    let effects = on(&mut views, laid(ScrollerStyle::Legacy, Vec::new()));
    assert_eq!(hovered(&effects), Some(Hover::default()));
    let effects = on(&mut views, laid(ScrollerStyle::Legacy, vec![(V, SIZE)]));
    assert!(draw_of(&effects).highlights.is_empty(), "no underline");
    assert!(!asks_under(&effects));
}

#[test]
fn a_view_that_comes_to_hold_no_whole_cell_forgets_the_pointer_over_it() {
    let mut views = legacy();
    hover(&mut views, NONE, 10.0, true, false);
    // Listed still, in a hole under one row's 5 points.
    let sliver = Listed {
        view: V,
        measure: Measure::Rect {
            width: 400.0,
            height: 4.9,
        },
        input: true,
    };
    let effects = on(&mut views, Event::Laid(vec![sliver]));
    assert_eq!(hovered(&effects), Some(Hover::default()));
    let effects = on(&mut views, laid(ScrollerStyle::Legacy, vec![(V, SIZE)]));
    assert!(draw_of(&effects).highlights.is_empty(), "no underline");
    assert!(!asks_under(&effects));
}

// ---- a view without input ----

/// `V` shown with its scrollbar beside the grid, taking no input.
fn without_input() -> Views {
    let mut views = legacy();
    let listed = Listed {
        view: V,
        measure: hole(SIZE, ScrollerStyle::Legacy),
        input: false,
    };
    on(&mut views, Event::Laid(vec![listed]));
    views
}

#[test]
fn a_view_without_input_selects_as_if_the_program_did_not_hear_the_mouse() {
    let mut views = without_input();
    let tracked =
        |action, button, at| over(press(action, button, 1, NONE, 10.0, 10.0), Some(at), true);
    let effects = on(
        &mut views,
        tracked(Action::Down, Button::Left, text(3, 2, 0)),
    );
    assert!(!reported(&effects), "{effects:?}");
    assert_eq!(hovered(&effects), None, "the text's cursor stays");
    let effects = on(
        &mut views,
        tracked(Action::Move, Button::Left, text(4, 7, 0)),
    );
    assert!(!reported(&effects), "{effects:?}");
    assert_eq!(selected(&effects), Some(true), "it selects");
    let effects = on(&mut views, tracked(Action::Up, Button::Left, text(4, 7, 0)));
    assert!(!reported(&effects), "{effects:?}");
    let effects = on(
        &mut views,
        tracked(Action::Move, Button::None, text(4, 7, 0)),
    );
    assert!(!reported(&effects), "{effects:?}");
    // The right button takes the word, as it does untracked.
    let mut views = without_input();
    on(
        &mut views,
        tracked(Action::Down, Button::Right, text(3, 5, 0)),
    );
    assert_eq!(
        selection_of(&views).map(|s| s.range()),
        Some((point(3, 5), point(3, 8)))
    );
}

#[test]
fn an_option_click_in_a_view_without_input_walks_no_cursor() {
    let mut views = without_input();
    on(&mut views, down(1, ALT, text(3, 2, 0)));
    assert_eq!(timer(&views, lapsed), None, "no time to walk it in");
    assert!(!cursor_moved(&on(&mut views, up(ALT, text(3, 2, 0)))));
}

#[test]
fn a_frame_lacking_its_rectangle_s_corner_is_drawn_whole_once_and_then_by_its_answer_alone() {
    let request = RequestId(0);
    for cancelled in [false, true] {
        let mut views = legacy();
        on(&mut views, down(1, ALT, text(3, 5, 0)));
        on(&mut views, up(NONE, text(3, 5, 0)));
        let refreshed = refresh_of(&on(&mut views, down(1, SHIFT, text(30, 9, 0))));
        let lacking = Event::Unrefreshed { view: V };
        let effects = on(&mut views, lacking.clone());
        assert_eq!(draws(&effects), 1, "{effects:?}");
        let whole = draw_of(&effects);
        assert_eq!(whole.highlights, refreshed.highlights);

        let waiting = Event::Waiting {
            view: V,
            attempt: whole.attempt,
            request,
            need: Need {
                reserve: Reserve {
                    session: 0,
                    generation: 0,
                    id: 0,
                },
                kind: keepdeck_vt::ReadKind::Full,
            },
            progress: None,
            laid: Some(tinting::Laid::Corner(point(3, 5))),
        };
        on(&mut views, waiting);
        let moved = refresh_of(&on(&mut views, down(1, SHIFT, text(31, 2, 0))));
        assert!(on(&mut views, lacking).is_empty(), "its read goes on alone");

        let failed = Event::Failed {
            view: V,
            attempt: whole.attempt,
            request,
        };
        let (ends, highlights) = if cancelled {
            (down(1, NONE, text(32, 4, 0)), Vec::new())
        } else {
            (failed.clone(), moved.highlights)
        };
        let effects = on(&mut views, ends);
        let cancel = Effect::CancelRead { view: V, request };
        assert_eq!(effects.contains(&cancel), cancelled, "{effects:?}");
        assert_eq!(draws(&effects), 1, "{effects:?}");
        assert_eq!(draw_of(&effects).highlights, highlights, "the selection of now");
        assert!(on(&mut views, failed).is_empty(), "an answer come late");
    }
}
