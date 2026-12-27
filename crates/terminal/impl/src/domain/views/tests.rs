use keepdeck_fsm::Work;
use keepdeck_lifecycle_api::SessionId;
use keepdeck_terminal_api::{HoleForm, StageArea};
use keepdeck_vt::{ExactStep, LineNo, Palette, Setup, VtEmulator};

use super::*;
use crate::domain::frame::shown::Painted;
use crate::domain::jumps::Refusal;
use crate::domain::layout::{CssRect, Measure, Placed, ViewTerminal};
use crate::domain::links::{Found, Link, LinkKind};
use crate::domain::pointer::{Action, Button, TextHit};
use crate::domain::routes::{self, Routes};
use crate::domain::selection::{Kind, Unit};
use crate::domain::under::{Grain, LinkTold};

/// How long a blinking cursor stays shown here: not the app's own value.
const PHASE: Duration = Duration::from_secs(1);
const SIZE: Grid = Grid { cols: 80, rows: 24 };
const TALL: Grid = Grid { cols: 80, rows: 40 };
const V: ViewId = ViewId(1);
const W: ViewId = ViewId(2);
const X: ViewId = ViewId(3);
/// 10 px cells at 2×: a row of 5 points.
const METRICS: Metrics = Metrics {
    cell: CellMetrics {
        width: 8,
        height: 10,
    },
    scale: 2.0,
};
const ROW_PT: f64 = 5.0;
const POINT: CssPoint = CssPoint { x: 9.0, y: 12.0 };

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

/// The screen changed, before any glide of a test's began.
fn changed() -> Event {
    Event::Changed { at: Duration::ZERO }
}

fn pinned(line: u64, into: f64) -> Position {
    Position::Pinned {
        top: RowId {
            line: LineNo(line),
            sub: 0,
        },
        cell: None,
        into,
        wipes: 0,
        revealed: false,
    }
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

/// The layout lists `listed`, each view in a hole that holds its size
/// beside a scrollbar of `style`, taking input.
fn laid_beside(style: ScrollerStyle, listed: Vec<(ViewId, Grid)>) -> Event {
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

/// The layout lists `listed`, each view in a hole that holds its size
/// beside a scrollbar beside the grid — [`showing`]'s — taking input.
fn laid(listed: Vec<(ViewId, Grid)>) -> Event {
    laid_beside(ScrollerStyle::Legacy, listed)
}

/// `event` handled as the feeder handles it: the state moves on, and the
/// effects asked for are returned.
fn on(views: &mut Views, event: Event) -> Vec<Effect> {
    let Next { state, effects } = update(views, event);
    if let Some(state) = state {
        *views = state;
    }
    effects
}

/// Every draw asked for answered at once, standing where it stood moved by
/// what it owed, as if every point it owed were seated as it is.
fn seated(views: &mut Views, effects: &[Effect], position: Position) {
    for effect in effects {
        if let Effect::Draw(draw) = effect {
            on(
                views,
                Event::Seated {
                    view: draw.view,
                    attempt: draw.attempt,
                    position,
                    used: draw.by,
                    caret: None,
                    thumb: None,
                },
            );
        }
    }
}

/// The views drawn whole, in order.
fn drawn(effects: &[Effect]) -> Vec<ViewId> {
    effects
        .iter()
        .filter_map(|effect| match effect {
            Effect::Draw(draw) => Some(draw.view),
            _ => None,
        })
        .collect()
}

fn draw_of(effects: &[Effect], view: ViewId) -> Draw {
    effects
        .iter()
        .find_map(|effect| match effect {
            Effect::Draw(draw) if draw.view == view => Some(draw.clone()),
            _ => None,
        })
        .unwrap_or_else(|| panic!("{view:?} drawn: {effects:?}"))
}

/// The views whose frame on screen is drawn again where it stands, in order.
fn refreshed(effects: &[Effect]) -> Vec<ViewId> {
    effects
        .iter()
        .filter_map(|effect| match effect {
            Effect::Refresh(draw) => Some(draw.view),
            _ => None,
        })
        .collect()
}

/// How `view`'s frame on screen is drawn again, the view not drawn whole.
fn refresh_of(effects: &[Effect], view: ViewId) -> Draw {
    assert!(!drawn(effects).contains(&view), "{view:?} stands: {effects:?}");
    effects
        .iter()
        .find_map(|effect| match effect {
            Effect::Refresh(draw) if draw.view == view => Some(draw.clone()),
            _ => None,
        })
        .unwrap_or_else(|| panic!("{view:?} refreshed: {effects:?}"))
}

/// A terminal of `size` no view shows yet, the display's metrics known,
/// its scrollbars beside the grid: shown always, they owe no fade.
fn measured(size: Grid) -> Views {
    let mut state = Views::new(size, PHASE);
    on(&mut state, Event::Metrics(METRICS));
    on(&mut state, Event::Scroller(ScrollerStyle::Legacy));
    state
}

/// A terminal of `SIZE` with `views` shown at its size, the display's
/// metrics known, its scrollbars beside the grid: shown always, they owe
/// no fade.
fn showing(views: &[ViewId]) -> Views {
    let mut state = measured(SIZE);
    on(
        &mut state,
        laid(views.iter().map(|&view| (view, SIZE)).collect()),
    );
    state
}

/// `V` shown, pinned at line 10.
fn pinned_v() -> Views {
    let mut views = showing(&[V]);
    let effects = on(&mut views, changed());
    seated(&mut views, &effects, pinned(10, 0.0));
    views
}

/// A wheel turn of `by` points over `V` with `mods` held, at `at` ms.
fn wheel(by: f64, mods: Mods, at: u64) -> Event {
    Event::Wheel {
        view: V,
        by,
        point: POINT,
        mods,
        at: ms(at),
    }
}

/// `V` pinned at line 10, its last turn one the screen scrolled it by: a
/// point, at 5 ms.
fn scrolled_v() -> Views {
    let mut views = pinned_v();
    on(&mut views, wheel(1.0, Mods::default(), 5));
    let effects = on(
        &mut views,
        Event::Scrolled {
            view: V,
            by: 1.0,
            at: ms(5),
        },
    );
    seated(&mut views, &effects, pinned(10, 0.0));
    views
}

#[test]
fn a_new_view_follows_the_newest_output() {
    let mut views = Views::new(SIZE, PHASE);
    on(&mut views, Event::Metrics(METRICS));
    let effects = on(
        &mut views,
        laid_beside(ScrollerStyle::Overlay, vec![(V, SIZE)]),
    );
    assert_eq!(
        effects,
        [Effect::Draw(Draw {
            view: V,
            attempt: views.rows[&V].attempt,
            position: Position::Follow,
            by: 0.0,
            cols: 80,
            rows: 24,
            metrics: Some(METRICS),
            glide: None,
            cursor: CursorLook::Unfocused,
            preedit: None,
            jump: None,
            reveal: None,
            found: None,
            highlights: Vec::new(),
            link: None,
            bar: Bar {
                least: (LEAST_THUMB / (24.0 * ROW_PT)) as f32,
                ..Bar::default()
            },
        })]
    );
}

#[test]
fn a_terminal_no_view_shows_draws_nothing() {
    let mut views = Views::new(SIZE, PHASE);
    assert!(on(&mut views, changed()).is_empty(), "no view yet");
    let mut views = showing(&[V]);
    assert!(on(&mut views, laid(Vec::new())).is_empty());
    assert!(on(&mut views, changed()).is_empty(), "V hidden: no Frame");
    assert!(on(
        &mut views,
        Event::Metrics(Metrics {
            scale: 1.0,
            ..METRICS
        })
    )
    .is_empty());
    assert_eq!(
        drawn(&on(&mut views, laid(vec![(V, SIZE)]))),
        [V],
        "shown again, drawn from the terminal"
    );
}

#[test]
fn every_shown_view_is_drawn_when_the_screen_changes_in_the_layout_s_order() {
    let mut views = showing(&[W, V]);
    assert_eq!(drawn(&on(&mut views, changed())), [W, V]);
    on(&mut views, laid(vec![(V, SIZE)]));
    assert_eq!(drawn(&on(&mut views, changed())), [V], "W hidden");
}

#[test]
fn the_first_listed_view_sizes_the_terminal_and_a_view_of_a_new_size_is_drawn_at_once() {
    let mut views = measured(SIZE);
    let effects = on(&mut views, laid(vec![(V, TALL), (W, SIZE)]));
    assert_eq!(effects.first(), Some(&Effect::Size(TALL)), "V sizes it");
    // The terminal takes the size once it settles: meanwhile each view is
    // drawn with the screen as it stands.
    assert_eq!(drawn(&effects), [V, W], "both newly shown");
    // The second listed sizes nothing.
    let effects = on(&mut views, laid(vec![(V, TALL), (W, TALL)]));
    assert_eq!(drawn(&effects), [W], "a new size: drawn, and nothing sized");
    let effects = on(&mut views, laid(vec![(W, SIZE), (V, TALL)]));
    assert_eq!(effects.first(), Some(&Effect::Size(SIZE)), "W sizes it");
    assert_eq!(drawn(&effects), [W], "W's new size; V's stands");
    // Hidden views never size it: with V and W hidden, X's size stands.
    let effects = on(&mut views, laid(vec![(X, SIZE)]));
    assert_eq!(drawn(&effects), [X]);
}

#[test]
fn a_view_newly_shown_or_of_a_new_size_is_drawn_and_no_other() {
    let mut views = showing(&[V]);
    let effects = on(&mut views, laid(vec![(V, SIZE), (W, TALL)]));
    assert_eq!(drawn(&effects), [W]);
    assert_eq!(draw_of(&effects, W).rows, 40, "drawn at its own height");
    let effects = on(&mut views, laid(vec![(V, SIZE), (W, SIZE)]));
    assert_eq!(drawn(&effects), [W], "a new size");
    assert!(on(&mut views, laid(vec![(V, SIZE), (W, SIZE)])).is_empty());
}

#[test]
fn each_view_is_drawn_at_its_own_width() {
    let first = Grid { cols: 20, rows: 5 };
    let mut views = measured(first);
    let effects = on(
        &mut views,
        laid(vec![(V, first), (W, Grid { cols: 8, rows: 3 })]),
    );
    assert_eq!(drawn(&effects), [V, W], "the terminal is V's size already");
    assert_eq!(
        (draw_of(&effects, V).cols, draw_of(&effects, W).cols),
        (20, 8)
    );
    let effects = on(
        &mut views,
        laid(vec![(V, first), (W, Grid { cols: 12, rows: 3 })]),
    );
    assert_eq!(drawn(&effects), [W], "only the view of a new width");
    assert_eq!(draw_of(&effects, W).cols, 12);
    assert!(
        !effects
            .iter()
            .any(|effect| matches!(effect, Effect::Size(_))),
        "the second listed sizes nothing"
    );
}

#[test]
fn a_view_is_shown_once_the_display_s_cell_is_known_and_sizes_the_terminal_then() {
    let mut views = Views::new(SIZE, PHASE);
    on(&mut views, Event::Scroller(ScrollerStyle::Legacy));
    assert!(
        on(&mut views, laid(vec![(V, TALL)])).is_empty(),
        "no cell to count it in: not shown, nothing sized"
    );
    assert!(on(&mut views, changed()).is_empty(), "nothing to draw");
    let effects = on(&mut views, Event::Metrics(METRICS));
    assert_eq!(effects.first(), Some(&Effect::Size(TALL)), "V sizes it");
    assert_eq!(drawn(&effects), [V]);
    assert_eq!(draw_of(&effects, V).metrics, Some(METRICS));
    assert!(on(&mut views, Event::Metrics(METRICS)).is_empty());
}

#[test]
fn new_metrics_count_the_views_anew_and_draw_every_shown_one() {
    let mut views = showing(&[V, W]);
    // A cell of the same points at another scale: the views hold the same
    // cells, and every shown one is drawn anew in it.
    let finer = Metrics {
        cell: CellMetrics {
            width: 16,
            height: 20,
        },
        scale: 4.0,
    };
    let effects = on(&mut views, Event::Metrics(finer));
    assert!(
        !effects
            .iter()
            .any(|effect| matches!(effect, Effect::Size(_))),
        "{effects:?}"
    );
    assert_eq!(drawn(&effects), [V, W]);
    assert_eq!(draw_of(&effects, W).metrics, Some(finer));
    // A 1× screen: the same holes hold twice the cells — 4 px cells of
    // 8 points, 10 of 10 — beside the same 15 points of track.
    let effects = on(
        &mut views,
        Event::Metrics(Metrics {
            scale: 1.0,
            ..METRICS
        }),
    );
    let grid = Grid { cols: 40, rows: 12 };
    assert_eq!(effects.first(), Some(&Effect::Size(grid)));
    assert_eq!(drawn(&effects), [V, W]);
    assert_eq!(
        (draw_of(&effects, V).cols, draw_of(&effects, V).rows),
        (40, 12)
    );
}

#[test]
fn a_new_scrollbar_style_counts_the_views_anew_beside_its_track() {
    let mut views = showing(&[V, W]);
    // Over the content, the track's 15 points hold three more columns.
    let effects = on(&mut views, Event::Scroller(ScrollerStyle::Overlay));
    let grid = Grid { cols: 83, rows: 24 };
    assert_eq!(effects.first(), Some(&Effect::Size(grid)));
    assert_eq!(drawn(&effects), [V, W]);
    assert_eq!(draw_of(&effects, W).cols, 83);
    assert!(on(&mut views, Event::Scroller(ScrollerStyle::Overlay)).is_empty());
}

#[test]
fn a_tile_s_view_is_counted_by_its_form_at_the_stage_s_area_not_by_its_box() {
    // The tile's form at the area is 335 × 120 points — 80 × 24 cells
    // beside the track; its box, as the page measured it, a column short.
    let form = HoleForm {
        width_of: 0.25,
        width_px: 35.0,
        height_of: 0.5,
        height_px: -80.0,
    };
    let area = StageArea {
        width: 1200.0,
        height: 400.0,
    };
    let session = SessionId(1);
    let tile = ViewTerminal {
        view: V,
        session,
        form: Some(form),
        input: true,
    };
    let rect = CssRect {
        x: 0.0,
        y: 0.0,
        width: 331.0,
        height: 120.0,
    };
    let laid_out = routes::update(
        &Routes::default(),
        routes::Event::Laid {
            listed: vec![tile],
            shown: vec![Placed {
                view: V,
                rect,
                clip: None,
            }],
            stage: Some(area),
            gone: Vec::new(),
        },
    );
    let [routes::Effect::Lay(laid)] = &laid_out.effects[..] else {
        panic!("one Lay, not {:?}", laid_out.effects);
    };
    let mut views = measured(TALL);
    let effects = on(&mut views, Event::Laid(laid[&session].clone()));
    assert_eq!(effects.first(), Some(&Effect::Size(SIZE)), "its form's");
    assert_eq!(draw_of(&effects, V).cols, 80);
}

#[test]
fn a_view_that_holds_no_whole_cell_is_not_shown_and_sizes_nothing() {
    let mut views = measured(SIZE);
    // 18.9 points wide: 3.9 beside the track of 15, under a cell of 4.
    let sliver = Listed {
        view: V,
        measure: Measure::Rect {
            width: 18.9,
            height: 120.0,
        },
        input: true,
    };
    let effects = on(&mut views, Event::Laid(vec![sliver]));
    assert!(effects.is_empty(), "{effects:?}");
    assert!(on(&mut views, changed()).is_empty(), "V not shown");
    // The first whole one sizes the terminal, though one is listed before it.
    let tall = laid(vec![(W, TALL)]);
    let Event::Laid(mut listed) = tall else {
        unreachable!()
    };
    listed.insert(0, sliver);
    let effects = on(&mut views, Event::Laid(listed));
    assert_eq!(effects.first(), Some(&Effect::Size(TALL)), "W sizes it");
    assert_eq!(drawn(&effects), [W]);
    assert_eq!(drawn(&on(&mut views, changed())), [W]);
}

#[test]
fn a_shown_view_that_comes_to_hold_no_whole_cell_is_let_go_and_drawn_anew_once_it_holds_one() {
    let mut views = showing(&[V, W]);
    let sliver = |view| Listed {
        view,
        measure: Measure::Rect {
            width: 400.0,
            height: 4.9,
        },
        input: true,
    };
    let Event::Laid(mut listed) = laid(vec![(W, SIZE)]) else {
        unreachable!()
    };
    listed.insert(0, sliver(V));
    let effects = on(&mut views, Event::Laid(listed.clone()));
    assert_eq!(effects, [Effect::Release(V)], "let go, nothing sized");
    assert!(on(&mut views, Event::Laid(listed)).is_empty(), "once");
    assert_eq!(drawn(&on(&mut views, changed())), [W]);
    // Whole again: drawn anew, as a view newly shown.
    let effects = on(&mut views, laid(vec![(V, SIZE), (W, SIZE)]));
    assert_eq!(drawn(&effects), [V]);
}

#[test]
fn a_hidden_view_keeps_its_place() {
    let mut views = pinned_v();
    on(&mut views, laid(Vec::new()));
    let effects = on(&mut views, laid(vec![(V, SIZE)]));
    assert_eq!(draw_of(&effects, V).position, pinned(10, 0.0));
}

#[test]
fn a_scroll_is_owed_down_and_drawn() {
    let mut views = showing(&[V]);
    // Toward older output: up the history.
    let effects = on(
        &mut views,
        Event::Scrolled {
            view: V,
            by: 12.0,
            at: ms(5),
        },
    );
    assert_eq!(draw_of(&effects, V).by, -12.0);
    seated(&mut views, &effects, pinned(10, 0.0));
    let effects = on(&mut views, changed());
    let draw = draw_of(&effects, V);
    assert_eq!((draw.position, draw.by), (pinned(10, 0.0), 0.0), "seated");
}

#[test]
fn nothing_is_drawn_while_an_update_is_held_and_its_show_draws_where_views_stand() {
    let (mut views, attempt) = gliding_v();
    on(&mut views, laid(vec![(V, SIZE), (W, SIZE)]));
    assert_eq!(on(&mut views, Event::Held(true)), []);
    let held = [
        Event::Scrolled {
            view: V,
            by: 2.0,
            at: ms(20),
        },
        Event::Stopped { view: V, attempt },
        Event::Wrote(Writer::Person),
        laid(vec![(V, SIZE), (W, TALL)]),
        // A new scale, and the cell measured at it: the same cells in
        // points.
        Event::Metrics(Metrics {
            cell: CellMetrics {
                width: 16,
                height: 20,
            },
            scale: 4.0,
        }),
    ];
    for event in held {
        let effects = on(&mut views, event.clone());
        assert_eq!(drawn(&effects), [], "{event:?} draws nothing while held");
        assert_eq!(refreshed(&effects), []);
    }
    assert_eq!(on(&mut views, Event::Held(false)), [], "its show draws");
    let effects = on(&mut views, changed());
    assert_eq!(drawn(&effects), [V, W], "every shown view, as it stands");
    assert_eq!(draw_of(&effects, V).position, Position::Follow);
    assert_eq!(draw_of(&effects, W).rows, TALL.rows);
}

#[test]
fn the_screen_s_change_draws_while_an_update_is_held() {
    // What came before an update's opening, or what the limit cut it at.
    let mut views = pinned_v();
    on(&mut views, Event::Held(true));
    let effects = on(&mut views, changed());
    assert_eq!(drawn(&effects), [V]);
    seated(&mut views, &effects, pinned(10, 0.0));
    let scrolled = Event::Scrolled {
        view: V,
        by: 1.0,
        at: ms(5),
    };
    let effects = on(&mut views, scrolled);
    assert_eq!(drawn(&effects), [], "and still held");
    assert_eq!(refreshed(&effects), []);
}

#[test]
fn output_draws_a_pinned_view_where_it_stands() {
    let mut views = pinned_v();
    let effects = on(&mut views, changed());
    let draw = draw_of(&effects, V);
    assert_eq!((draw.position, draw.by), (pinned(10, 0.0), 0.0));
}

#[test]
fn the_person_s_input_brings_every_view_down_the_deck_s_none() {
    let mut views = showing(&[V, W]);
    let effects = on(&mut views, changed());
    seated(&mut views, &effects, pinned(10, 0.0));
    on(&mut views, laid(vec![(V, SIZE)]));
    assert!(on(&mut views, Event::Wrote(Writer::Deck)).is_empty());
    let effects = on(&mut views, changed());
    assert_eq!(
        draw_of(&effects, V).position,
        pinned(10, 0.0),
        "still pinned"
    );

    let effects = on(&mut views, Event::Wrote(Writer::Person));
    assert_eq!(drawn(&effects), [V], "W moved too, hidden");
    assert_eq!(draw_of(&effects, V).position, Position::Follow);
    let effects = on(&mut views, laid(vec![(V, SIZE), (W, SIZE)]));
    assert_eq!(draw_of(&effects, W).position, Position::Follow);
    assert!(
        on(&mut views, Event::Wrote(Writer::Person)).is_empty(),
        "at the bottom already: nothing to draw"
    );
}

#[test]
fn a_view_at_the_bottom_waits_on_for_its_record_when_the_person_writes_in_another() {
    let mut views = showing(&[V, W]);
    let effects = on(&mut views, changed());
    let attempt = missing(&mut views, &effects);
    // The program may answer nothing: no change of the screen draws V.
    assert!(on(&mut views, Event::Wrote(Writer::Person)).is_empty());
    let loaded = Event::Loaded {
        view: V,
        attempt,
        request: READ,
    };
    let effects = on(&mut views, loaded);
    assert_eq!(drawn(&effects), [V]);
    seated(&mut views, &effects, Position::Follow);

    // A pending search hit, unlike the bottom itself, must be replaced.
    on(&mut views, main_screen(0, 100));
    on(&mut views, changed());
    let effects = on(&mut views, find("alpha", 1));
    let page = pages(&effects)[0].clone();
    let effects = on(&mut views, paged(&page, &[hit(100, 0, 5)]));
    assert!(draw_of(&effects, V).reveal.is_some());
    input_replaces_waiting_draw(views, &effects);
}

fn input_replaces_waiting_draw(mut views: Views, effects: &[Effect]) {
    let attempt = missing(&mut views, effects);
    let effects = on(&mut views, Event::Wrote(Writer::Person));
    let draw = draw_of(&effects, V);
    assert_eq!(
        (draw.position, draw.reveal, draw.by),
        (Position::Follow, None, 0.0)
    );
    assert!(views.rows[&V].tail.is_none());
    let late = Event::Loaded { view: V, attempt, request: READ };
    assert!(on(&mut views, late).is_empty());
}

/// While an update is held no move is seated: each further one, and the glide
/// after them, is counted from the row that was the last as the first began,
/// whatever is printed meanwhile. A way down past the bottom is not owed.
#[test]
fn moves_from_the_bottom_while_an_update_is_held_keep_the_row_the_first_began_at() {
    let page = |toward| Event::Page {
        view: V,
        toward,
        at: ms(1),
    };
    let (page, down) = (page(Page::Up), page(Page::Down));
    let scrolled = |by| Event::Scrolled {
        view: V,
        by,
        at: ms(5),
    };
    let glided = Event::Glided {
        view: V,
        v: 1000.0,
        at: ms(10),
    };
    let halted = Event::Halted {
        view: V,
        at: ms(110),
    };
    let segment = Segment {
        o0: 0.0,
        v0: -1000.0,
        t0: ms(10),
    };
    let paged = 23.0 * ROW_PT;
    // The rows printed after the first move, and whether what is owed at last
    // is counted from the row that move began at.
    for (first, printed, then, by, glide, kept) in [
        (&page, 60, vec![&page], -2.0 * paged, None, true),
        (&page, 60, vec![&down], 0.0, None, true),
        (&page, 60, vec![&scrolled(-10.0)], 10.0 - paged, None, true),
        (&page, 60, vec![&down, &down], paged, None, true),
        (&page, 5, vec![&down, &down, &page], -paged, None, false),
        (&down, 0, vec![&page], -paged, None, false),
        (&scrolled(30.0), 60, vec![&glided], -30.0, Some(segment), true),
        (
            &scrolled(30.0),
            60,
            vec![&glided, &halted],
            offset_at(&segment, ms(110)) - 30.0,
            None,
            true,
        ),
    ] {
        let case = format!("{first:?}, {printed} rows, then {then:?}");
        let mut em = twenty(100);
        let mut views = showing(&[V]);
        views.observe(seating::Screen {
            alt: false,
            wipes: em.wipes(),
            pending: false,
            cols: SIZE.cols.into(),
            rows: SIZE.rows.into(),
        });
        on(&mut views, Event::Held(true));
        let moved = |views: &mut Views, event: &Event, em: &VtEmulator| {
            for effect in on(views, event.clone()) {
                match effect {
                    Effect::Anchor { attempt, .. } => views.anchored(V, attempt, em),
                    effect => panic!("{case}: {effect:?}"),
                }
            }
        };
        moved(&mut views, first, &em);
        let tail = views.rows[&V].tail;
        print(&mut em, 20..20 + printed);
        for event in then {
            moved(&mut views, event, &em);
        }
        on(&mut views, Event::Held(false));
        let effects = on(&mut views, Event::Changed { at: ms(120) });
        let last = views.rows[&V].tail;
        assert!(last.is_some(), "{case}");
        assert_eq!(last == tail, kept, "{case}");
        let draw = draw_of(&effects, V);
        assert_eq!((draw.by, draw.glide), (by, glide), "{case}");
        if by == 0.0 {
            input_replaces_waiting_draw(views.clone(), &effects);
        }
        // With no history to go up to, it glides no more.
        let mut short = views.clone();
        seated(&mut short, &effects, Position::Follow);
        assert_eq!(work(&short), Owed::nothing(), "{case}");
        seated(&mut views, &effects, pinned(10, 0.0));
        assert_eq!(work(&views) != Owed::nothing(), glide.is_some(), "{case}");
    }
}

#[test]
fn a_view_at_the_bottom_does_not_glide() {
    let mut views = showing(&[V]);
    let glided = Event::Glided {
        view: V,
        v: 1000.0,
        at: ms(10),
    };
    assert!(on(&mut views, glided).is_empty());
    assert_eq!(work(&views), Owed::nothing());
}

#[test]
fn a_pinned_view_whose_turn_went_to_the_program_does_not_glide() {
    let mut views = scrolled_v();
    // The program takes the next turn: the screen says nothing back.
    let effects = on(&mut views, wheel(3.0, Mods::default(), 8));
    assert!(matches!(effects[..], [Effect::Turn { .. }]), "{effects:?}");
    let glided = Event::Glided {
        view: V,
        v: 1000.0,
        at: ms(10),
    };
    assert!(on(&mut views, glided).is_empty());
    assert_eq!(work(&views), Owed::nothing());
}

#[test]
fn a_pinned_view_glides_down_the_scroll_s_sign_turned_until_its_stop() {
    let mut views = scrolled_v();
    let effects = on(
        &mut views,
        Event::Glided {
            view: V,
            v: 1000.0,
            at: ms(10),
        },
    );
    let segment = Segment {
        o0: 0.0,
        v0: -1000.0,
        t0: ms(10),
    };
    let draw = draw_of(&effects, V);
    assert_eq!((draw.glide, draw.by), (Some(segment), 0.0));
    let owed: Vec<_> = work(&views).into_iter().collect();
    let Some(Event::Stopped { attempt, .. }) = owed.first().map(|work| match work {
        Work::After(_, event) => event.clone(),
        Work::Run(effect) => panic!("{effect:?}"),
    }) else {
        panic!("{owed:?}");
    };
    assert_eq!(
        owed,
        [Work::After(
            stops_after(-1000.0),
            Event::Stopped { view: V, attempt }
        )]
    );
}

/// `V` pinned at line 10 and gliding up at 1000 points a second from 10 ms;
/// its timer's attempt.
fn gliding_v() -> (Views, Attempt) {
    let mut views = scrolled_v();
    on(
        &mut views,
        Event::Glided {
            view: V,
            v: 1000.0,
            at: ms(10),
        },
    );
    let attempt = views.rows[&V].glide.expect("V glides").attempt;
    (views, attempt)
}

#[test]
fn a_glide_s_stop_adds_its_whole_distance_and_a_late_one_nothing() {
    let (mut views, attempt) = gliding_v();
    let distance = offset_at(
        &Segment {
            o0: 0.0,
            v0: -1000.0,
            t0: ms(10),
        },
        ms(10) + stops_after(1000.0),
    );
    let effects = on(&mut views, Event::Stopped { view: V, attempt });
    let draw = draw_of(&effects, V);
    assert_eq!((draw.glide, draw.by), (None, distance));
    assert!(distance < -240.0, "{distance}");
    assert_eq!(work(&views), Owed::nothing());

    let (mut views, stale) = gliding_v();
    on(
        &mut views,
        Event::Halted {
            view: V,
            at: ms(20),
        },
    );
    on(
        &mut views,
        Event::Glided {
            view: V,
            v: 1000.0,
            at: ms(30),
        },
    );
    let before = views.clone();
    assert!(on(
        &mut views,
        Event::Stopped {
            view: V,
            attempt: stale
        }
    )
    .is_empty());
    assert_eq!(views, before, "a timer of the halted glide");
}

#[test]
fn output_all_through_a_glide_changes_neither_how_far_it_goes_nor_when_it_stops() {
    let glide = Segment {
        o0: 0.0,
        v0: -1000.0,
        t0: ms(10),
    };
    let stop = glide.stops_at();
    // The glide's timer comes in time, or behind one more output.
    for late in [false, true] {
        let (mut views, attempt) = gliding_v();
        let mut outputs: Vec<Duration> = (1..)
            .map(|n| ms(10 + 16 * n))
            .take_while(|&at| at < stop)
            .collect();
        assert!(outputs.len() > 10, "output all through it");
        outputs.extend(late.then(|| stop + ms(16)));
        let mut gone = 0.0;
        for at in outputs {
            let effects = on(&mut views, Event::Changed { at });
            gone += draw_of(&effects, V).by;
            let off = (gone - offset_at(&glide, at)).abs();
            assert!(off < 1e-6, "{off} points off at {at:?}");
            let left = work(&views)
                .into_iter()
                .find_map(|work| match work {
                    Work::After(left, Event::Stopped { attempt: of, .. }) if of == attempt => {
                        Some(left)
                    }
                    _ => None,
                })
                .expect("the same glide's timer");
            let off = (at + left).abs_diff(stop.max(at));
            assert!(off < Duration::from_micros(1), "{off:?} off at {at:?}");
            seated(&mut views, &effects, pinned(10, 0.0));
        }
        let draw = draw_of(&on(&mut views, Event::Stopped { view: V, attempt }), V);
        assert_eq!(draw.glide, None);
        let off = (gone + draw.by - offset_at(&glide, stop)).abs();
        assert!(off < 1e-6, "{off} points off, late: {late}");
        assert_eq!(work(&views), Owed::nothing());
    }
}

#[test]
fn a_hidden_view_s_glide_stops_undrawn_and_is_drawn_where_it_stopped() {
    let (mut views, attempt) = gliding_v();
    on(&mut views, laid(Vec::new()));
    assert!(on(&mut views, Event::Stopped { view: V, attempt }).is_empty());
    let effects = on(&mut views, laid(vec![(V, SIZE)]));
    let draw = draw_of(&effects, V);
    assert_eq!(draw.glide, None);
    assert!(draw.by < -240.0, "the whole glide owed: {}", draw.by);
}

#[test]
fn a_halt_adds_the_distance_gone_by_its_time() {
    let (mut views, _) = gliding_v();
    let effects = on(
        &mut views,
        Event::Halted {
            view: V,
            at: ms(110),
        },
    );
    let segment = Segment {
        o0: 0.0,
        v0: -1000.0,
        t0: ms(10),
    };
    let draw = draw_of(&effects, V);
    assert_eq!((draw.glide, draw.by), (None, offset_at(&segment, ms(110))));
    assert!(on(
        &mut views,
        Event::Halted {
            view: V,
            at: ms(120)
        }
    )
    .is_empty());
}

#[test]
fn a_scroll_during_a_glide_adds_both() {
    let (mut views, _) = gliding_v();
    let effects = on(
        &mut views,
        Event::Scrolled {
            view: V,
            by: 3.0,
            at: ms(60),
        },
    );
    let segment = Segment {
        o0: 0.0,
        v0: -1000.0,
        t0: ms(10),
    };
    let draw = draw_of(&effects, V);
    assert_eq!(
        (draw.glide, draw.by),
        (None, offset_at(&segment, ms(60)) - 3.0)
    );
}

#[test]
fn a_new_glide_adds_the_distance_the_one_before_went_by_its_start() {
    let (mut views, _) = gliding_v();
    // No halt came between: the glide gone so far is the view's.
    let effects = on(
        &mut views,
        Event::Glided {
            view: V,
            v: 500.0,
            at: ms(110),
        },
    );
    let before = Segment {
        o0: 0.0,
        v0: -1000.0,
        t0: ms(10),
    };
    let draw = draw_of(&effects, V);
    assert_eq!(draw.by, offset_at(&before, ms(110)));
    assert!(draw.by < -50.0, "{}", draw.by);
    assert_eq!(
        draw.glide,
        Some(Segment {
            o0: 0.0,
            v0: -500.0,
            t0: ms(110),
        })
    );
}

#[test]
fn a_view_seated_at_the_bottom_glides_no_more() {
    let (mut views, _) = gliding_v();
    let attempt = views.rows[&V].attempt;
    on(
        &mut views,
        Event::Seated {
            view: V,
            attempt,
            position: Position::Follow,
            used: 0.0,
            caret: None,
            thumb: None,
        },
    );
    assert_eq!(work(&views), Owed::nothing());
    assert_eq!(draw_of(&on(&mut views, changed()), V).glide, None);
}

#[test]
fn a_wheel_turn_counts_whole_lines_and_carries_the_rest() {
    let mut views = showing(&[V]);
    let turn = |views: &mut Views, by: f64| {
        on(
            views,
            Event::Wheel {
                view: V,
                by,
                point: POINT,
                mods: Mods::default(),
                at: ms(7),
            },
        )
    };
    let effects = turn(&mut views, 1.5 * ROW_PT);
    let [Effect::Turn {
        view,
        event,
        lines,
        by,
        at,
    }] = effects[..]
    else {
        panic!("{effects:?}");
    };
    assert_eq!((view, lines, by, at), (V, 1, 1.5 * ROW_PT, ms(7)));
    assert_eq!(
        (event.button, event.action),
        (MouseButton::Wheel, MouseAction::Up),
        "toward older output"
    );
    // 9 CSS px at 2× on 8 px cells is column 2; 12 at 2× on 10 is row 2.
    assert_eq!((event.col, event.row, event.x, event.y), (2, 2, 9, 12));
    // The half line carried makes the next half a whole one.
    assert!(matches!(
        turn(&mut views, 0.5 * ROW_PT)[..],
        [Effect::Turn { lines: 1, .. }]
    ));
    let effects = turn(&mut views, -0.5 * ROW_PT);
    let [Effect::Turn {
        event, lines: 0, ..
    }] = effects[..]
    else {
        panic!("{effects:?}");
    };
    assert_eq!(event.action, MouseAction::Down);
}

#[test]
fn a_turn_with_shift_carries_no_part_of_a_line() {
    let mut views = showing(&[V]);
    let shift = Mods {
        shift: true,
        ..Mods::default()
    };
    let lines = |effects: Vec<Effect>| match effects[..] {
        [Effect::Turn { lines, .. }] => lines,
        _ => panic!("{effects:?}"),
    };
    assert_eq!(
        lines(on(&mut views, wheel(0.5 * ROW_PT, Mods::default(), 1))),
        0
    );
    assert_eq!(
        lines(on(&mut views, wheel(0.75 * ROW_PT, shift, 2))),
        0,
        "the screen reads none of it"
    );
    assert_eq!(
        lines(on(&mut views, wheel(0.5 * ROW_PT, Mods::default(), 3))),
        1,
        "the half line before it is still carried, and nothing of it"
    );
}

#[test]
fn a_wheel_over_a_hidden_view_or_with_no_metrics_turns_nothing() {
    let wheel = Event::Wheel {
        view: V,
        by: 10.0,
        point: POINT,
        mods: Mods::default(),
        at: ms(1),
    };
    let mut views = Views::new(SIZE, PHASE);
    on(&mut views, laid(vec![(V, SIZE)]));
    assert!(on(&mut views, wheel.clone()).is_empty(), "no metrics");
    let mut views = showing(&[V]);
    on(&mut views, laid(Vec::new()));
    assert!(on(&mut views, wheel).is_empty(), "hidden");
}

#[test]
fn a_freed_terminal_releases_every_view_shown_or_hidden() {
    let mut views = showing(&[W, V]);
    on(&mut views, laid(vec![(W, SIZE)]));
    let effects = on(&mut views, Event::Free);
    assert_eq!(effects, [Effect::Release(V), Effect::Release(W)]);
    assert!(on(&mut views, changed()).is_empty());
}

#[test]
fn a_cell_under_the_pointer_is_clamped_to_the_screen() {
    let grid = Grid { cols: 10, rows: 5 };
    let at = |x, y| cell_at(CssPoint { x, y }, METRICS, grid);
    assert_eq!(at(0.0, 0.0), GridPoint { col: 0, row: 0 });
    assert_eq!(at(3.9, 4.9), GridPoint { col: 0, row: 0 });
    assert_eq!(at(4.0, 5.0), GridPoint { col: 1, row: 1 });
    assert_eq!(at(-7.0, f64::NAN), GridPoint { col: 0, row: 0 });
    assert_eq!(at(1000.0, 1000.0), GridPoint { col: 9, row: 4 });
}

// ---- seat, on a real screen ----

/// 4 columns × 2 rows, `limit` rows of history, LNM so a line feed also
/// returns.
fn emulator(limit: usize) -> VtEmulator {
    VtEmulator::new(Setup {
        cols: 4,
        rows: 2,
        scrollback: limit,
        palette: Palette {
            foreground: [255; 3],
            background: [0; 3],
            cursor: [255; 3],
            ansi: [[128; 3]; 16],
        },
        new_line_mode: true,
        cursor_blink: false,
    })
}

/// Gives the emulator every byte, however many it takes a call.
fn feed(em: &mut VtEmulator, mut bytes: &[u8]) {
    while !bytes.is_empty() {
        let taken = em.process(bytes).unwrap_or(bytes.len());
        bytes = &bytes[taken..];
    }
}

/// Lines `from..to`, each its own number, on their own lines.
fn print(em: &mut VtEmulator, lines: std::ops::Range<u64>) {
    for line in lines {
        feed(em, format!("{line}\n").as_bytes());
    }
}

/// An emulator with lines 0 to 19 printed (`n` on line `n`), the screen
/// below them.
fn twenty(limit: usize) -> VtEmulator {
    let mut em = emulator(limit);
    print(&mut em, 0..20);
    em.close_frame();
    em
}

/// A draw of a view as large as the screen, 4 × 2, at `position` owing
/// `by` points.
fn draw(position: Position, by: f64) -> Draw {
    Draw {
        view: V,
        attempt: Attempt::default(),
        position,
        by,
        cols: 4,
        rows: 2,
        metrics: Some(METRICS),
        glide: None,
        cursor: CursorLook::Unfocused,
        preedit: None,
        jump: None,
        reveal: None,
        found: None,
        highlights: Vec::new(),
        link: None,
        bar: Bar::default(),
    }
}

fn seat_on(em: &VtEmulator, draw: &Draw) -> Position {
    seat(&em.view(), draw, em.wipes()).position
}

fn line_of(position: Position) -> Option<(u64, f64)> {
    match position {
        Position::Pinned { top, into, .. } => Some((top.line.0, into)),
        Position::Follow => None,
    }
}

#[test]
fn a_following_view_owing_nothing_follows() {
    let em = twenty(100);
    let seated = seat(&em.view(), &draw(Position::Follow, 0.0), em.wipes());
    assert_eq!(seated.position, Position::Follow);
    assert_eq!(seated.viewport, Viewport::Bottom);
}

#[test]
fn a_scroll_up_pins_and_one_down_to_the_bottom_follows_again() {
    let em = twenty(100);
    // 21 rows held (20 lines and the empty one the cursor is on); the
    // bottom 2-row window starts at row 19.
    let up = seat_on(&em, &draw(Position::Follow, -(3.0 * ROW_PT + 1.0)));
    assert_eq!(line_of(up), Some((15, 4.0)));
    let down = seat_on(&em, &draw(up, 2.0 * ROW_PT));
    assert_eq!(line_of(down), Some((17, 4.0)));
    assert_eq!(
        seat_on(&em, &draw(down, 2.0 * ROW_PT - 4.0)),
        Position::Follow
    );
    assert_eq!(seat_on(&em, &draw(up, 1000.0)), Position::Follow);
    // Down from the bottom stays there.
    assert_eq!(
        seat_on(&em, &draw(Position::Follow, 10.0)),
        Position::Follow
    );
}

#[test]
fn a_view_less_than_half_a_point_short_of_the_bottom_follows() {
    let em = twenty(100);
    // The bottom window's top is row 19: line 19, 0 points into it.
    let short = |points: f64| seat_on(&em, &draw(pinned(18, ROW_PT - points), 0.0));
    assert_eq!(short(0.3), Position::Follow);
    assert_eq!(line_of(short(1.0)), Some((18, ROW_PT - 1.0)));
}

#[test]
fn a_thumb_s_jump_stands_the_view_as_far_down_the_rows_owing_nothing() {
    let em = twenty(100);
    // Rows 0 to 19 the bottom window's top: 19 rows to go down.
    let jump = |down: f64, by: f64| {
        let mut draw = draw(pinned(3, 2.0), by);
        draw.jump = Some(down);
        seat_on(&em, &draw)
    };
    assert_eq!(line_of(jump(0.0, 7.0)), Some((0, 0.0)));
    assert_eq!(line_of(jump(0.5, -7.0)), Some((10, 0.0)));
    assert_eq!(jump(1.0, 0.0), Position::Follow);
    assert_eq!(line_of(jump(-3.0, 0.0)), Some((0, 0.0)));
}

/// `V`, one row high at line 3 and owing 2 points, its thumb dragged `down`
/// the rows of `em`: the views, what they waited for and its draw at the row
/// chosen.
fn chosen(em: &mut VtEmulator, down: f64, reveal: Option<Reveal>) -> (Views, jump::Wanted, Draw) {
    let one = Grid { cols: 4, rows: 1 };
    let mut views = measured(one);
    let effects = on(&mut views, laid(vec![(V, one)]));
    seated(&mut views, &effects, pinned(3, 0.0));
    views.observe(seating::Screen {
        alt: false,
        wipes: em.wipes(),
        pending: false,
        cols: 4,
        rows: 2,
    });
    let row = views.rows.get_mut(&V).expect("shown");
    row.jump = Some(jump::Intent::to(down, em.wipes()));
    row.owed = 2.0;
    row.reveal = reveal;
    let wanted = views.wanted(V).expect("a height to wait for");
    let mut height = em
        .view_for_step(4)
        .exact_height(None)
        .expect("a history to count");
    let ExactStep::Done(rows) = em.count_exact(&mut height) else {
        panic!("so few lines are one portion");
    };
    let place = views.place(&wanted, &rows).expect("a row chosen");
    assert!(matches!(place, jump::Place::Row(_)), "{place:?}");
    let answer = jump::Answer::Placed(place);
    let draw = draw_of(&on(&mut views, Event::Jumped { wanted, answer }), V);
    assert_eq!(draw.jump, Some(down));
    (views, wanted, draw)
}

#[test]
fn a_row_that_cannot_be_told_refuses_the_jump_and_shows_the_view_where_it_stood() {
    // Row 19 of 21, still live; the shorter screen has none at its place.
    let mut em = twenty(100);
    let mut other = emulator(100);
    print(&mut other, 0..10);
    other.close_frame();
    let hit = Reveal {
        hit: hit(5, 0, 5),
        from: None,
        replaced: false,
    };
    for reveal in [None, Some(hit)] {
        let (mut views, wanted, draw) = chosen(&mut em, 0.95, reveal);
        let screen = other.view_for_step(4);
        let stamp = views.stamp(&screen, other.wipes());
        let Some(seating::Outcome::Refused(refused)) =
            views.seat_frame(&screen, &draw, stamp, other.wipes())
        else {
            panic!("no row to stand at");
        };
        assert_eq!(refused, wanted);
        on(&mut views, Event::Undrawn { view: V });

        let answer = jump::Answer::Refused(Refusal::Untold);
        let effects = on(&mut views, Event::Jumped { wanted, answer });
        assert_eq!(drawn(&effects), [V]);
        let shown = draw_of(&effects, V);
        assert_eq!((shown.jump, shown.reveal), (None, draw.reveal));
        assert_eq!((shown.position, shown.by), (pinned(3, 0.0), 2.0));
        assert_eq!(views.wanted(V), None, "not looked for again");
        assert!(on(&mut views, Event::Jumped { wanted, answer }).is_empty());
    }
}

#[test]
fn a_row_that_left_takes_the_jump_to_the_oldest_one_held() {
    let mut em = twenty(30);
    let (mut views, _, draw) = chosen(&mut em, 0.1, None);
    // Row 2, printed over until it leaves.
    let mut next = 20;
    while em.view().first() <= LineNo(2) {
        print(&mut em, next..next + 1);
        em.close_frame();
        next += 1;
    }
    let screen = em.view_for_step(4);
    let stamp = views.stamp(&screen, em.wipes());
    let Some(seating::Outcome::Ready(at)) =
        views.seat_frame(&screen, &draw, stamp, em.wipes())
    else {
        panic!("a row that left is no refusal");
    };
    assert_eq!(line_of(at.position), Some((screen.first().0, 0.0)));
}

#[test]
fn a_view_with_fewer_rows_below_its_top_than_it_shows_shows_the_newest() {
    // Lines 0 to 8 and the empty one after them: one row from line 9 on.
    let mut em = emulator(100);
    print(&mut em, 0..9);
    em.close_frame();
    let tall = Grid { cols: 4, rows: 3 };
    let mut views = measured(tall);
    let draw = draw_of(&on(&mut views, laid(vec![(V, tall)])), V);
    let screen = em.view_for_step(4);
    let seat = seating::Seat {
        seated: draw.seated(pinned(9, 0.0)),
        stamp: views.stamp(&screen, em.wipes()),
    };
    let (whole, _) = views
        .gather(&screen, &draw, &seat, em.wipes(), &Painted::default())
        .expect("every row is in memory");
    let lines: Vec<u64> = whole.rows.iter().map(|row| row.id().line.0).collect();
    assert_eq!(lines, [7, 8, 9]);
    assert!(whole.placement.bottom, "it stands at the bottom");
}

#[test]
fn a_view_is_clamped_at_the_first_row_held() {
    let em = twenty(100);
    let top = seat_on(&em, &draw(pinned(3, 2.0), -1000.0));
    assert_eq!(line_of(top), Some((0, 0.0)));
}

#[test]
fn output_never_moves_a_pinned_view() {
    let mut em = twenty(100);
    let at = seat_on(&em, &draw(pinned(5, 2.0), 0.0));
    print(&mut em, 20..40);
    em.close_frame();
    assert_eq!(seat_on(&em, &draw(at, 0.0)), at);
    assert_eq!(line_of(at), Some((5, 2.0)));
}

#[test]
fn eviction_keeps_the_line_read_until_it_goes_then_the_oldest_held() {
    let mut em = twenty(30);
    let at = seat_on(&em, &draw(pinned(12, 3.0), 0.0));
    // Printed until the history evicts its first lines, but not 12.
    let mut next = 20;
    while em.view().first() == LineNo(0) {
        print(&mut em, next..next + 1);
        em.close_frame();
        next += 1;
    }
    assert!(em.view().first() <= LineNo(12), "{:?}", em.view().first());
    let kept = seat_on(&em, &draw(at, 0.0));
    assert_eq!(line_of(kept), Some((12, 3.0)), "its line is still held");
    // Printed until 12 goes too.
    while em.view().first() <= LineNo(12) {
        print(&mut em, next..next + 1);
        em.close_frame();
        next += 1;
    }
    let oldest = seat_on(&em, &draw(kept, 0.0));
    assert_eq!(
        line_of(oldest),
        Some((em.view().first().0, 0.0)),
        "the oldest line held"
    );
}

#[test]
fn a_gliding_view_is_seated_where_it_stands_when_the_screen_changes() {
    const SMALL: Grid = Grid { cols: 4, rows: 2 };
    let mut em = twenty(30);
    let mut views = Views::new(SMALL, PHASE);
    on(&mut views, Event::Metrics(METRICS));
    let effects = on(
        &mut views,
        laid_beside(ScrollerStyle::Overlay, vec![(V, SMALL)]),
    );
    seated(&mut views, &effects, pinned(10, 0.0));
    let effects = on(
        &mut views,
        Event::Scrolled {
            view: V,
            by: 0.0,
            at: ms(5),
        },
    );
    seated(&mut views, &effects, pinned(10, 0.0));
    // Toward newer output, from line 10.
    let effects = on(
        &mut views,
        Event::Glided {
            view: V,
            v: -400.0,
            at: ms(10),
        },
    );
    seated(&mut views, &effects, pinned(10, 0.0));
    let glide = Segment {
        o0: 0.0,
        v0: 400.0,
        t0: ms(10),
    };
    // The screen's change at 110 ms, V's draw answered as seated on `em`.
    let changed_on = |views: &mut Views, em: &VtEmulator| {
        let effects = on(views, Event::Changed { at: ms(110) });
        let draw = draw_of(&effects, V);
        let position = seat_on(em, &draw);
        on(
            views,
            Event::Seated {
                view: V,
                attempt: draw.attempt,
                position,
                used: draw.by,
                caret: None,
                thumb: None,
            },
        );
        (draw, position)
    };

    let (draw, shown) = changed_on(&mut views, &em);
    assert_eq!(draw.by, offset_at(&glide, ms(110)), "the distance gone");
    let again = draw.glide.expect("it glides on");
    assert_eq!(again.t0, ms(110));
    for at in [ms(300), ms(1000)] {
        let along = draw.by + offset_at(&again, at);
        assert!(
            (along - offset_at(&glide, at)).abs() < 1e-9,
            "the same glide at {at:?}"
        );
    }
    assert!(again.stops_at().abs_diff(glide.stops_at()) < Duration::from_micros(1));
    let Some((line, _)) = line_of(shown) else {
        panic!("pinned: {shown:?}")
    };
    assert!(line > 12, "glided on to line {line}");

    // Printed until the history evicts the line it began on, not the one
    // it shows.
    let mut next = 20;
    while em.view().first() <= LineNo(10) {
        print(&mut em, next..next + 1);
        em.close_frame();
        next += 1;
    }
    assert!(em.view().first() < LineNo(line));
    let (_, kept) = changed_on(&mut views, &em);
    assert_eq!(kept, shown, "the line it shows");
}

#[test]
fn after_ed3_a_view_keeps_its_line_if_reprinted_else_follows() {
    let mut em = emulator(100);
    let output: Vec<u8> = (0..20)
        .flat_map(|n| format!("line {n}\n").into_bytes())
        .collect();
    feed(&mut em, &output);
    em.close_frame();
    let at = seat_on(&em, &draw(pinned(6, 1.0), 0.0));
    // A program that redraws its whole output: the reprint keeps the lines.
    feed(&mut em, b"\x1b[2J\x1b[H\x1b[3J");
    feed(&mut em, &output);
    em.close_frame();
    assert_eq!(em.wipes(), 1);
    let kept = seat_on(&em, &draw(at, 0.0));
    assert_eq!(line_of(kept), Some((6, 1.0)), "the line read is back");
    let Position::Pinned { wipes, .. } = kept else {
        unreachable!()
    };
    assert_eq!(wipes, 1, "seated as the history stands now");
    // Wiped and not printed again: back to the bottom.
    feed(&mut em, b"\x1b[2J\x1b[H\x1b[3Jother\n");
    em.close_frame();
    assert_eq!(seat_on(&em, &draw(kept, 0.0)), Position::Follow);
}

#[test]
fn a_resize_keeps_the_line_read() {
    let mut em = emulator(100);
    // Line 5 is 12 cells: three rows at 4 columns.
    let mut output = Vec::new();
    for line in 0..20 {
        let text = if line == 5 {
            "abcdefghijkl".to_string()
        } else {
            line.to_string()
        };
        output.extend(format!("{text}\n").into_bytes());
    }
    feed(&mut em, &output);
    em.close_frame();
    let third = Position::Pinned {
        top: RowId {
            line: LineNo(5),
            sub: 2,
        },
        cell: None,
        into: 0.0,
        wipes: 0,
        revealed: false,
    };
    let at = seat_on(&em, &draw(third, 0.0));
    assert_eq!(at, third);
    // At 8 columns the line has two rows: its last stands for its third.
    em.resize(8, 2);
    let Position::Pinned { top, .. } = seat_on(&em, &draw(at, 0.0)) else {
        panic!("still pinned");
    };
    assert_eq!(top.line, LineNo(5));
    let view = em.view();
    let index = view.index_of(top);
    assert_eq!(
        view.rows(index..index + 1).next().map(|row| row.start),
        Some(8)
    );
}

#[test]
fn a_taller_view_follows_sooner() {
    let em = twenty(100);
    let pinned_at = pinned(16, 0.0);
    assert_eq!(seat_on(&em, &draw(pinned_at, 0.0)), pinned_at);
    let tall = Draw {
        rows: 6,
        ..draw(pinned_at, 0.0)
    };
    assert_eq!(
        seat_on(&em, &tall),
        Position::Follow,
        "row 16 is in its bottom"
    );
}

#[test]
fn a_pinned_view_shows_its_row_and_its_glide_in_physical_px() {
    let em = twenty(100);
    let segment = Segment {
        o0: 0.0,
        v0: -100.0,
        t0: ms(3),
    };
    let top = RowId {
        line: LineNo(10),
        sub: 0,
    };
    let still = seat(&em.view(), &draw(pinned(10, 1.5), 0.0), 0);
    assert_eq!(
        still.viewport,
        Viewport::At {
            top,
            offset_px: 3.0
        }
    );
    let gliding = Draw {
        glide: Some(segment),
        ..draw(pinned(10, 1.5), 0.0)
    };
    assert_eq!(
        seat(&em.view(), &gliding, 0).viewport,
        Viewport::Glide {
            top,
            offset_px: 3.0,
            segment: Segment {
                o0: 0.0,
                v0: -200.0,
                t0: ms(3),
            },
            stop: ms(3) + stops_after(100.0),
            row_px: 10.0,
        }
    );
    assert!(
        stops_after(100.0) < stops_after(200.0),
        "it stops where the glide in points does, sooner than its px would"
    );
    let following = Draw {
        glide: Some(segment),
        ..draw(Position::Follow, 0.0)
    };
    assert_eq!(
        seat(&em.view(), &following, 0).viewport,
        Viewport::Bottom,
        "only a pinned view glides"
    );
}

// ---- seat, at a view's own width ----

/// Lines `lines`, each its number in four digits: one row at the screen's
/// 4 columns, two at 2.
fn print4(em: &mut VtEmulator, lines: std::ops::Range<u64>) {
    for line in lines {
        feed(em, format!("{line:04}\n").as_bytes());
    }
}

/// Where `draw`'s view stands, seated on the screen as a view 2 columns
/// wide reads it.
fn seat_at_2(em: &mut VtEmulator, draw: &Draw) -> Position {
    let wipes = em.wipes();
    let draw = Draw {
        cols: 2,
        ..draw.clone()
    };
    seat(&em.view_at(2), &draw, wipes).position
}

/// Pinned on row `sub` of line `line`, `into` points down it.
fn pinned_on(line: u64, sub: u32, into: f64) -> Position {
    Position::Pinned {
        top: RowId {
            line: LineNo(line),
            sub,
        },
        cell: None,
        into,
        wipes: 0,
        revealed: false,
    }
}

#[test]
fn a_pinned_view_keeps_its_line_at_its_own_width() {
    // The history keeps 300 rows as they arrived: its first block closed,
    // line 280 in the next.
    let mut em = emulator(300);
    print4(&mut em, 0..300);
    em.close_frame();
    // A row down from line 280's top: its second row, at 2 columns.
    let at = seat_at_2(&mut em, &draw(pinned(280, 1.0), ROW_PT));
    assert_eq!(at, pinned_on(280, 1, 1.0));
    // More output evicts the oldest lines and grows the newest block.
    let first = em.view().first();
    print4(&mut em, 300..350);
    em.close_frame();
    assert!(em.view().first() > first, "evicted");
    assert_eq!(seat_at_2(&mut em, &draw(at, 0.0)), at, "on its row");
    // Where it stands, among the rows the view walks from the top.
    let view = em.view_at(2);
    let ids: Vec<RowId> = view.rows(0..view.held()).map(|row| row.id).collect();
    assert_eq!(ids.len(), view.held());
    let Position::Pinned { top, .. } = at else {
        unreachable!()
    };
    assert_eq!(ids[view.index_of(top)], top);
}

#[test]
fn at_another_width_eviction_keeps_the_line_then_the_oldest_and_ed3_that_drops_it_follows() {
    let mut em = emulator(30);
    print4(&mut em, 0..20);
    em.close_frame();
    let at = seat_at_2(&mut em, &draw(pinned_on(12, 1, 3.0), 0.0));
    assert_eq!(at, pinned_on(12, 1, 3.0));
    // Printed until the history evicts its first lines, but not 12.
    let mut next = 20;
    while em.view().first() == LineNo(0) {
        print4(&mut em, next..next + 1);
        em.close_frame();
        next += 1;
    }
    assert!(em.view().first() <= LineNo(12), "{:?}", em.view().first());
    let kept = seat_at_2(&mut em, &draw(at, 0.0));
    assert_eq!(kept, at, "its line is still held");
    // Printed until 12 goes too.
    while em.view().first() <= LineNo(12) {
        print4(&mut em, next..next + 1);
        em.close_frame();
        next += 1;
    }
    let oldest = seat_at_2(&mut em, &draw(kept, 0.0));
    assert_eq!(
        oldest,
        pinned_on(em.view().first().0, 0, 0.0),
        "the oldest line held, at its top"
    );

    // Lines of 6 cells: three rows each at 2 columns.
    let mut em = emulator(100);
    let output: Vec<u8> = (0..20)
        .flat_map(|n| format!("line{n:02}\n").into_bytes())
        .collect();
    feed(&mut em, &output);
    em.close_frame();
    let at = seat_at_2(&mut em, &draw(pinned_on(6, 2, 1.0), 0.0));
    assert_eq!(at, pinned_on(6, 2, 1.0));
    // A program that redraws its whole output: the reprint keeps the line.
    feed(&mut em, b"\x1b[2J\x1b[H\x1b[3J");
    feed(&mut em, &output);
    em.close_frame();
    let kept = seat_at_2(&mut em, &draw(at, 0.0));
    let Position::Pinned {
        top, into, wipes, ..
    } = kept
    else {
        panic!("still pinned: {kept:?}")
    };
    assert_eq!((top.line, top.sub, into, wipes), (LineNo(6), 2, 1.0, 1));
    // Wiped and not printed again: back to the bottom.
    feed(&mut em, b"\x1b[2J\x1b[H\x1b[3Jother\n");
    em.close_frame();
    assert_eq!(seat_at_2(&mut em, &draw(kept, 0.0)), Position::Follow);
}

#[test]
fn shift_page_keys_page_a_view_by_its_rows_less_one() {
    let mut views = showing(&[V]);
    let page = |toward| Event::Page {
        view: V,
        toward,
        at: ms(1),
    };
    let effects = on(&mut views, page(Page::Up));
    assert_eq!(
        draw_of(&effects, V).by,
        -23.0 * ROW_PT,
        "toward older output"
    );
    seated(&mut views, &effects, pinned(10, 0.0));
    let effects = on(&mut views, page(Page::Down));
    assert_eq!(draw_of(&effects, V).by, 23.0 * ROW_PT);
    // No cell known yet: no row to page by.
    let mut views = Views::new(SIZE, PHASE);
    on(&mut views, laid(vec![(V, SIZE)]));
    assert!(on(&mut views, page(Page::Up)).is_empty());
}

/// The blink's timer `work` owes, if it owes one.
fn blink_timer(views: &Views) -> Option<Attempt> {
    work(views).into_iter().find_map(|work| match work {
        Work::After(delay, Event::Blinked(attempt)) => {
            assert_eq!(delay, PHASE, "how long the cursor stays as it is");
            Some(attempt)
        }
        _ => None,
    })
}

const SHOWN: CursorLook = CursorLook::Focused { on: true };
const HIDDEN: CursorLook = CursorLook::Focused { on: false };

#[test]
fn the_view_with_the_focus_draws_the_cursor_blinking_and_every_other_hollow() {
    let mut views = showing(&[V, W]);
    assert_eq!(
        draw_of(&on(&mut views, changed()), V).cursor,
        CursorLook::Unfocused
    );
    assert_eq!(blink_timer(&views), None, "no view has the focus");
    let effects = on(&mut views, Event::Focus { view: V, on: true });
    assert_eq!(refreshed(&effects), [V]);
    assert_eq!(refresh_of(&effects, V).cursor, SHOWN);
    assert!(
        effects.contains(&Effect::Focused(true)),
        "the program hears"
    );
    let first = blink_timer(&views).expect("it blinks");
    let effects = on(&mut views, Event::Blinked(first));
    assert_eq!(refresh_of(&effects, V).cursor, HIDDEN);
    let second = blink_timer(&views).expect("on and on");
    assert_ne!(second, first);
    assert!(
        on(&mut views, Event::Blinked(first)).is_empty(),
        "a late timer"
    );
    let effects = on(&mut views, Event::Blinked(second));
    assert_eq!(refresh_of(&effects, V).cursor, SHOWN);
    // The focus moves to W: both draw the cursor anew; the terminal still
    // has it.
    let effects = on(&mut views, Event::Focus { view: W, on: true });
    assert_eq!(refreshed(&effects), [V, W]);
    assert_eq!(refresh_of(&effects, V).cursor, CursorLook::Unfocused);
    assert_eq!(refresh_of(&effects, W).cursor, SHOWN);
    assert!(!effects
        .iter()
        .any(|effect| matches!(effect, Effect::Focused(_))));
    assert!(
        on(&mut views, Event::Focus { view: V, on: false }).is_empty(),
        "V had none"
    );
    let effects = on(&mut views, Event::Focus { view: W, on: false });
    assert_eq!(refresh_of(&effects, W).cursor, CursorLook::Unfocused);
    assert!(effects.contains(&Effect::Focused(false)));
    assert_eq!(blink_timer(&views), None);
}

#[test]
fn the_cursor_shows_anew_as_the_person_writes_or_composes_and_not_for_the_deck() {
    let mut views = showing(&[V]);
    on(&mut views, Event::Focus { view: V, on: true });
    let hide = |views: &mut Views| {
        let blink = blink_timer(views).expect("it blinks");
        on(views, Event::Blinked(blink));
    };
    hide(&mut views);
    let before = blink_timer(&views);
    assert!(on(&mut views, Event::Wrote(Writer::Deck)).is_empty());
    assert_eq!(
        blink_timer(&views),
        before,
        "the deck's text: the blink goes on"
    );
    let effects = on(&mut views, Event::Wrote(Writer::Person));
    assert_eq!(draw_of(&effects, V).cursor, SHOWN);
    assert_ne!(blink_timer(&views), before, "counted from now");
    hide(&mut views);
    let compose = Event::Preedit {
        view: V,
        text: "に".into(),
    };
    assert_eq!(refresh_of(&on(&mut views, compose), V).cursor, SHOWN);
}

#[test]
fn a_steady_cursor_the_program_asks_for_shows_in_the_view_with_the_focus_and_owes_no_timer() {
    let mut views = showing(&[V, W]);
    on(&mut views, Event::Focus { view: V, on: true });
    let blink = blink_timer(&views).expect("it blinks");
    on(&mut views, Event::Blinked(blink));
    let late = blink_timer(&views).expect("hidden until its timer");
    // Asked in the blink's hidden phase: shown as the screen changes.
    assert!(
        on(&mut views, Event::Blinks(false)).is_empty(),
        "drawn by the screen's change"
    );
    assert_eq!(draw_of(&on(&mut views, changed()), V).cursor, SHOWN);
    assert_eq!(blink_timer(&views), None, "a steady cursor owes no timer");
    assert!(
        on(&mut views, Event::Blinked(late)).is_empty(),
        "a late timer"
    );
    assert!(on(&mut views, Event::Blinks(false)).is_empty());
    // The person writes and composes, the focus moves: it stays steady.
    let wrote = on(&mut views, Event::Wrote(Writer::Person));
    assert_eq!(draw_of(&wrote, V).cursor, SHOWN);
    let compose = Event::Preedit {
        view: V,
        text: "に".into(),
    };
    assert_eq!(refresh_of(&on(&mut views, compose), V).cursor, SHOWN);
    let effects = on(&mut views, Event::Focus { view: W, on: true });
    assert_eq!(refresh_of(&effects, V).cursor, CursorLook::Unfocused);
    assert_eq!(refresh_of(&effects, W).cursor, SHOWN);
    assert_eq!(blink_timer(&views), None);
}

#[test]
fn a_cursor_the_program_asks_to_blink_again_blinks_at_once_from_shown() {
    let mut views = showing(&[V]);
    on(&mut views, Event::Focus { view: V, on: true });
    let before = blink_timer(&views).expect("it blinks");
    on(&mut views, Event::Blinks(false));
    on(&mut views, Event::Blinks(true));
    let blink = blink_timer(&views).expect("it blinks again");
    assert_ne!(blink, before, "counted from now");
    assert!(
        on(&mut views, Event::Blinked(before)).is_empty(),
        "the timer of the blink before"
    );
    assert_eq!(draw_of(&on(&mut views, changed()), V).cursor, SHOWN);
    assert_eq!(
        refresh_of(&on(&mut views, Event::Blinked(blink)), V).cursor,
        HIDDEN
    );
}

#[test]
fn a_blinking_cursor_the_program_asks_to_blink_goes_on_as_it_was() {
    let mut views = showing(&[V]);
    on(&mut views, Event::Focus { view: V, on: true });
    let blink = blink_timer(&views).expect("it blinks");
    on(&mut views, Event::Blinked(blink));
    let owed = blink_timer(&views);
    // Every frame of output asks again: it restarts nothing.
    assert!(on(&mut views, Event::Blinks(true)).is_empty());
    assert_eq!(
        blink_timer(&views),
        owed,
        "output does not restart the blink"
    );
    assert_eq!(draw_of(&on(&mut views, changed()), V).cursor, HIDDEN);
}

#[test]
fn what_an_input_method_composes_is_drawn_in_its_view_until_it_is_empty() {
    let mut views = showing(&[V, W]);
    let compose = |view, text: &str| Event::Preedit {
        view,
        text: text.into(),
    };
    let effects = on(&mut views, compose(V, "にほ"));
    assert_eq!(refreshed(&effects), [V], "its view alone");
    assert_eq!(refresh_of(&effects, V).preedit.as_deref(), Some("にほ"));
    assert_eq!(
        draw_of(&on(&mut views, changed()), V).preedit.as_deref(),
        Some("にほ")
    );
    assert_eq!(refresh_of(&on(&mut views, compose(V, "")), V).preedit, None);
}

fn caret(row: u16, col: u16) -> Caret {
    Caret { row, col }
}

/// `view` drawn at the bottom, its text input at `caret`.
fn seated_at(views: &mut Views, view: ViewId, caret: Option<Caret>) -> Vec<Effect> {
    let attempt = views.rows[&view].attempt;
    on(
        views,
        Event::Seated {
            view,
            attempt,
            position: Position::Follow,
            used: 0.0,
            caret,
            thumb: None,
        },
    )
}

#[test]
fn where_the_text_input_stands_is_told_for_the_view_with_the_focus_as_it_moves() {
    let mut views = showing(&[V, W]);
    assert!(
        seated_at(&mut views, V, Some(caret(0, 2))).is_empty(),
        "no focus"
    );
    on(&mut views, Event::Focus { view: V, on: true });
    assert_eq!(
        seated_at(&mut views, V, Some(caret(0, 2))),
        [Effect::Caret {
            view: V,
            caret: caret(0, 2)
        }]
    );
    assert!(
        seated_at(&mut views, V, Some(caret(0, 2))).is_empty(),
        "unmoved"
    );
    assert!(
        seated_at(&mut views, V, None).is_empty(),
        "its line not shown"
    );
    assert!(
        seated_at(&mut views, W, Some(caret(1, 1))).is_empty(),
        "W has no focus"
    );
    assert_eq!(
        seated_at(&mut views, V, Some(caret(1, 0))),
        [Effect::Caret {
            view: V,
            caret: caret(1, 0)
        }]
    );
    // The focus goes away and comes back: told anew.
    on(&mut views, Event::Focus { view: W, on: true });
    on(&mut views, Event::Focus { view: V, on: true });
    assert_eq!(
        seated_at(&mut views, V, Some(caret(1, 0))),
        [Effect::Caret {
            view: V,
            caret: caret(1, 0)
        }]
    );
}

// ---- the search ----

const PLAIN: search::SearchOptions = search::SearchOptions {
    match_case: false,
    regex: false,
    whole_word: false,
};

/// The page's `asked`th Find of `query` in `V`.
fn find(query: &str, asked: u32) -> Event {
    Event::Search {
        view: V,
        search: Search::Find {
            query: query.into(),
            options: PLAIN,
            offered: false,
            asked,
        },
    }
}

fn asked(search: Search) -> Event {
    Event::Search { view: V, search }
}

/// The main screen holds lines from `first`, its top line `live`.
fn main_screen(first: u64, live: u64) -> Event {
    Event::Buffer {
        alt: false,
        history: History {
            first: LineNo(first),
            live: LineNo(live),
            wipes: 0,
            lost: false,
        },
        shifts: Vec::new(),
        at: Duration::ZERO,
    }
}

fn hit(line: u64, start: u32, end: u32) -> search::Hit {
    search::Hit {
        line: LineNo(line),
        start,
        end,
    }
}

/// The pages asked, in order.
fn pages(effects: &[Effect]) -> Vec<SearchPage> {
    effects
        .iter()
        .filter_map(|effect| match effect {
            Effect::Page { page, .. } => Some(page.clone()),
            _ => None,
        })
        .collect()
}

/// The zone page starts asked, in order.
fn zone_froms(effects: &[Effect]) -> Vec<u64> {
    pages(effects)
        .into_iter()
        .filter_map(|page| match page.band {
            search::Band::Zone { from } => Some(from.0),
            _ => None,
        })
        .collect()
}

/// The chunks asked, in order.
fn chunks(effects: &[Effect]) -> Vec<Chunk> {
    effects
        .iter()
        .filter_map(|effect| match effect {
            Effect::Scan { chunk, .. } => Some(chunk.clone()),
            _ => None,
        })
        .collect()
}

/// The lines the zone pages and the chunks asked start from.
fn froms(effects: &[Effect]) -> (Vec<u64>, Vec<u64>) {
    (
        zone_froms(effects),
        chunks(effects).iter().map(|chunk| chunk.from.0).collect(),
    )
}

/// What the page was told of a search, in order.
fn told(effects: &[Effect]) -> Vec<Findings> {
    effects
        .iter()
        .filter_map(|effect| match effect {
            Effect::Found { findings, .. } => Some(findings.clone()),
            _ => None,
        })
        .collect()
}

/// `page` answered with `hits` in its band.
fn paged(page: &SearchPage, hits: &[search::Hit]) -> Event {
    let mut buckets: Vec<(u64, u32)> = Vec::new();
    let mut sorted = hits.to_vec();
    sorted.sort_unstable();
    for hit in &sorted {
        let bucket = search::bucket_of(hit.line);
        match buckets.last_mut() {
            Some((at, count)) if *at == bucket => *count += 1,
            _ => buckets.push((bucket, 1)),
        }
    }
    Event::Paged {
        view: V,
        page: page.clone(),
        scanned: PageScanned {
            total: sorted.len() as u64,
            skip: 0,
            hits: sorted,
            fallback: false,
            buckets,
            missed: None,
        },
    }
}

/// `page` answered with a window of `hits` among `total` hits, skipping
/// `skip` older ones.
fn paged_as(page: &SearchPage, total: u64, skip: u64, hits: &[search::Hit]) -> Event {
    let mut sorted = hits.to_vec();
    sorted.sort_unstable();
    let buckets = sorted
        .first()
        .map(|hit| vec![(search::bucket_of(hit.line), total as u32)])
        .unwrap_or_default();
    Event::Paged {
        view: V,
        page: page.clone(),
        scanned: PageScanned {
            total,
            skip,
            hits: sorted,
            fallback: false,
            buckets,
            missed: None,
        },
    }
}

/// `chunk` answered: it counts `hits` by line, and the next read starts at `next`.
fn scanned(chunk: &Chunk, hits: &[search::Hit], next: Option<u64>) -> Event {
    let mut counts: Vec<(LineNo, u32)> = Vec::new();
    let mut sorted = hits.to_vec();
    sorted.sort_unstable();
    for hit in sorted {
        match counts.last_mut() {
            Some((line, count)) if *line == hit.line => *count += 1,
            _ => counts.push((hit.line, 1)),
        }
    }
    Event::Scanned {
        view: V,
        attempt: chunk.attempt,
        scanned: Scanned {
            counts,
            resume: None,
            next: next.map(LineNo),
            wait: None,
            missed: None,
        },
    }
}

/// What the page is told of the first Find of `alpha`.
fn counted(count: u32, current: Option<u32>, scanning: bool) -> Findings {
    Findings::Counted {
        asked: 1,
        query: "alpha".into(),
        count,
        current,
        scanning,
        incomplete: false,
    }
}

/// `V` shown, the screen's top line 100 of lines from 0, drawn.
fn searchable() -> Views {
    let mut views = showing(&[V]);
    on(&mut views, main_screen(0, 100));
    on(&mut views, changed());
    views
}

/// [`searchable`], its Find of `alpha` answered with `hits` in the zone;
/// the chunk it asked.
fn searching(hits: &[search::Hit]) -> (Views, Chunk) {
    let mut views = searchable();
    let effects = on(&mut views, find("alpha", 1));
    let page = pages(&effects)[0].clone();
    on(&mut views, paged(&page, hits));
    (views, chunks(&effects)[0].clone())
}

#[test]
fn a_find_reads_the_zone_at_once_and_the_history_a_chunk_at_a_time() {
    let mut views = searchable();
    let effects = on(&mut views, find("alpha", 1));
    assert_eq!(froms(&effects), (vec![64], vec![63]));
    assert_eq!(drawn(&effects), [], "its page answer draws it");
    assert_eq!(refreshed(&effects), []);
    assert_eq!(told(&effects), [], "nothing told before the zone is read");

    let page = pages(&effects)[0].clone();
    let effects = on(&mut views, paged(&page, &[hit(100, 0, 5), hit(102, 0, 5)]));
    let draw = draw_of(&effects, V);
    assert_eq!(draw.found.map(|found| found.count()), Some(2));
    assert_eq!(told(&effects), [counted(2, Some(1), true)]);

    let (mut views, chunk) = searching(&[hit(100, 0, 5)]);
    let effects = on(&mut views, scanned(&chunk, &[hit(60, 0, 5)], Some(40)));
    assert_eq!(froms(&effects), (vec![], vec![40]), "on toward the oldest");
    assert_eq!(refreshed(&effects), [V], "a hit more, on the same rows");
    assert_eq!(drawn(&effects), []);
    assert_eq!(told(&effects), [counted(2, Some(1), true)]);
    let next = chunks(&effects)[0].clone();
    let effects = on(&mut views, scanned(&next, &[], None));
    assert_eq!(froms(&effects), (vec![], vec![]), "read to the oldest");
    assert_eq!(drawn(&effects), [], "no hit more");
    assert_eq!(refreshed(&effects), []);
    assert_eq!(told(&effects), [counted(2, Some(1), false)]);
}

#[test]
fn no_chunk_is_read_while_an_update_is_held_and_the_screen_s_next_change_reads_on() {
    let mut views = searchable();
    on(&mut views, Event::Held(true));
    let effects = on(&mut views, find("alpha", 1));
    assert_eq!(froms(&effects), (vec![], vec![]), "nothing read");
    on(&mut views, Event::Held(false));
    let effects = on(&mut views, main_screen(0, 101));
    assert_eq!(froms(&effects), (vec![64], vec![63]));
    let chunk = chunks(&effects)[0].clone();
    let page = pages(&effects)
        .into_iter()
        .find(|page| page.select == search::Select::Newest)
        .expect("a zone page");
    let _ = paged(&page, &[]);

    on(&mut views, Event::Held(true));
    let effects = on(&mut views, scanned(&chunk, &[], Some(50)));
    assert_eq!(froms(&effects), (vec![], vec![]), "held: no next chunk");
    let effects = on(&mut views, main_screen(0, 100));
    assert_eq!(zone_froms(&effects), vec![64], "its zone is read while held");
    assert!(chunks(&effects).is_empty(), "no chunk inside the update");
    on(&mut views, Event::Held(false));
    let effects = on(&mut views, main_screen(0, 100));
    assert_eq!(froms(&effects), (vec![64], vec![50]));
}

fn pending_search_chunk() -> (Views, Chunk) {
    let mut views = searchable();
    let effects = on(&mut views, find("alpha", 1));
    let page = pages(&effects)[0].clone();
    let chunk = chunks(&effects)[0].clone();
    let _ = on(&mut views, paged(&page, &[]));
    (views, chunk)
}

fn deferred_history_hit(line: u64, next: Option<u64>) -> (Views, Chunk) {
    let (mut views, chunk) = pending_search_chunk();
    on(&mut views, Event::Held(true));
    let effects = on(&mut views, scanned(&chunk, &[hit(line, 0, 5)], next));
    assert_eq!(effects, [], "nothing is read or told on an unfinished screen");
    assert!(views.rows[&V].deferred.is_some());
    (views, chunk)
}

fn immediate_history_hit(line: u64) -> Views {
    let (mut views, chunk) = pending_search_chunk();
    let effects = on(&mut views, scanned(&chunk, &[hit(line, 0, 5)], None));
    let page = pages(&effects)
        .into_iter()
        .next()
        .expect("the history hit's page");
    let _ = on(&mut views, paged(&page, &[hit(line, 0, 5)]));
    views
}

fn answer_pages_until(views: &mut Views, mut queue: std::collections::VecDeque<SearchPage>) {
    while let Some(page) = queue.pop_front() {
        let effects = on(views, paged(&page, &[]));
        queue.extend(pages(&effects));
    }
}

fn resume_history_hit(views: &mut Views, line: u64) {
    let effects = on(views, main_screen(0, 100));
    let mut queue: std::collections::VecDeque<_> = pages(&effects).into();
    assert!(chunks(&effects).is_empty(), "held: no Scan");
    assert!(!queue.is_empty(), "moved asks its pages");
    while views.rows[&V].deferred.is_some() {
        let page = queue.pop_front().expect("pages end before deferred");
        let effects = on(views, paged(&page, &[]));
        queue.extend(pages(&effects));
    }
    let page = queue.pop_front().expect("the history hit's page");
    assert!(queue.is_empty());
    let _ = on(views, paged(&page, &[hit(line, 0, 5)]));
}

fn assert_same_search(actual: &Views, expected: &Views) {
    assert_eq!(actual.rows[&V].reveals(), expected.rows[&V].reveals());
    let actual = actual.rows[&V].finding.as_ref().expect("actual finding");
    let expected = expected.rows[&V].finding.as_ref().expect("expected finding");
    assert_eq!(actual.findings(), expected.findings());
    assert_eq!(actual.found(), expected.found());
}

#[test]
fn a_deferred_scanned_hit_resumes_after_the_ready_frame_pages() {
    let baseline = immediate_history_hit(60);
    let (mut views, _) = deferred_history_hit(60, None);
    resume_history_hit(&mut views, 60);
    assert!(views.rows[&V].deferred.is_none());
    assert_same_search(&views, &baseline);
}

#[test]
fn a_deferred_scanned_waits_for_all_moved_pages() {
    let mut baseline = immediate_history_hit(60);
    let _ = on(&mut baseline, main_screen(0, 200));
    let (mut views, _) = deferred_history_hit(60, None);
    let effects = on(&mut views, main_screen(0, 200));
    let mut queue: std::collections::VecDeque<_> = pages(&effects).into();
    assert!(queue.len() >= 2, "{effects:?}");
    assert!(chunks(&effects).is_empty(), "held: no Scan");
    while queue.len() > 1 {
        let page = queue.pop_front().expect("a moved page");
        let effects = on(&mut views, paged(&page, &[]));
        assert!(views.rows[&V].deferred.is_some(), "deferred still waits");
        queue.extend(pages(&effects));
    }
    let last = queue.pop_front().expect("the last moved page");
    let effects = on(&mut views, paged(&last, &[]));
    assert!(views.rows[&V].deferred.is_none(), "deferred now applies");
    let page = pages(&effects)
        .into_iter()
        .next()
        .expect("the history hit's page");
    let _ = on(&mut views, paged(&page, &[hit(60, 0, 5)]));
    assert_same_search(&views, &baseline);
}

#[test]
fn a_stale_scanned_does_not_replace_the_deferred_one() {
    let (mut views, chunk) = deferred_history_hit(60, None);
    let stale = match scanned(&chunk, &[hit(61, 0, 5)], None) {
        Event::Scanned { view, scanned, .. } => Event::Scanned {
            view,
            attempt: chunk.attempt.next(),
            scanned,
        },
        other => other,
    };
    assert_eq!(on(&mut views, stale), []);
    assert!(matches!(
        views.rows[&V].deferred.as_ref(),
        Some((attempt, _)) if *attempt == chunk.attempt
    ));
    let baseline = immediate_history_hit(60);
    resume_history_hit(&mut views, 60);
    assert_same_search(&views, &baseline);
}

#[test]
fn a_deferred_slot_only_takes_an_expected_scanned_response() {
    let (mut views, chunk) = pending_search_chunk();
    on(&mut views, Event::Held(true));
    let stale = match scanned(&chunk, &[hit(60, 0, 5)], None) {
        Event::Scanned { view, scanned, .. } => Event::Scanned {
            view,
            attempt: chunk.attempt.next(),
            scanned,
        },
        other => other,
    };
    assert_eq!(on(&mut views, stale), []);
    assert!(views.rows[&V].deferred.is_none());
    let effects = on(&mut views, scanned(&chunk, &[hit(60, 0, 5)], None));
    assert_eq!(effects, []);
    assert!(views.rows[&V].deferred.is_some());
}

#[test]
fn a_deferred_scanned_clears_on_find_end_buffer_gone_and_free() {
    let (mut views, _) = deferred_history_hit(60, None);
    let _ = on(&mut views, find("beta", 2));
    assert!(views.rows[&V].deferred.is_none());
    assert!(matches!(
        views.rows[&V].finding.as_ref().map(Finding::findings),
        Some(Findings::Counted { query, .. }) if query == "beta"
    ));

    let (mut views, _) = deferred_history_hit(60, None);
    let effects = on(&mut views, asked(Search::End));
    assert!(views.rows[&V].deferred.is_none());
    assert!(views.rows[&V].finding.is_none());
    assert_eq!(told(&effects), [Findings::Ended { asked: 1 }]);
    let effects = on(&mut views, main_screen(0, 100));
    assert!(effects.is_empty(), "{effects:?}");

    let (mut views, _) = deferred_history_hit(60, None);
    let effects = on(&mut views, alternate());
    assert!(views.rows[&V].deferred.is_none());
    assert!(views.rows[&V].finding.is_none());
    assert_eq!(told(&effects), [Findings::Ended { asked: 1 }]);

    let (mut views, _) = deferred_history_hit(60, None);
    let _ = on(&mut views, Event::Gone(vec![V]));
    assert!(!views.rows.contains_key(&V));
    let effects = on(&mut views, main_screen(0, 100));
    assert!(effects.is_empty(), "{effects:?}");

    let (mut views, _) = deferred_history_hit(60, None);
    let effects = on(&mut views, Event::Free);
    assert!(views.rows.is_empty());
    assert!(effects
        .iter()
        .any(|effect| matches!(effect, Effect::Release(view) if *view == V)));
}

#[test]
fn a_ready_buffer_reads_pages_while_held_but_no_scan() {
    let (mut views, _) = deferred_history_hit(60, Some(50));
    let effects = on(&mut views, main_screen(0, 100));
    assert!(chunks(&effects).is_empty(), "held: no Scan");
    let mut queue: std::collections::VecDeque<_> = pages(&effects).into();
    assert!(!queue.is_empty());
    answer_pages_until(&mut views, std::mem::take(&mut queue));
    assert!(views.rows[&V].deferred.is_none());
    assert_eq!(
        views.rows[&V].finding.as_ref().map(Finding::findings),
        Some(Findings::Counted {
            asked: 1,
            query: "alpha".into(),
            count: 1,
            current: None,
            scanning: true,
            incomplete: false,
        })
    );
    on(&mut views, Event::Held(false));
    let effects = on(&mut views, main_screen(0, 100));
    assert_eq!(
        chunks(&effects).iter().map(|chunk| chunk.from).collect::<Vec<_>>(),
        vec![LineNo(50)]
    );
}

#[test]
fn a_wipe_drops_an_old_deferred_scanned_response() {
    let (mut views, _) = deferred_history_hit(60, None);
    let wipe = Event::Buffer {
        alt: false,
        history: History {
            first: LineNo(0),
            live: LineNo(100),
            wipes: 1,
            lost: false,
        },
        shifts: Vec::new(),
        at: Duration::ZERO,
    };
    let effects = on(&mut views, wipe);
    let mut queue: std::collections::VecDeque<_> = pages(&effects).into();
    assert!(!queue.is_empty());
    answer_pages_until(&mut views, std::mem::take(&mut queue));
    assert!(views.rows[&V].deferred.is_none());
    assert_eq!(
        views.rows[&V].finding.as_ref().map(Finding::findings),
        Some(Findings::Counted {
            asked: 1,
            query: "alpha".into(),
            count: 0,
            current: None,
            scanning: true,
            incomplete: false,
        })
    );
}

fn history_window_views() -> Views {
    let mut views = searchable();
    let effects = on(&mut views, find("alpha", 1));
    let zone = pages(&effects)[0].clone();
    let chunk = chunks(&effects)[0].clone();
    let _ = on(&mut views, paged(&zone, &[]));
    let effects = on(&mut views, scanned(&chunk, &[hit(60, 0, 5)], None));
    let page = pages(&effects)
        .into_iter()
        .next()
        .expect("the history selection page");
    let effects = on(&mut views, paged_as(&page, 4, 3, &[hit(60, 0, 5)]));
    seated(&mut views, &effects, Position::Follow);
    views
}

fn step_point(line: u64) -> TextPoint {
    TextPoint {
        line: LineNo(line),
        col: 0,
    }
}

#[test]
fn a_step_while_the_frame_is_unfinished_does_not_touch_it() {
    let mut views = searchable();
    let effects = on(&mut views, find("alpha", 1));
    let page = pages(&effects)[0].clone();
    let effects = on(&mut views, paged_as(&page, 3, 2, &[hit(104, 0, 5)]));
    seated(&mut views, &effects, Position::Follow);
    let finding = views.rows[&V].finding.as_ref().expect("finding");
    let before = (
        finding.findings(),
        finding.found().current(),
        views.rows[&V].reveals(),
    );
    on(&mut views, Event::Held(true));
    let effects = on(&mut views, asked(Search::Older));
    assert_eq!(effects, [], "no Page or draw on an unfinished frame");
    assert_eq!(views.rows[&V].reveals(), before.2);
    let finding = views.rows[&V].finding.as_ref().expect("finding");
    assert_eq!((finding.findings(), finding.found().current()), (before.0, before.1));
    assert!(!views.rows[&V].steps.is_empty(), "the step waits its turn");

    let mut local = searchable();
    let effects = on(&mut local, find("alpha", 1));
    let page = pages(&effects)[0].clone();
    let effects = on(
        &mut local,
        paged_as(&page, 3, 0, &[hit(100, 0, 5), hit(102, 0, 5), hit(104, 0, 5)]),
    );
    seated(&mut local, &effects, Position::Follow);
    let current = local.rows[&V]
        .finding
        .as_ref()
        .and_then(|finding| finding.found().current());
    on(&mut local, Event::Held(true));
    let effects = on(&mut local, asked(Search::Older));
    assert!(effects.is_empty(), "{effects:?}");
    assert_eq!(
        local.rows[&V]
            .finding
            .as_ref()
            .and_then(|finding| finding.found().current()),
        current
    );
    assert_eq!(local.rows[&V].reveals(), None);
}

#[test]
fn three_older_and_one_newer_after_a_held_frame_match_sequential_steps() {
    let mut reference = history_window_views();
    let effects = on(&mut reference, main_screen(0, 100));
    let moved = pages(&effects)[0].clone();
    let _ = on(&mut reference, paged(&moved, &[]));
    let effects = on(&mut reference, asked(Search::Older));
    let step_page = pages(&effects)[0].clone();
    let _ = on(
        &mut reference,
        paged_as(&step_page, 4, 0, &[hit(30, 0, 5), hit(40, 0, 5), hit(50, 0, 5)]),
    );
    assert_eq!(
        reference.rows[&V].finding.as_ref().map(Finding::findings),
        Some(Findings::Counted {
            asked: 1,
            query: "alpha".into(),
            count: 4,
            current: Some(2),
            scanning: false,
            incomplete: false,
        })
    );
    assert_eq!(reference.rows[&V].reveals(), Some(step_point(50)));
    for (search, line, place) in [
        (Search::Older, 40, 3),
        (Search::Older, 30, 4),
        (Search::Newer, 40, 3),
    ] {
        let effects = on(&mut reference, asked(search));
        assert!(pages(&effects).is_empty());
        assert_eq!(
            reference.rows[&V].finding.as_ref().map(Finding::findings),
            Some(Findings::Counted {
                asked: 1,
                query: "alpha".into(),
                count: 4,
                current: Some(place),
                scanning: false,
                incomplete: false,
            })
        );
        assert_eq!(reference.rows[&V].reveals(), Some(step_point(line)));
    }

    let mut queued = history_window_views();
    on(&mut queued, Event::Held(true));
    for _ in 0..3 {
        assert_eq!(on(&mut queued, asked(Search::Older)), []);
    }
    assert_eq!(on(&mut queued, asked(Search::Newer)), []);
    assert_eq!(
        queued.rows[&V].finding.as_ref().map(Finding::findings),
        Some(Findings::Counted {
            asked: 1,
            query: "alpha".into(),
            count: 4,
            current: Some(1),
            scanning: false,
            incomplete: false,
        })
    );
    let current = queued.rows[&V]
        .finding
        .as_ref()
        .and_then(|finding| finding.found().current());
    let effects = on(&mut queued, main_screen(0, 100));
    assert_eq!(pages(&effects).len(), 1);
    assert!(chunks(&effects).is_empty());
    let moved = pages(&effects)[0].clone();
    assert_eq!(
        queued.rows[&V].finding.as_ref().and_then(|f| f.found().current()),
        current
    );
    let effects = on(&mut queued, paged(&moved, &[]));
    let step_page = pages(&effects)[0].clone();
    let effects = on(
        &mut queued,
        paged_as(&step_page, 4, 0, &[hit(30, 0, 5), hit(40, 0, 5), hit(50, 0, 5)]),
    );
    assert!(pages(&effects).is_empty());
    assert_same_search(&queued, &reference);
}

#[test]
fn a_queued_step_before_wrote_person_stays_follow_and_a_later_step_reveals() {
    let mut views = history_window_views();
    on(&mut views, Event::Held(true));
    assert_eq!(on(&mut views, asked(Search::Older)), []);
    on(&mut views, Event::Wrote(Writer::Person));
    let effects = on(&mut views, main_screen(0, 100));
    let moved = pages(&effects)[0].clone();
    let effects = on(&mut views, paged(&moved, &[]));
    let step_page = pages(&effects)[0].clone();
    let _ = on(
        &mut views,
        paged_as(&step_page, 4, 0, &[hit(30, 0, 5), hit(40, 0, 5), hit(50, 0, 5)]),
    );
    assert_eq!(
        views.rows[&V].finding.as_ref().map(Finding::findings),
        Some(Findings::Counted {
            asked: 1,
            query: "alpha".into(),
            count: 4,
            current: Some(2),
            scanning: false,
            incomplete: false,
        })
    );
    assert_eq!(views.rows[&V].reveals(), None, "the earlier step stays quiet");
    assert_eq!(views.rows[&V].position, Position::Follow);

    let _ = on(&mut views, asked(Search::Older));
    assert_eq!(
        views.rows[&V].finding.as_ref().map(Finding::findings),
        Some(Findings::Counted {
            asked: 1,
            query: "alpha".into(),
            count: 4,
            current: Some(3),
            scanning: false,
            incomplete: false,
        })
    );
    assert_eq!(views.rows[&V].reveals(), Some(step_point(40)), "a later step reveals");
}

#[test]
fn wrote_person_during_a_step_page_suppresses_its_reveal_and_a_later_step_reveals() {
    let mut views = history_window_views();
    on(&mut views, Event::Held(true));
    assert_eq!(on(&mut views, asked(Search::Older)), []);
    let effects = on(&mut views, main_screen(0, 100));
    let moved = pages(&effects)[0].clone();
    let effects = on(&mut views, paged(&moved, &[]));
    let step_page = pages(&effects)[0].clone();
    on(&mut views, Event::Wrote(Writer::Person));
    let _ = on(
        &mut views,
        paged_as(&step_page, 4, 0, &[hit(30, 0, 5), hit(40, 0, 5), hit(50, 0, 5)]),
    );
    assert_eq!(
        views.rows[&V].finding.as_ref().map(Finding::findings),
        Some(Findings::Counted {
            asked: 1,
            query: "alpha".into(),
            count: 4,
            current: Some(2),
            scanning: false,
            incomplete: false,
        })
    );
    assert_eq!(views.rows[&V].reveals(), None);
    assert_eq!(views.rows[&V].position, Position::Follow);
    let _ = on(&mut views, asked(Search::Older));
    assert_eq!(
        views.rows[&V].finding.as_ref().map(Finding::findings),
        Some(Findings::Counted {
            asked: 1,
            query: "alpha".into(),
            count: 4,
            current: Some(3),
            scanning: false,
            incomplete: false,
        })
    );
    assert_eq!(views.rows[&V].reveals(), Some(step_point(40)));
}

#[test]
fn a_step_after_wrote_queued_before_the_ready_buffer_reveals() {
    let mut views = history_window_views();
    on(&mut views, Event::Held(true));
    assert_eq!(on(&mut views, asked(Search::Older)), []);
    on(&mut views, Event::Wrote(Writer::Person));
    assert_eq!(on(&mut views, asked(Search::Newer)), []);
    let effects = on(&mut views, main_screen(0, 100));
    let moved = pages(&effects)[0].clone();
    let effects = on(&mut views, paged(&moved, &[]));
    let first = pages(&effects)[0].clone();
    let effects = on(
        &mut views,
        paged_as(&first, 4, 0, &[hit(30, 0, 5), hit(40, 0, 5), hit(50, 0, 5)]),
    );
    assert_eq!(views.rows[&V].reveals(), None, "the earlier step stayed quiet");
    assert_eq!(
        views.rows[&V].finding.as_ref().map(Finding::findings),
        Some(Findings::Counted {
            asked: 1,
            query: "alpha".into(),
            count: 4,
            current: Some(2),
            scanning: false,
            incomplete: false,
        })
    );
    let second = pages(&effects);
    assert_eq!(second.len(), 1, "the later step asks its page");
    let _ = on(
        &mut views,
        paged_as(&second[0], 1, 0, &[hit(55, 0, 5)]),
    );
    assert_eq!(
        views.rows[&V].finding.as_ref().map(Finding::findings),
        Some(Findings::Counted {
            asked: 1,
            query: "alpha".into(),
            count: 1,
            current: Some(1),
            scanning: false,
            incomplete: false,
        })
    );
    assert_eq!(views.rows[&V].reveals(), Some(step_point(55)));
}

#[test]
fn wrote_deck_does_not_suppress_a_queued_step_s_reveal() {
    let mut views = history_window_views();
    on(&mut views, Event::Held(true));
    assert_eq!(on(&mut views, asked(Search::Older)), []);
    on(&mut views, Event::Wrote(Writer::Deck));
    let effects = on(&mut views, main_screen(0, 100));
    let moved = pages(&effects)[0].clone();
    let effects = on(&mut views, paged(&moved, &[]));
    let step_page = pages(&effects)[0].clone();
    let _ = on(
        &mut views,
        paged_as(&step_page, 4, 0, &[hit(30, 0, 5), hit(40, 0, 5), hit(50, 0, 5)]),
    );
    assert_eq!(views.rows[&V].reveals(), Some(step_point(50)));
}

fn queued_history_views() -> Views {
    let mut views = history_window_views();
    on(&mut views, Event::Held(true));
    for _ in 0..3 {
        assert_eq!(on(&mut views, asked(Search::Older)), []);
    }
    assert_eq!(on(&mut views, asked(Search::Newer)), []);
    views
}

#[test]
fn queued_steps_clear_on_find_end_buffer_gone_and_free() {
    let mut views = queued_history_views();
    let _ = on(&mut views, find("beta", 2));
    assert!(views.rows[&V].steps.is_empty());
    assert!(matches!(
        views.rows[&V].finding.as_ref().map(Finding::findings),
        Some(Findings::Counted { query, .. }) if query == "beta"
    ));

    let mut views = queued_history_views();
    let effects = on(&mut views, asked(Search::End));
    assert!(views.rows[&V].steps.is_empty());
    assert!(views.rows[&V].finding.is_none());
    assert_eq!(told(&effects), [Findings::Ended { asked: 1 }]);
    let effects = on(&mut views, main_screen(0, 100));
    assert!(effects.is_empty(), "{effects:?}");

    let mut views = queued_history_views();
    let effects = on(&mut views, alternate());
    assert!(views.rows[&V].steps.is_empty());
    assert!(views.rows[&V].finding.is_none());
    assert_eq!(told(&effects), [Findings::Ended { asked: 1 }]);

    let mut views = queued_history_views();
    let _ = on(&mut views, Event::Gone(vec![V]));
    assert!(!views.rows.contains_key(&V));
    let effects = on(&mut views, main_screen(0, 100));
    assert!(effects.is_empty(), "{effects:?}");

    let mut views = queued_history_views();
    let effects = on(&mut views, Event::Free);
    assert!(views.rows.is_empty());
    assert!(effects
        .iter()
        .any(|effect| matches!(effect, Effect::Release(view) if *view == V)));
}

#[test]
fn a_step_waits_for_deferred_scanned_pages_in_both_page_orders() {
    let run = |reverse: bool| -> Views {
        let (mut views, _) = deferred_history_hit(60, None);
        assert_eq!(on(&mut views, asked(Search::Older)), []);
        let effects = on(&mut views, main_screen(0, 200));
        let mut moved = pages(&effects);
        assert!(moved.len() >= 2, "{effects:?}");
        if reverse {
            moved.reverse();
        }
        let mut last = Vec::new();
        for page in moved {
            let before = views.rows[&V].deferred.is_some();
            last = on(&mut views, paged(&page, &[]));
            if before && views.rows[&V].deferred.is_some() {
                assert!(pages(&last).is_empty(), "no next stage before all pages");
            }
        }
        assert!(views.rows[&V].deferred.is_none());
        let selection = pages(&last)
            .into_iter()
            .next()
            .expect("the deferred selection page");
        let effects = on(
            &mut views,
            paged_as(&selection, 4, 3, &[hit(60, 0, 5)]),
        );
        let step = pages(&effects);
        assert_eq!(step.len(), 1, "the queued step asks its page after deferred");
        let effects = on(
            &mut views,
            paged_as(&step[0], 4, 0, &[hit(30, 0, 5), hit(40, 0, 5), hit(50, 0, 5)]),
        );
        assert!(pages(&effects).is_empty());
        views
    };
    let forward = run(false);
    let reverse = run(true);
    assert_eq!(
        forward.rows[&V].finding.as_ref().map(Finding::findings),
        Some(Findings::Counted {
            asked: 1,
            query: "alpha".into(),
            count: 4,
            current: Some(2),
            scanning: false,
            incomplete: false,
        })
    );
    assert_same_search(&reverse, &forward);
}

#[test]
fn a_step_page_that_asks_another_page_waits_for_it() {
    let mut views = history_window_views();
    on(&mut views, Event::Held(true));
    assert_eq!(on(&mut views, asked(Search::Older)), []);
    let effects = on(&mut views, main_screen(0, 100));
    let moved = pages(&effects)[0].clone();
    let effects = on(&mut views, paged(&moved, &[]));
    let first = pages(&effects)[0].clone();
    let effects = on(&mut views, paged_as(&first, 1, 0, &[]));
    let next = pages(&effects);
    assert_eq!(next.len(), 1, "the unmatched page asks the next one");
    let finding = views.rows[&V].finding.as_ref().expect("finding");
    assert_eq!(finding.findings(), counted(1, Some(1), false));
    assert_eq!(finding.found().current().map(|hit| hit.line), Some(LineNo(60)));
    let effects = on(
        &mut views,
        paged_as(&next[0], 4, 0, &[hit(30, 0, 5), hit(40, 0, 5), hit(50, 0, 5)]),
    );
    assert!(pages(&effects).is_empty());
    assert_eq!(
        views.rows[&V].finding.as_ref().map(Finding::findings),
        Some(Findings::Counted {
            asked: 1,
            query: "alpha".into(),
            count: 4,
            current: Some(2),
            scanning: false,
            incomplete: false,
        })
    );
    assert_eq!(views.rows[&V].reveals(), Some(step_point(50)));
}

#[test]
fn a_late_chunk_or_page_of_a_find_replaced_changes_nothing() {
    let mut views = searchable();
    let first = on(&mut views, find("alpha", 1));
    on(&mut views, find("beta", 2));
    let page = pages(&first)[0].clone();
    let chunk = chunks(&first)[0].clone();
    let late = [
        paged(&page, &[hit(100, 0, 5)]),
        scanned(&chunk, &[hit(60, 0, 5)], None),
    ];
    for event in late {
        assert_eq!(update(&views, event), stay());
    }
}

#[test]
fn before_each_change_of_the_screen_its_zone_is_read_again() {
    let (mut views, _) = searching(&[hit(100, 0, 5)]);
    let effects = on(&mut views, main_screen(0, 120));
    assert_eq!(zone_froms(&effects), vec![64], "the zone is read again");
    let page = pages(&effects)[0].clone();
    let effects = on(&mut views, paged(&page, &[hit(100, 0, 5), hit(121, 0, 5)]));
    assert_eq!(drawn(&effects), [], "the screen's change draws it");
    assert_eq!(refreshed(&effects), []);
    let effects = on(&mut views, changed());
    assert_eq!(
        draw_of(&effects, V).found.map(|found| found.count()),
        Some(2)
    );
    // A taller view takes lines back from the history: its live line drops
    // into the previous bucket.
    let effects = on(&mut views, main_screen(0, 60));
    assert_eq!(zone_froms(&effects), vec![0]);
}

/// The screen switched to the alternate buffer, its lines from 100.
fn alternate() -> Event {
    Event::Buffer {
        alt: true,
        history: History {
            first: LineNo(100),
            live: LineNo(100),
            wipes: 0,
            lost: false,
        },
        shifts: Vec::new(),
        at: Duration::ZERO,
    }
}

#[test]
fn a_switch_of_the_screens_ends_the_search_and_says_so() {
    let (mut views, _) = searching(&[hit(100, 0, 5)]);
    let effects = on(&mut views, alternate());
    assert_eq!(froms(&effects), (vec![], vec![]));
    assert_eq!(told(&effects), [Findings::Ended { asked: 1 }]);
    let effects = on(&mut views, changed());
    assert_eq!(draw_of(&effects, V).found, None);
}

#[test]
fn a_search_ended_before_its_find_was_answered_says_so_too() {
    // A Find while the program holds an update: nothing read, nothing told.
    let mut views = searchable();
    on(&mut views, Event::Held(true));
    assert_eq!(told(&on(&mut views, find("alpha", 1))), []);
    on(&mut views, Event::Held(false));
    // The change that shows the update switched the screens.
    let effects = on(&mut views, alternate());
    assert_eq!(told(&effects), [Findings::Ended { asked: 1 }]);
    // Ended by the page before its answer, it says so as well.
    let mut views = searchable();
    on(&mut views, Event::Held(true));
    on(&mut views, find("alpha", 1));
    let effects = on(&mut views, asked(Search::End));
    assert_eq!(told(&effects), [Findings::Ended { asked: 1 }]);
}

#[test]
fn the_page_hears_of_a_search_when_what_it_tells_changes() {
    let (mut views, _) = searching(&[hit(100, 0, 5), hit(102, 0, 5)]);
    // Output pushed a line into the history: the search changes, what it
    // tells does not.
    let effects = on(&mut views, main_screen(0, 101));
    assert_eq!(told(&effects), []);
    let page = pages(&effects)[0].clone();
    let effects = on(&mut views, paged(&page, &[hit(100, 0, 5), hit(102, 0, 5)]));
    assert_eq!(told(&effects), [], "the same hits");
    let effects = on(&mut views, asked(Search::Older));
    assert_eq!(told(&effects), [counted(2, Some(2), true)]);
    let effects = on(&mut views, asked(Search::Newer));
    assert_eq!(told(&effects), [counted(2, Some(1), true)]);
    let effects = on(&mut views, asked(Search::End));
    assert_eq!(told(&effects), [Findings::Ended { asked: 1 }]);
    assert_eq!(draw_of(&effects, V).found, None, "drawn with no hits");
    assert_eq!(update(&views, asked(Search::End)), stay());

    // A query no needle reads is told at once.
    let refused = Event::Search {
        view: V,
        search: Search::Find {
            query: "a(".into(),
            options: search::SearchOptions {
                regex: true,
                ..PLAIN
            },
            offered: false,
            asked: 3,
        },
    };
    assert_eq!(
        told(&on(&mut views, refused)),
        [Findings::Refused {
            asked: 3,
            query: "a(".into(),
            refusal: search::Refusal::Syntax
        }]
    );
}

#[test]
fn rapid_steps_while_a_page_is_out_apply_in_order_after_it() {
    let mut views = searchable();
    let effects = on(&mut views, find("alpha", 1));
    let page = pages(&effects)[0].clone();
    let effects = on(&mut views, paged_as(&page, 3, 2, &[hit(104, 0, 5)]));
    assert_eq!(
        draw_of(&effects, V).reveal,
        Some(TextPoint {
            line: LineNo(104),
            col: 0
        })
    );
    let effects = on(&mut views, asked(Search::Older));
    let pending = pages(&effects);
    assert_eq!(pending.len(), 1, "one step waits for its page");
    assert!(on(&mut views, asked(Search::Older)).is_empty());
    assert!(on(&mut views, asked(Search::Newer)).is_empty());
    let effects = on(
        &mut views,
        paged_as(&pending[0], 3, 0, &[hit(100, 0, 5), hit(102, 0, 5)]),
    );
    // First Older lands on 102, the queued Older moves to 100, the queued
    // Newer returns to 102 — the same result as three separate steps.
    let finding = views.rows[&V].finding.as_ref().expect("finding");
    assert_eq!(
        finding.found().current().map(|hit| hit.line),
        Some(LineNo(102))
    );
    assert_eq!(finding.findings(), counted(3, Some(2), true));
    assert_eq!(
        draw_of(&effects, V).reveal,
        Some(TextPoint {
            line: LineNo(102),
            col: 0
        })
    );
}

#[test]
fn steps_wait_for_the_history_to_be_read_and_show_nothing_once_the_person_typed() {
    for typed in [false, true] {
        let (mut views, chunk) = searching(&[hit(100, 0, 5)]);
        let effects = on(&mut views, changed());
        seated(&mut views, &effects, Position::Follow);
        assert_eq!(pages(&on(&mut views, asked(Search::Older))), []);
        assert!(on(&mut views, asked(Search::Older)).is_empty(), "its turn waits");
        if typed {
            on(&mut views, Event::Wrote(Writer::Person));
        }
        let effects = on(&mut views, scanned(&chunk, &[], Some(40)));
        assert_eq!(pages(&effects), [], "no hit on the lines read");
        let next = chunks(&effects)[0].clone();
        let left = [hit(20, 0, 5), hit(30, 0, 5)];
        let effects = on(&mut views, scanned(&next, &left, None));
        let page = pages(&effects)[0].clone();
        on(&mut views, paged(&page, &left));
        assert_eq!(place(&views), Some(3), "typed: {typed}");
        let shown = (!typed).then(|| step_point(20));
        assert_eq!(views.rows[&V].reveals(), shown, "typed: {typed}");
    }
}

#[test]
fn a_hit_moved_to_is_shown_once_and_stops_the_glide() {
    let (mut views, _) = gliding_v();
    on(&mut views, main_screen(0, 100));
    on(&mut views, changed());
    let effects = on(&mut views, find("alpha", 1));
    let chunk = chunks(&effects)[0].clone();
    let page = pages(&effects)[0].clone();
    let effects = on(&mut views, paged(&page, &[hit(100, 3, 8)]));
    let draw = draw_of(&effects, V);
    let point = TextPoint {
        line: LineNo(100),
        col: 3,
    };
    assert_eq!(draw.reveal, Some(point), "the Find's first hit");
    assert!(draw.glide.is_some(), "seat stops it");
    seated(&mut views, &effects, pinned(97, 0.0));
    let effects = on(&mut views, changed());
    let draw = draw_of(&effects, V);
    assert_eq!((draw.reveal, draw.glide), (None, None), "spent, stopped");
    // A step reveals the hit it moves to: the same one, once all is read.
    on(&mut views, scanned(&chunk, &[], None));
    let effects = on(&mut views, asked(Search::Older));
    assert_eq!(draw_of(&effects, V).reveal, Some(point));
    // The person's input takes a reveal not shown yet.
    on(&mut views, Event::Held(true));
    on(&mut views, asked(Search::Older));
    on(&mut views, Event::Wrote(Writer::Person));
    on(&mut views, Event::Held(false));
    assert_eq!(draw_of(&on(&mut views, changed()), V).reveal, None);
}

// ---- a hit moved to that cannot be shown ----

const READ: RequestId = RequestId(0);
const NEED: Need = Need {
    reserve: Reserve {
        session: 0,
        generation: 0,
        id: 0,
    },
    kind: keepdeck_vt::ReadKind::Full,
};

/// `need` missing for `V`'s draw of `attempt`, asked for by `request`.
fn waiting(attempt: Attempt, request: RequestId, need: Need) -> Event {
    Event::Waiting {
        view: V,
        attempt,
        request,
        need,
        progress: None,
        laid: None,
    }
}

/// `V`'s draw among `effects` misses a record, asked for by [`READ`].
fn missing(views: &mut Views, effects: &[Effect]) -> Attempt {
    let attempt = draw_of(effects, V).attempt;
    let read = Effect::RequestRead {
        view: V,
        request: READ,
        need: NEED,
    };
    assert!(on(views, waiting(attempt, READ, NEED)).contains(&read));
    attempt
}

fn unread(attempt: Attempt) -> Event {
    Event::Failed {
        view: V,
        attempt,
        request: READ,
    }
}

fn dropped(attempt: Attempt) -> Event {
    Event::Dropped {
        view: V,
        attempt,
        request: READ,
    }
}

fn hits_on(lines: std::ops::Range<u64>) -> Vec<search::Hit> {
    lines.map(|line| hit(line, 0, 5)).collect()
}

/// A search of ten hits, on lines 100 to 109, that read those from `first`
/// on, and the history, which has none: its third, on line 107, is shown.
fn third_shown(first: u64) -> Views {
    let mut views = searchable();
    let effects = on(&mut views, find("alpha", 1));
    let page = pages(&effects)[0].clone();
    let answer = paged_as(&page, 10, first - 100, &hits_on(first..110));
    on(&mut views, answer);
    on(&mut views, scanned(&chunks(&effects)[0], &[], None));
    on(&mut views, asked(Search::Older));
    let effects = on(&mut views, asked(Search::Older));
    seated(&mut views, &effects, pinned(100, 0.0));
    assert_eq!(place(&views), Some(3));
    views
}

fn place(views: &Views) -> Option<u32> {
    match views.rows[&V].finding.as_ref().map(Finding::findings) {
        Some(Findings::Counted { current, .. }) => current,
        other => panic!("counted: {other:?}"),
    }
}

#[test]
fn a_hit_that_cannot_be_shown_takes_the_search_back_and_a_step_tries_it_again() {
    let older = (Search::Older, 106, 4);
    let newer = (Search::Newer, 108, 2);
    for (there, other) in [(older.clone(), newer.clone()), (newer, older)] {
        for ended in [unread, dropped] {
            let mut views = third_shown(100);
            let (step, line, nth) = there.clone();
            let effects = on(&mut views, asked(step.clone()));
            assert_eq!(told(&effects), [counted(10, Some(nth), false)]);
            assert_eq!(draw_of(&effects, V).reveal, Some(step_point(line)));

            let attempt = missing(&mut views, &effects);
            let effects = on(&mut views, ended(attempt));
            assert_eq!(told(&effects), [counted(10, Some(3), false)]);
            let draw = draw_of(&effects, V);
            assert_eq!(draw.reveal, None, "not tried again by itself");
            let marked = draw.found.as_deref().and_then(search::Found::current);
            assert_eq!(marked, Some(hit(107, 0, 5)));

            for (step, line, nth) in [(step, line, nth), other.clone()] {
                let mut views = views.clone();
                let effects = on(&mut views, asked(step));
                assert_eq!(draw_of(&effects, V).reveal, Some(step_point(line)));
                seated(&mut views, &effects, pinned(100, 0.0));
                assert_eq!(place(&views), Some(nth));
            }
        }
    }
}

#[test]
fn quick_steps_go_back_to_the_last_hit_shown_at_another_size_too() {
    let mut views = third_shown(100);
    let effects = on(&mut views, asked(Search::Older));
    let late = missing(&mut views, &effects);
    let effects = on(&mut views, asked(Search::Older));
    missing(&mut views, &effects);
    assert!(on(&mut views, unread(late)).is_empty(), "the fourth's");
    assert_eq!(place(&views), Some(5));

    let effects = on(&mut views, laid(vec![(V, TALL)]));
    assert_eq!(draw_of(&effects, V).reveal, Some(step_point(105)));
    let attempt = missing(&mut views, &effects);
    on(&mut views, unread(attempt));
    assert_eq!(place(&views), Some(3));
    let effects = on(&mut views, asked(Search::Older));
    assert_eq!(draw_of(&effects, V).reveal, Some(step_point(106)));
}

#[test]
fn a_search_goes_back_over_the_end_of_a_page_by_reading_it_and_steps_wait() {
    let mut views = third_shown(107);
    let step = pages(&on(&mut views, asked(Search::Older)))[0].clone();
    let fourth = paged_as(&step, 10, 4, &hits_on(104..107));
    let effects = on(&mut views, fourth);
    assert_eq!(told(&effects), [counted(10, Some(4), false)]);

    let attempt = missing(&mut views, &effects);
    let effects = on(&mut views, unread(attempt));
    assert_eq!(told(&effects), [counted(10, None, false)], "not checked yet");
    assert_eq!(draw_of(&effects, V).reveal, None);
    let check = pages(&effects)[0].clone();
    assert!(on(&mut views, asked(Search::Older)).is_empty(), "it waits");

    let effects = on(&mut views, paged_as(&check, 10, 7, &hits_on(107..110)));
    assert_eq!(told(&effects), [counted(10, Some(3), false)]);
    let step = pages(&effects)[0].clone();
    let effects = on(&mut views, paged_as(&step, 10, 4, &hits_on(104..107)));
    assert_eq!(draw_of(&effects, V).reveal, Some(step_point(106)));
}

#[test]
fn a_search_does_not_go_back_to_a_hit_whose_line_left_the_history() {
    // Hits on lines 30, 40, 50 and 60 of the history: 40 is shown.
    let mut views = history_window_views();
    let step = pages(&on(&mut views, asked(Search::Older)))[0].clone();
    let window = [hit(30, 0, 5), hit(40, 0, 5), hit(50, 0, 5)];
    on(&mut views, paged_as(&step, 4, 0, &window));
    let effects = on(&mut views, asked(Search::Older));
    seated(&mut views, &effects, pinned(38, 0.0));
    let effects = on(&mut views, asked(Search::Newer));
    assert_eq!(draw_of(&effects, V).reveal, Some(step_point(50)));
    let attempt = missing(&mut views, &effects);

    // Line 40 goes, and 50 fails before the lines left are read again.
    let mut left = pages(&on(&mut views, main_screen(45, 100)));
    on(&mut views, changed());
    let effects = on(&mut views, unread(attempt));
    assert_eq!(draw_of(&effects, V).reveal, None);
    assert_eq!(place(&views), None, "not at the hit that left");
    left.extend(pages(&effects));
    for page in left {
        let answer = match page.band {
            search::Band::Zone { .. } => paged(&page, &[]),
            _ => paged(&page, &[hit(50, 0, 5), hit(60, 0, 5)]),
        };
        on(&mut views, answer);
    }
    let finding = views.rows[&V].finding.as_ref().expect("finding");
    assert_eq!(finding.found().current(), Some(hit(50, 0, 5)), "the next newer");
    assert_eq!(place(&views), Some(2));
}

#[test]
fn a_step_already_read_for_goes_on_past_the_hit_that_could_not_be_shown() {
    let mut views = third_shown(106);
    let effects = on(&mut views, asked(Search::Older));
    let attempt = missing(&mut views, &effects);
    let step = pages(&on(&mut views, asked(Search::Older)))[0].clone();
    on(&mut views, unread(attempt));
    assert_eq!(place(&views), Some(3));

    let effects = on(&mut views, paged_as(&step, 10, 3, &hits_on(103..106)));
    assert_eq!(draw_of(&effects, V).reveal, Some(step_point(105)));
    assert_eq!(place(&views), Some(5));
    let attempt = missing(&mut views, &effects);
    let check = pages(&on(&mut views, unread(attempt)))[0].clone();
    on(&mut views, paged_as(&check, 10, 6, &hits_on(106..110)));
    assert_eq!(place(&views), Some(3), "the last one shown");
}

#[test]
fn a_first_hit_that_cannot_be_shown_is_what_the_next_step_shows() {
    let hits = hits_on(101..104);
    for output in [false, true] {
        for step in [Search::Older, Search::Newer] {
            let mut views = searchable();
            let effects = on(&mut views, find("alpha", 1));
            let page = pages(&effects)[0].clone();
            let effects = on(&mut views, paged(&page, &hits));
            assert_eq!(draw_of(&effects, V).reveal, Some(step_point(103)));
            let attempt = missing(&mut views, &effects);
            let effects = on(&mut views, unread(attempt));
            assert_eq!(told(&effects), [counted(3, None, true)]);

            if output {
                // It has the newest chosen again, and nothing shown.
                let effects = on(&mut views, main_screen(0, 101));
                let page = pages(&effects)[0].clone();
                on(&mut views, paged(&page, &hits));
                assert_eq!(place(&views), Some(1));
                let effects = on(&mut views, changed());
                assert_eq!(draw_of(&effects, V).reveal, None);
            }
            let mut effects = on(&mut views, asked(step.clone()));
            if !output {
                let page = pages(&effects)[0].clone();
                effects = on(&mut views, paged(&page, &hits));
            }
            assert_eq!(draw_of(&effects, V).reveal, Some(step_point(103)));
            seated(&mut views, &effects, pinned(100, 0.0));
            let effects = on(&mut views, asked(Search::Older));
            assert_eq!(draw_of(&effects, V).reveal, Some(step_point(102)));
        }
    }
}

/// Every page asked from `effects` on, answered in order by the search of
/// `hits`; what came of the last.
fn answered(views: &mut Views, mut effects: Vec<Effect>, hits: &[search::Hit]) -> Vec<Effect> {
    let mut left = pages(&effects);
    while !left.is_empty() {
        let page = left.remove(0);
        let within = |hit: &&search::Hit| match page.band {
            search::Band::Zone { from } => hit.line >= from,
            search::Band::Bucket(bucket) => search::bucket_of(hit.line) == bucket,
            search::Band::Range { from, to } => (from..=to).contains(&hit.line),
        };
        let band: Vec<search::Hit> = hits.iter().filter(within).copied().collect();
        let (skip, end) = match page.select {
            search::Select::Before(hit) => (0, band.partition_point(|at| *at < hit)),
            search::Select::After(hit) => (band.partition_point(|at| *at <= hit), band.len()),
            search::Select::AtOrAfter(hit) => (band.partition_point(|at| *at < hit), band.len()),
            _ => (0, band.len()),
        };
        let answer = paged_as(&page, band.len() as u64, skip as u64, &band[skip..end]);
        effects = on(views, answer);
        left.extend(pages(&effects));
    }
    effects
}

/// A step of a search of `hits`, its pages read.
fn stepped(views: &mut Views, step: &Search, hits: &[search::Hit]) -> Vec<Effect> {
    let effects = on(views, asked(step.clone()));
    answered(views, effects, hits)
}

/// A step to the hit on `line`, whose record cannot be read: the view is drawn
/// where it stands. If the window lost the hit shown before, a page tells its
/// place again, over the frame on screen.
fn fails(views: &mut Views, step: &Search, line: u64, hits: &[search::Hit]) {
    let shown = place(views);
    let effects = stepped(views, step, hits);
    assert_eq!(draw_of(&effects, V).reveal, Some(step_point(line)));
    let attempt = missing(views, &effects);
    let failed = on(views, unread(attempt));
    assert_eq!(draw_of(&failed, V).reveal, None, "one step, one try");
    if pages(&failed).is_empty() {
        return;
    }
    let read = answered(views, failed, hits);
    assert_eq!(refresh_of(&read, V).reveal, None, "nor by the page");
    let count = u32::try_from(hits.len()).expect("a few hits");
    assert_eq!(told(&read), [counted(count, shown, false)]);
}

#[test]
fn a_hit_that_failed_twice_is_passed_over_by_the_next_step_the_same_way() {
    let hits = hits_on(100..110);
    // The window read holds every hit, or ends at the one shown.
    for first in [100, 107] {
        for (step, [near, next, last, after]) in [
            (Search::Older, [106, 105, 104, 103]),
            (Search::Newer, [108, 109, 100, 101]),
        ] {
            let mut views = third_shown(first);
            for line in [near, near, next, next] {
                fails(&mut views, &step, line, &hits);
                assert_eq!(place(&views), Some(3), "{step:?} to {line}");
            }
            let effects = stepped(&mut views, &step, &hits);
            assert_eq!(draw_of(&effects, V).reveal, Some(step_point(last)));
            seated(&mut views, &effects, pinned(100, 0.0));

            // From the one shown, a hit is tried twice again.
            fails(&mut views, &step, after, &hits);
            let finding = views.rows[&V].finding.as_ref().expect("finding");
            assert_eq!(finding.found().current(), Some(hit(last, 0, 5)));
            let effects = stepped(&mut views, &step, &hits);
            assert_eq!(draw_of(&effects, V).reveal, Some(step_point(after)));
        }
    }
}

#[test]
fn quick_steps_that_fail_pass_over_no_hit_left_before_it_was_shown() {
    let hits = hits_on(100..110);
    // The second step of a pair goes on at once, or waits for the first's page.
    for first in [100, 107] {
        for (step, [near, next, last]) in [
            (Search::Older, [106, 105, 104]),
            (Search::Newer, [108, 109, 100]),
        ] {
            let mut views = third_shown(first);
            for _ in 0..2 {
                let mut effects = on(&mut views, asked(step.clone()));
                effects.retain(|effect| matches!(effect, Effect::Page { .. }));
                effects.extend(on(&mut views, asked(step.clone())));
                let effects = answered(&mut views, effects, &hits);
                assert_eq!(draw_of(&effects, V).reveal, Some(step_point(next)));
                let attempt = missing(&mut views, &effects);
                let effects = on(&mut views, unread(attempt));
                answered(&mut views, effects, &hits);
                assert_eq!(place(&views), Some(3), "{step:?} from {first}");
            }
            let effects = stepped(&mut views, &step, &hits);
            assert_eq!(draw_of(&effects, V).reveal, Some(step_point(near)));
            seated(&mut views, &effects, pinned(100, 0.0));

            // Steps one at a time pass the failed hit over as before.
            for _ in 0..2 {
                fails(&mut views, &step, next, &hits);
                let finding = views.rows[&V].finding.as_ref().expect("finding");
                assert_eq!(finding.found().current(), Some(hit(near, 0, 5)));
            }
            let effects = stepped(&mut views, &step, &hits);
            assert_eq!(draw_of(&effects, V).reveal, Some(step_point(last)));
        }
    }
}

#[test]
fn a_step_that_waited_for_the_counts_goes_on_past_the_failed_hit_too() {
    let hits = hits_on(100..110);
    let twice = |first| {
        let mut views = third_shown(first);
        for _ in 0..2 {
            fails(&mut views, &Search::Older, 106, &hits);
        }
        views
    };
    let fifth = |views: &mut Views, effects| {
        let effects = answered(views, effects, &hits);
        assert_eq!(draw_of(&effects, V).reveal, Some(step_point(105)));
        assert_eq!(place(views), Some(5));
    };

    // Asked while the screen's lines are read again.
    let mut views = twice(100);
    let effects = on(&mut views, main_screen(0, 101));
    on(&mut views, changed());
    assert!(on(&mut views, asked(Search::Older)).is_empty(), "it waits");
    fifth(&mut views, effects);

    // Its page's lines leave the screen.
    let mut views = twice(107);
    on(&mut views, asked(Search::Older));
    let effects = on(&mut views, main_screen(0, 130));
    on(&mut views, changed());
    fifth(&mut views, effects);

    // Its page is read before the counts, and has nothing for it.
    let mut views = twice(107);
    on(&mut views, asked(Search::Older));
    let mut left = pages(&on(&mut views, main_screen(0, 101)));
    on(&mut views, changed());
    let before = search::Select::Before(hit(106, 0, 5));
    let step = left.iter().position(|page| page.select == before);
    let step = left.remove(step.expect("the step's page"));
    assert!(pages(&on(&mut views, paged_as(&step, 10, 0, &[]))).is_empty());
    assert_eq!(left.len(), 1, "the counts: {left:?}");
    let effects = on(&mut views, paged_as(&left[0], 10, 7, &hits_on(107..110)));
    fifth(&mut views, effects);
}

#[test]
fn a_first_hit_that_failed_twice_is_passed_over_in_either_way() {
    let hits = hits_on(101..104);
    for output in [false, true] {
        for (step, next) in [(Search::Older, 102), (Search::Newer, 101)] {
            let mut views = searchable();
            let effects = on(&mut views, find("alpha", 1));
            let chunk = chunks(&effects)[0].clone();
            let effects = answered(&mut views, effects, &hits);
            on(&mut views, scanned(&chunk, &[], None));
            assert_eq!(draw_of(&effects, V).reveal, Some(step_point(103)));
            let attempt = missing(&mut views, &effects);
            on(&mut views, unread(attempt));

            fails(&mut views, &step, 103, &hits);
            assert_eq!(place(&views), None);
            if output {
                // It has the newest chosen again, and nothing shown.
                let effects = on(&mut views, main_screen(0, 101));
                on(&mut views, changed());
                let effects = answered(&mut views, effects, &hits);
                assert_eq!(refresh_of(&effects, V).reveal, None);
                assert_eq!(told(&effects), [counted(3, Some(1), false)]);
                assert_eq!(place(&views), Some(1));
            }
            let effects = stepped(&mut views, &step, &hits);
            assert_eq!(draw_of(&effects, V).reveal, Some(step_point(next)));
        }
    }
}

#[test]
fn only_reads_that_failed_twice_in_a_row_one_way_pass_a_hit_over() {
    let hits = hits_on(100..110);
    let older = Search::Older;
    let goes = |views: &mut Views, line| {
        let effects = stepped(views, &older, &hits);
        assert_eq!(draw_of(&effects, V).reveal, Some(step_point(line)));
        effects
    };

    // One dropped is no failure, nor does it forget one.
    let mut views = third_shown(100);
    fails(&mut views, &older, 106, &hits);
    let effects = goes(&mut views, 106);
    let attempt = missing(&mut views, &effects);
    on(&mut views, dropped(attempt));
    fails(&mut views, &older, 106, &hits);
    goes(&mut views, 105);

    // A step the other way forgets them.
    let mut views = third_shown(100);
    for (step, line) in [(&older, 106), (&older, 106), (&Search::Newer, 108)] {
        fails(&mut views, step, line, &hits);
    }
    goes(&mut views, 106);

    // So does any hit shown since: here all of them, around to the third.
    let mut views = third_shown(100);
    fails(&mut views, &older, 106, &hits);
    for line in (100..107).rev().chain((107..110).rev()) {
        let effects = goes(&mut views, line);
        seated(&mut views, &effects, pinned(100, 0.0));
    }
    assert_eq!(place(&views), Some(3));
    fails(&mut views, &older, 106, &hits);
    goes(&mut views, 106);

    // And the failed hit's line leaving the history.
    let mut views = third_shown(100);
    for _ in 0..2 {
        fails(&mut views, &older, 106, &hits);
    }
    let left = hits_on(107..110);
    let effects = on(&mut views, main_screen(107, 110));
    on(&mut views, changed());
    answered(&mut views, effects, &left);
    assert_eq!(place(&views), Some(3));
    let effects = on(&mut views, asked(older.clone()));
    assert!(pages(&effects).is_empty(), "from the third: {effects:?}");
    assert_eq!(draw_of(&effects, V).reveal, Some(step_point(109)));
}

#[test]
fn a_hit_the_person_left_takes_no_search_back() {
    let scrolled = Event::Scrolled {
        view: V,
        by: 5.0,
        at: ms(1),
    };
    for (left, nth) in [
        (scrolled, Some(4)),
        (Event::Wrote(Writer::Person), Some(4)),
        (find("alpha", 2), None),
    ] {
        let mut views = third_shown(100);
        let effects = on(&mut views, asked(Search::Older));
        let attempt = missing(&mut views, &effects);
        on(&mut views, left);
        assert_eq!(views.rows[&V].reveal, None);
        assert!(on(&mut views, unread(attempt)).is_empty(), "it is late");
        assert_eq!(place(&views), nth);
    }
    // Nor does a switch of the screens, which ends the search.
    let mut views = third_shown(100);
    let effects = on(&mut views, asked(Search::Older));
    let attempt = missing(&mut views, &effects);
    let alternate = Event::Buffer {
        alt: true,
        history: UNTOLD,
        shifts: Vec::new(),
        at: ms(1),
    };
    on(&mut views, alternate);
    assert!(on(&mut views, unread(attempt)).is_empty());
    assert!(views.rows[&V].finding.is_none());
}

// ---- a hit left unshown while a later step goes on from it ----

/// A search at the hit on line `shown`, or at none shown yet. A `step` comes
/// to the one on `near`, the next step to that on `next`, whose page it waits
/// for by `select`, and one more to that on `after`.
struct Way {
    views: Views,
    hits: Vec<search::Hit>,
    step: Search,
    shown: Option<u64>,
    near: u64,
    next: u64,
    after: u64,
    select: search::Select,
}

/// `n` steps older, each hit shown.
fn shown_older(views: &mut Views, n: usize, hits: &[search::Hit]) {
    for _ in 0..n {
        let effects = stepped(views, &Search::Older, hits);
        seated(views, &effects, pinned(100, 0.0));
    }
}

/// A search of hits on both sides of line 64, where the lines counted by the
/// bucket end, all of them counted; and what draws the newest.
fn over_the_edge(hits: &[search::Hit]) -> (Views, Vec<Effect>) {
    let mut views = searchable();
    let effects = on(&mut views, find("alpha", 1));
    let chunk = chunks(&effects)[0].clone();
    let first = answered(&mut views, effects, hits);
    let past = hits.partition_point(|hit| hit.line < LineNo(64));
    on(&mut views, scanned(&chunk, &hits[..past], None));
    (views, first)
}

/// Either way within the lines of one page and into those of another, and to
/// the first hit of all.
fn ways() -> Vec<Way> {
    let within = hits_on(100..110);
    let across = [hits_on(58..61), hits_on(70..73)].concat();
    let mut newer_within = third_shown(107);
    shown_older(&mut newer_within, 2, &within);
    let across_shown = |older| {
        let (mut views, first) = over_the_edge(&across);
        seated(&mut views, &first, pinned(100, 0.0));
        shown_older(&mut views, older, &across);
        views
    };
    let few = [hits_on(59..61), hits_on(70..71)].concat();
    let (mut none_shown, first) = over_the_edge(&few);
    let attempt = missing(&mut none_shown, &first);
    on(&mut none_shown, dropped(attempt));

    let way = |views, hits: &[search::Hit], step, shown, lines: [u64; 3], select| {
        let [near, next, after] = lines;
        Way {
            views,
            hits: hits.to_vec(),
            step,
            shown,
            near,
            next,
            after,
            select,
        }
    };
    let (older, newer) = (Search::Older, Search::Newer);
    let before = search::Select::Before(hit(106, 0, 5));
    let past = search::Select::After(hit(106, 0, 5));
    let (newest, oldest) = (search::Select::Newest, search::Select::Oldest);
    vec![
        way(third_shown(106), &within, older.clone(), Some(107), [106, 105, 104], before),
        way(newer_within, &within, newer.clone(), Some(105), [106, 107, 108], past),
        way(across_shown(1), &across, older.clone(), Some(71), [70, 60, 59], newest),
        way(across_shown(4), &across, newer, Some(59), [60, 70, 71], oldest),
        way(none_shown, &few, older, None, [70, 60, 59], newest),
    ]
}

impl Way {
    /// The line of the hit the search is at.
    fn at(&self) -> Option<u64> {
        let finding = self.views.rows[&V].finding.as_ref().expect("finding");
        finding.found().current().map(|hit| hit.line.0)
    }

    /// A step comes to the hit on `line`.
    fn comes_to(&mut self, line: u64) -> Vec<Effect> {
        let effects = stepped(&mut self.views, &self.step, &self.hits);
        assert_eq!(draw_of(&effects, V).reveal, Some(step_point(line)));
        effects
    }

    /// Two quick steps: the record of the first one's hit is missing, and what
    /// the second asks for is still to be read.
    fn quick_steps(&mut self) -> (Attempt, Vec<Effect>) {
        let effects = self.comes_to(self.near);
        let attempt = missing(&mut self.views, &effects);
        (attempt, on(&mut self.views, asked(self.step.clone())))
    }

    /// As [`quick_steps`](Self::quick_steps), the second waiting its turn
    /// while the screen's lines are read again.
    fn queued_steps(&mut self) -> (Attempt, Vec<Effect>) {
        self.comes_to(self.near);
        let zone = on(&mut self.views, main_screen(0, 101));
        let effects = on(&mut self.views, changed());
        let attempt = missing(&mut self.views, &effects);
        assert!(on(&mut self.views, asked(self.step.clone())).is_empty());
        (attempt, zone)
    }

    /// The left button does `action` on the scrollbar, `y` points down it.
    fn bar(&mut self, action: Action, y: f64) {
        let pointer = Pointer {
            at: CssPoint { x: 325.0, y },
            button: Button::Left,
            action,
            clicks: 1,
            mods: Mods::default(),
        };
        let color = crate::domain::theme::Rgba { r: 1, g: 2, b: 3, a: 255 };
        let seen = Seen {
            thumb: Thumb { top: 0.5, height: 0.5, shown: true, color },
            position: pinned(100, 0.0),
        };
        let press = Event::Pointer {
            view: V,
            pointer,
            hit: Box::default(),
            tracking: false,
            thumb: action == Action::Down,
            seen: (action == Action::Down).then_some(seen),
        };
        on(&mut self.views, press);
    }

    /// The thumb pressed and let go where it is: the hit is shown no more.
    fn thumb_clicked(&mut self) {
        self.bar(Action::Down, 70.0);
        assert_eq!(self.views.rows[&V].reveal, None);
        self.bar(Action::Up, 70.0);
    }

    /// The pages `asked` read, the view is to show the hit on `line`.
    fn read_on(&mut self, asked: Vec<Effect>, line: u64) -> Vec<Effect> {
        let effects = answered(&mut self.views, asked, &self.hits);
        assert_eq!(draw_of(&effects, V).reveal, Some(step_point(line)));
        effects
    }

    /// The hit `effects` draw cannot be read, told once: the search is at
    /// `line` again.
    fn falls_back(&mut self, effects: &[Effect], line: Option<u64>) {
        let attempt = missing(&mut self.views, effects);
        let effects = on(&mut self.views, unread(attempt));
        assert_eq!(unreached(&effects), 1);
        answered(&mut self.views, effects, &self.hits);
        assert_eq!(self.at(), line);
    }
}

#[test]
fn a_hit_dropped_under_a_step_that_reads_its_page_is_what_a_step_tries_again() {
    for mut way in ways() {
        for round in 0..2 {
            let (attempt, step) = way.quick_steps();
            let mut left = on(&mut way.views, dropped(attempt));
            if round == 0 {
                assert_eq!(pages(&step)[0].select, way.select);
                assert_eq!(way.at(), way.shown, "back while the step reads");
            }
            left.extend(step);
            let effects = way.read_on(left, way.next);
            way.falls_back(&effects, way.shown);
        }
        way.comes_to(way.near);
    }
}

#[test]
fn a_click_on_the_thumb_keeps_the_next_step_and_the_place_it_falls_back_to() {
    for steps in [Way::quick_steps, Way::queued_steps] {
        for mut way in ways() {
            let (_, step) = steps(&mut way);
            way.thumb_clicked();
            let effects = way.read_on(step, way.next);
            way.falls_back(&effects, way.shown);
            way.comes_to(way.near);
        }
    }
}

#[test]
fn a_step_shown_after_a_hit_left_unshown_is_where_the_next_goes_on_from() {
    for clicked in [false, true] {
        for mut way in ways() {
            let (attempt, step) = way.quick_steps();
            if clicked {
                way.thumb_clicked();
            } else {
                on(&mut way.views, dropped(attempt));
            }
            let effects = way.read_on(step, way.next);
            seated(&mut way.views, &effects, pinned(100, 0.0));
            assert_eq!(way.at(), Some(way.next));
            way.comes_to(way.after);
        }
    }
}

/// A step that waits its turn goes from where the search went back, to the
/// very hit dropped: its failures count, and the second passes it over.
#[test]
fn a_step_that_waits_its_turn_tries_a_dropped_hit_as_any_other() {
    for mut way in ways() {
        let (attempt, zone) = way.queued_steps();
        on(&mut way.views, dropped(attempt));
        let effects = way.read_on(zone, way.near);
        way.falls_back(&effects, way.shown);
        let effects = way.comes_to(way.near);
        way.falls_back(&effects, way.shown);
        way.comes_to(way.next);
    }
}

/// The thumb dragged, or a new Find, leaves nothing of the hit left unshown:
/// what is asked after goes back to where the search is by then.
#[test]
fn a_drag_or_a_find_forgets_the_hit_left_unshown() {
    for mut way in ways() {
        let (_, mut step) = way.quick_steps();
        way.bar(Action::Down, 70.0);
        way.bar(Action::Move, 40.0);
        step.extend(on(&mut way.views, asked(way.step.clone())));
        let effects = way.read_on(step, way.after);
        way.falls_back(&effects, Some(way.next));
    }
    for mut way in ways() {
        way.quick_steps();
        way.thumb_clicked();
        let find = on(&mut way.views, find("alpha", 2));
        let newest = way.hits.last().expect("hits").line.0;
        let effects = way.read_on(find, newest);
        way.falls_back(&effects, None);
    }
}

// ---- a place the view was sent to and not taken ----

/// How many times `V` is told it was not taken where the person sent it.
fn unreached(effects: &[Effect]) -> usize {
    let told = Effect::Unreached { view: V };
    effects.iter().filter(|effect| **effect == told).count()
}

#[test]
fn a_hit_whose_read_failed_is_told_once_and_one_dropped_is_not() {
    for (fails, held) in [(true, false), (true, true), (false, false), (false, true)] {
        let ended = |attempt| if fails { unread(attempt) } else { dropped(attempt) };
        let case = format!("failed: {fails}, held: {held}");
        let mut views = third_shown(100);
        let effects = on(&mut views, asked(Search::Older));
        let attempt = missing(&mut views, &effects);
        on(&mut views, Event::Held(held));
        let effects = on(&mut views, ended(attempt));
        assert_eq!(unreached(&effects), usize::from(fails), "{case}");
        assert_eq!(drawn(&effects).is_empty(), held, "{case}");
        assert!(on(&mut views, ended(attempt)).is_empty(), "{case}: told twice");
        let mut after = on(&mut views, Event::Held(false));
        after.extend(on(&mut views, changed()));
        assert_eq!(unreached(&after), 0, "{case}");
    }
}

#[test]
fn of_quick_steps_only_the_last_is_told_not_to_have_shown_its_hit() {
    // The second has its hit already: the first one's failure is late.
    let mut views = third_shown(100);
    let effects = on(&mut views, asked(Search::Older));
    let late = missing(&mut views, &effects);
    let effects = on(&mut views, asked(Search::Older));
    let attempt = missing(&mut views, &effects);
    assert!(on(&mut views, unread(late)).is_empty(), "the first one's");
    assert!(views.rows[&V].reveal.is_some_and(|reveal| reveal.replaced));
    assert_eq!(unreached(&on(&mut views, unread(attempt))), 1);

    // The second waits for its page: what comes of it is told by itself.
    let mut views = third_shown(106);
    let effects = on(&mut views, asked(Search::Older));
    let attempt = missing(&mut views, &effects);
    let step = pages(&on(&mut views, asked(Search::Older)))[0].clone();
    let effects = on(&mut views, unread(attempt));
    assert_eq!(place(&views), Some(3), "it went back");
    assert_eq!(unreached(&effects), 0);
    let effects = on(&mut views, paged_as(&step, 10, 3, &hits_on(103..106)));
    let attempt = missing(&mut views, &effects);
    assert_eq!(unreached(&on(&mut views, unread(attempt))), 1);
}

/// `V`'s thumb dragged halfway down, as a press on its scrollbar leaves it.
fn thumb_dragged(views: &mut Views) {
    let row = views.rows.get_mut(&V).expect("shown");
    row.leave_hit();
    row.jump = Some(jump::Intent::to(0.5, 0));
}

/// The height `V`'s thumb waits for cannot be read: how many times it is told.
fn height_unread(views: &mut Views) -> usize {
    let wanted = views.wanted(V).expect("a height to wait for");
    let answer = jump::Answer::Refused(Refusal::Unread);
    unreached(&on(views, Event::Jumped { wanted, answer }))
}

#[test]
fn a_thumb_s_failed_jump_is_told_unless_a_later_search_still_takes_the_view_to_a_hit() {
    let older = || asked(Search::Older);
    // The window read ends at the hit shown: a step waits for its page.
    let mut views = third_shown(107);
    thumb_dragged(&mut views);
    assert_eq!(height_unread(&mut views.clone()), 1, "no search meanwhile");
    assert!(!pages(&on(&mut views, older())).is_empty());
    assert_eq!(height_unread(&mut views), 0, "a step reads its page");

    // One asked before the thumb was dragged shows nothing: unless another
    // comes after, which waits for it.
    let mut views = third_shown(107);
    on(&mut views, older());
    thumb_dragged(&mut views);
    assert_eq!(height_unread(&mut views.clone()), 1, "a step from before");
    assert!(on(&mut views, older()).is_empty(), "it waits");
    assert_eq!(height_unread(&mut views), 0, "a step that waits");

    // A hit to show, not drawn yet.
    let mut views = third_shown(100);
    thumb_dragged(&mut views);
    let effects = on(&mut views, older());
    assert_eq!(draw_of(&effects, V).reveal, Some(step_point(106)));
    assert_eq!(height_unread(&mut views), 0, "a hit to show");

    // A Find whose first hit is not chosen yet.
    let mut views = third_shown(100);
    thumb_dragged(&mut views);
    on(&mut views, find("beta", 2));
    assert_eq!(height_unread(&mut views), 0, "a Find");
}

#[test]
fn a_view_told_its_frame_cannot_be_read_is_told_of_no_place_not_reached() {
    let mut views = third_shown(100);
    let scrolled = Event::Scrolled {
        view: V,
        by: 5.0,
        at: ms(1),
    };
    let effects = on(&mut views, scrolled);
    let attempt = missing(&mut views, &effects);
    let effects = on(&mut views, unread(attempt));
    let told = Effect::Unreadable {
        view: V,
        unreadable: true,
    };
    assert!(effects.contains(&told), "{effects:?}");
    assert_eq!(unreached(&effects), 0, "sent nowhere but by the wheel");

    let mut dragged = views.clone();
    thumb_dragged(&mut dragged);
    assert_eq!(height_unread(&mut dragged), 0, "a thumb");

    let effects = on(&mut views, asked(Search::Older));
    assert_eq!(draw_of(&effects, V).reveal, Some(step_point(106)));
    let attempt = missing(&mut views, &effects);
    assert_eq!(unreached(&on(&mut views, unread(attempt))), 0, "a hit");
}

// ---- rows that cannot be read ----

#[test]
fn a_view_whose_rows_were_refused_is_drawn_once_and_what_memory_lacks_only_refreshes_it() {
    let scrolled = |by| Event::Scrolled {
        view: V,
        by,
        at: ms(0),
    };
    for ended in [unread, dropped] {
        for held in [false, true] {
            let mut views = pinned_v();
            let effects = on(&mut views, scrolled(5.0));
            let attempt = missing(&mut views, &effects);
            assert!(drawn(&on(&mut views, changed())).is_empty(), "it waits");
            on(&mut views, Event::Held(held));
            let mut effects = on(&mut views, ended(attempt));
            if held {
                assert!(drawn(&effects).is_empty() && refreshed(&effects).is_empty());
                on(&mut views, Event::Held(false));
                effects = on(&mut views, changed());
            }
            // The refusal's draw, then one of output.
            for output in [false, true] {
                if output {
                    effects = on(&mut views, changed());
                }
                assert_eq!(drawn(&effects), [V], "{effects:?}");
                assert!(refreshed(&effects).is_empty(), "{effects:?}");
                let draw = draw_of(&effects, V);
                assert_eq!((draw.attempt, draw.by), (attempt, -5.0));
                // Memory has it after all: what was owed is spent once.
                let mut whole = views.clone();
                seated(&mut whole, &effects, pinned(9, 0.0));
                assert_eq!(draw_of(&on(&mut whole, changed()), V).by, 0.0);

                let again = on(&mut views, waiting(attempt, RequestId(1), NEED));
                assert!(again.is_empty(), "not read again: {again:?}");
                let effects = on(&mut views, Event::Undrawn { view: V });
                assert_eq!(refreshed(&effects), [V], "{effects:?}");
                assert_eq!(refresh_of(&effects, V).by, -5.0, "still owed");
            }
            assert!(on(&mut views, ended(attempt)).is_empty(), "told twice");

            // The person's next move reads again, and the refusal is late.
            let effects = on(&mut views, scrolled(5.0));
            assert_eq!(draw_of(&effects, V).by, -10.0);
            missing(&mut views, &effects);
            assert!(on(&mut views, ended(attempt)).is_empty(), "of the last one");
        }
    }
}

/// What the feeder does with `need`, missing for `V`'s draw of `attempt`:
/// the record it looks up, which has `left` or not, and whether `need` is
/// asked for.
fn asks_past(
    views: &mut Views,
    attempt: Attempt,
    request: u64,
    need: Need,
    left: bool,
) -> (Option<Reserve>, bool) {
    let mut looked = None;
    views.reads_past(V, attempt, need.reserve, |record| {
        looked = Some(record);
        left
    });
    let request = RequestId(request);
    let effects = on(views, waiting(attempt, request, need));
    let read = Effect::RequestRead {
        view: V,
        request,
        need,
    };
    (looked, effects.contains(&read))
}

#[test]
fn a_view_reads_past_a_dropped_record_only_once_it_left_and_never_past_a_failed_one() {
    let [a, b, c] = [0, 1, 2].map(|id| Need {
        reserve: Reserve {
            id,
            ..NEED.reserve
        },
        ..NEED
    });
    let scrolled = || Event::Scrolled {
        view: V,
        by: 5.0,
        at: ms(0),
    };
    for fails in [false, true] {
        let mut views = pinned_v();
        let effects = on(&mut views, scrolled());
        let attempt = missing(&mut views, &effects);
        let ended = if fails { unread(attempt) } else { dropped(attempt) };
        on(&mut views, ended);

        let looked = |need: Need| (!fails).then_some(need.reserve);
        for _ in 0..2 {
            assert_eq!(asks_past(&mut views, attempt, 1, a, true), (None, false));
            let held = asks_past(&mut views, attempt, 1, b, false);
            assert_eq!(held, (looked(a), false), "failed: {fails}");
            assert_eq!(drawn(&on(&mut views, changed())), [V]);
        }
        let stale = asks_past(&mut views, attempt.next(), 1, b, true);
        assert_eq!(stale, (None, false), "not its target");

        let left = asks_past(&mut views, attempt, 1, b, true);
        assert_eq!(left, (looked(a), !fails), "failed: {fails}");
        if !fails {
            assert!(on(&mut views, dropped(attempt)).is_empty(), "the first one's");
            let effects = on(
                &mut views,
                Event::Dropped {
                    view: V,
                    attempt,
                    request: RequestId(1),
                },
            );
            assert_eq!(drawn(&effects), [V]);
            let held = asks_past(&mut views, attempt, 2, c, false);
            assert_eq!(held, (looked(b), false), "the second in its place");
            let left = asks_past(&mut views, attempt, 2, c, true);
            assert_eq!(left, (looked(b), true));
        }

        // A new target reads the first again.
        let effects = on(&mut views, scrolled());
        missing(&mut views, &effects);
    }
}

// ---- a hit moved to, seated on a real screen ----

/// Lines 0 to 59 printed, the screen below them: 61 rows held, so a view
/// 12 rows tall stands at row 49 at the bottom.
fn sixty() -> VtEmulator {
    let mut em = emulator(1000);
    print(&mut em, 0..60);
    em.close_frame();
    em
}

/// Where a view 12 rows tall at `position` stands to show the hit that
/// starts on line `line`.
fn revealing(em: &VtEmulator, position: Position, line: u64) -> Position {
    let draw = Draw {
        rows: 12,
        reveal: Some(TextPoint {
            line: LineNo(line),
            col: 0,
        }),
        ..draw(position, 0.0)
    };
    seat_on(em, &draw)
}

#[test]
fn a_hit_moved_to_stands_five_rows_inside_the_view_or_the_view_stays_pinned() {
    let em = sixty();
    let shows = |position, line| line_of(revealing(&em, position, line));
    // Above: its row 5 rows from the bottom edge.
    assert_eq!(shows(Position::Follow, 40), Some((34, 0.0)));
    assert_eq!(shows(pinned(10, 2.0), 14), Some((8, 0.0)));
    // Below: 5 rows from the top edge, never past the bottom's top.
    assert_eq!(shows(pinned(10, 2.0), 30), Some((25, 0.0)));
    assert_eq!(shows(pinned(10, 2.0), 58), Some((49, 0.0)));
    // Five rows inside already: pinned where it stands, on a whole row.
    assert_eq!(shows(pinned(10, 2.0), 15), Some((10, 0.0)));
    assert_eq!(shows(pinned(10, 2.0), 16), Some((10, 0.0)));
    assert_eq!(
        shows(Position::Follow, 55),
        Some((49, 0.0)),
        "a following view too"
    );
    // A line not held moves nothing.
    assert_eq!(shows(pinned(10, 2.0), 500), Some((10, 0.0)));
}

#[test]
fn a_view_a_hit_moved_to_stays_there_at_the_bottom_too_until_the_person_moves_it() {
    let mut em = sixty();
    let tall = |position, by| Draw {
        rows: 12,
        ..draw(position, by)
    };
    let revealed = revealing(&em, Position::Follow, 58);
    assert_eq!(line_of(revealed), Some((49, 0.0)), "the bottom's top");
    // Drawn again with nothing between: it stays, where a view the person
    // pinned there follows.
    assert_eq!(seat_on(&em, &tall(revealed, 0.0)), revealed);
    assert_eq!(seat_on(&em, &tall(pinned(49, 0.0), 0.0)), Position::Follow);
    // Output takes the hit away no more than it moves any pinned view.
    print(&mut em, 60..70);
    em.close_frame();
    assert_eq!(seat_on(&em, &tall(revealed, 0.0)), revealed);
    // The person moves it as any view: a row down, then to the bottom.
    let moved = seat_on(&em, &tall(revealed, ROW_PT));
    assert_eq!(line_of(moved), Some((50, 0.0)));
    assert!(matches!(
        moved,
        Position::Pinned {
            revealed: false,
            ..
        }
    ));
    assert_eq!(
        seat_on(&em, &tall(revealed, 20.0 * ROW_PT)),
        Position::Follow
    );
}

#[test]
fn a_hit_moved_to_stops_the_glide_and_a_screen_with_no_history_follows() {
    let em = sixty();
    let gliding = Draw {
        rows: 12,
        glide: Some(Segment {
            o0: 0.0,
            v0: 100.0,
            t0: ms(3),
        }),
        reveal: Some(TextPoint {
            line: LineNo(30),
            col: 0,
        }),
        ..draw(pinned(10, 0.0), 0.0)
    };
    let seated = seat(&em.view(), &gliding, em.wipes());
    assert_eq!(
        seated.viewport,
        Viewport::At {
            top: RowId {
                line: LineNo(25),
                sub: 0
            },
            offset_px: 0.0
        }
    );
    let mut short = emulator(1000);
    print(&mut short, 0..1);
    short.close_frame();
    assert_eq!(revealing(&short, Position::Follow, 0), Position::Follow);
}

/// The layout lists `shown` again at [`SIZE`], `without` taking no input
/// and every other view taking it.
fn without_input(views: &mut Views, shown: &[ViewId], without: ViewId) -> Vec<Effect> {
    let listed = shown
        .iter()
        .map(|&view| Listed {
            view,
            measure: hole(SIZE, ScrollerStyle::Legacy),
            input: view != without,
        })
        .collect();
    on(views, Event::Laid(listed))
}

fn turns(effects: &[Effect]) -> bool {
    effects
        .iter()
        .any(|effect| matches!(effect, Effect::Turn { .. }))
}

#[test]
fn the_wheel_over_a_view_without_input_scrolls_the_main_screen_and_never_turns() {
    let mut views = showing(&[V]);
    without_input(&mut views, &[V], V);
    let effects = on(&mut views, wheel(12.0, Mods::default(), 5));
    assert!(!turns(&effects), "never the program's: {effects:?}");
    assert_eq!(draw_of(&effects, V).by, -12.0, "up the history");
    seated(&mut views, &effects, pinned(10, 0.0));
    let glided = Event::Glided {
        view: V,
        v: 1000.0,
        at: ms(10),
    };
    assert_eq!(
        drawn(&on(&mut views, glided)),
        [V],
        "it glides on, as a turn the screen scrolled"
    );
    let shift = Mods {
        shift: true,
        ..Mods::default()
    };
    assert!(
        on(&mut views, wheel(12.0, shift, 20)).is_empty(),
        "a turn the screen does not read"
    );
    on(&mut views, alternate());
    assert!(
        on(&mut views, wheel(12.0, Mods::default(), 30)).is_empty(),
        "the alternate screen has no history to scroll"
    );
    // With input again, the turn is the screen's to place.
    on(&mut views, laid(vec![(V, SIZE)]));
    assert!(turns(&on(&mut views, wheel(12.0, Mods::default(), 40))));
}

#[test]
fn the_program_hears_only_the_focus_of_a_view_that_takes_input() {
    let mut views = showing(&[V, W]);
    without_input(&mut views, &[V, W], V);
    let effects = on(&mut views, Event::Focus { view: V, on: true });
    assert_eq!(refresh_of(&effects, V).cursor, SHOWN, "drawn focused");
    assert!(
        !effects.contains(&Effect::Focused(true)),
        "the program hears nothing: {effects:?}"
    );
    // Its input on: the program hears the focus it has now, and off again,
    // that it lost it.
    let effects = on(&mut views, laid(vec![(V, SIZE), (W, SIZE)]));
    assert_eq!(effects, [Effect::Focused(true)]);
    let effects = without_input(&mut views, &[V, W], V);
    assert_eq!(effects, [Effect::Focused(false)]);
    // The focus moves to W, which takes input: the program hears it.
    let effects = on(&mut views, Event::Focus { view: W, on: true });
    assert!(effects.contains(&Effect::Focused(true)), "{effects:?}");
    let effects = on(&mut views, Event::Focus { view: V, on: true });
    assert!(effects.contains(&Effect::Focused(false)), "{effects:?}");
}

#[test]
fn nothing_is_composed_in_a_view_without_input() {
    let mut views = showing(&[V]);
    let compose = |text: &str| Event::Preedit {
        view: V,
        text: text.into(),
    };
    on(&mut views, compose("に"));
    // Its input goes: what it composed goes with it.
    let effects = without_input(&mut views, &[V], V);
    assert_eq!(draw_of(&effects, V).preedit, None);
    assert!(on(&mut views, compose("ほ")).is_empty());
    assert_eq!(draw_of(&on(&mut views, changed()), V).preedit, None);
}

#[test]
fn what_the_person_writes_through_a_view_is_written_as_its_input_says() {
    let mut views = showing(&[V, W]);
    without_input(&mut views, &[V, W], V);
    assert!(
        writes(&views, None),
        "through no view: the deck's, or a drop"
    );
    assert!(writes(&views, Some(X)), "a view not laid yet");
    assert!(!writes(&views, Some(V)));
    assert!(writes(&views, Some(W)));
    // A hidden row retains its place, but loses the right to write even
    // when it accepted input on its last visible layout.
    on(&mut views, laid(vec![]));
    assert!(!writes(&views, Some(V)));
    assert!(!writes(&views, Some(W)));
    on(&mut views, laid(vec![(W, SIZE)]));
    assert!(writes(&views, Some(W)));
}

/// `V` and `W` shown, `V` holding everything a view holds over time: pinned
/// and gliding, its scrollbar over the content shown a while after its
/// scroll, a search reading the history a chunk at a time and a selection;
/// the chunk out, the glide's attempt and the fade's.
fn holding_everything() -> (Views, Chunk, Attempt, Attempt) {
    let mut views = showing(&[V, W]);
    on(&mut views, Event::Scroller(ScrollerStyle::Overlay));
    on(&mut views, main_screen(0, 100));
    let effects = on(&mut views, changed());
    seated(&mut views, &effects, pinned(10, 0.0));
    on(&mut views, wheel(1.0, Mods::default(), 5));
    let effects = on(
        &mut views,
        Event::Scrolled {
            view: V,
            by: 1.0,
            at: ms(5),
        },
    );
    seated(&mut views, &effects, pinned(10, 0.0));
    on(
        &mut views,
        Event::Glided {
            view: V,
            v: 1000.0,
            at: ms(10),
        },
    );
    let found = on(&mut views, find("alpha", 1));
    let page = pages(&found)[0].clone();
    on(&mut views, paged(&page, &[hit(100, 0, 5)]));
    on(
        &mut views,
        Event::SelectAll {
            view: V,
            first: LineNo(0),
            last: LineNo(120),
        },
    );
    let row = &views.rows[&V];
    assert!(row.selects(), "it selects");
    let glide = row.glide.expect("it glides").attempt;
    let fade = row.fade.expect("its scrollbar shows");
    (views, chunks(&found)[0].clone(), glide, fade)
}

#[test]
fn a_view_let_go_is_forgotten_whole_and_nothing_that_names_it_after_changes_anything() {
    let (mut views, chunk, glide, fade) = holding_everything();
    assert_ne!(work(&views), Owed::nothing(), "its glide and its fade");
    assert_eq!(
        on(&mut views, Event::Gone(vec![V])),
        [Effect::Gone(V)],
        "the screen keeps nothing for it; nothing drawn, told or let go"
    );
    assert_eq!(work(&views), Owed::nothing(), "no timer of it");
    assert_eq!(views.listed, [W]);
    assert!(!views.rows.contains_key(&V));
    let pointer = Pointer {
        at: POINT,
        button: Button::Left,
        action: Action::Down,
        clicks: 1,
        mods: Mods::default(),
    };
    let late = [
        Event::SelectAll {
            view: V,
            first: LineNo(0),
            last: LineNo(120),
        },
        find("beta", 2),
        scanned(&chunk, &[hit(60, 0, 5)], Some(40)),
        Event::Stopped {
            view: V,
            attempt: glide,
        },
        Event::Faded {
            view: V,
            attempt: fade,
        },
        wheel(1.0, Mods::default(), 50),
        Event::Pointer {
            view: V,
            pointer,
            hit: Box::new(Hit {
                text: None,
                link: None,
            }),
            tracking: false,
            thumb: false,
            seen: None,
        },
        Event::Gone(vec![V]),
    ];
    for event in late {
        assert_eq!(update(&views, event.clone()), stay(), "{event:?}");
    }
    // Nor is it laid out anew when the display's cell changes.
    let effects = on(
        &mut views,
        Event::Metrics(Metrics {
            scale: 1.0,
            ..METRICS
        }),
    );
    assert_eq!(drawn(&effects), [W]);
    assert!(!views.rows.contains_key(&V));
}

#[test]
fn a_view_only_hidden_keeps_its_row_whole_when_another_is_let_go() {
    let (mut views, _, _, _) = holding_everything();
    // V hidden — a dock tab not shown: laid out no more, still the page's,
    // pinned, gliding, selecting and searching.
    on(&mut views, laid(vec![(W, SIZE)]));
    let kept = views.rows[&V].clone();
    let owed = work(&views);
    assert_eq!(
        on(&mut views, Event::Gone(vec![W])),
        [Effect::Gone(W)],
        "nothing of V"
    );
    assert_eq!(views.rows.get(&V), Some(&kept), "V's row as it was");
    assert_eq!(work(&views), owed, "V's timers still owed");
    assert_eq!(views.listed, []);
}

#[test]
fn a_view_let_go_takes_the_focus_and_the_caret_and_the_program_hears_it_lost_if_it_heard_it() {
    let mut views = showing(&[V, W]);
    on(&mut views, Event::Focus { view: V, on: true });
    seated_at(&mut views, V, Some(caret(2, 3)));
    assert_eq!(views.caret, Some((V, caret(2, 3))));
    assert_eq!(
        on(&mut views, Event::Gone(vec![V])),
        [Effect::Gone(V), Effect::Focused(false)]
    );
    assert_eq!((views.focused, views.caret), (None, None));
    assert_eq!(blink_timer(&views), None);

    // Through a view without input the program never heard the focus.
    let mut views = showing(&[V, W]);
    let without = Listed {
        view: V,
        measure: hole(SIZE, ScrollerStyle::Legacy),
        input: false,
    };
    on(&mut views, Event::Laid(vec![without]));
    on(&mut views, Event::Focus { view: V, on: true });
    assert_eq!(on(&mut views, Event::Gone(vec![V])), [Effect::Gone(V)]);
    assert_eq!(views.focused, None);

    // A view the terminal holds nothing of changes nothing; one focused
    // before any layout listed it still takes the focus with it, and has no
    // rows of the screen to give up.
    let mut views = showing(&[W]);
    on(&mut views, Event::Focus { view: X, on: true });
    assert_eq!(update(&views, Event::Gone(vec![V])), stay());
    assert_eq!(
        on(&mut views, Event::Gone(vec![X])),
        [Effect::Focused(false)]
    );
}

#[test]
fn a_freed_terminal_releases_only_the_views_not_let_go() {
    let mut views = showing(&[W, V, X]);
    on(&mut views, Event::Gone(vec![V]));
    assert_eq!(
        on(&mut views, Event::Free),
        [Effect::Release(W), Effect::Release(X)]
    );
}

/// Those of `effects` that are what `wanted` is, whatever they name.
fn alike<'a>(effects: &'a [Effect], wanted: &Effect) -> Vec<&'a Effect> {
    let kind = std::mem::discriminant(wanted);
    effects
        .iter()
        .filter(|effect| std::mem::discriminant(*effect) == kind)
        .collect()
}

/// The requests `effects` make for a view's text.
fn text_requests(effects: &[Effect]) -> Vec<RequestId> {
    effects
        .iter()
        .filter_map(|effect| match effect {
            Effect::ReadText { request, .. } => Some(*request),
            _ => None,
        })
        .collect()
}

/// `click` on `V`, over a frame with no link underlined.
fn clicked(click: opening::ClickId) -> Event {
    Event::Clicked {
        view: V,
        click,
        shown: None,
    }
}

/// `click` on `V` told what its reading came to.
fn link_came(click: opening::ClickId, came: opening::Came) -> Event {
    Event::LinkCame {
        view: V,
        click,
        came,
    }
}

/// A click waits for a record as the screen falls, its view is hidden, moved
/// or gone, or the terminal is freed: that alone answers it, with no link, and
/// withdraws the request for its text. What the record's read or the link's
/// comes to after answers nothing more.
#[test]
fn a_click_waiting_for_its_text_is_answered_with_no_link_once_what_it_was_on_leaves() {
    let click = opening::ClickId(7);
    let scrolled = Event::Scrolled {
        view: V,
        by: 12.0,
        at: ms(5),
    };
    let cell = |col| TextPoint {
        line: LineNo(10),
        col,
    };
    let read = LinkTold {
        found: Found {
            start: cell(2),
            end: cell(9),
            link: Link {
                kind: LinkKind::Url,
                target: "https://x.dev".into(),
            },
        },
        whole: true,
    };
    for (what, leaves) in [
        ("the screen falls", Event::Fell),
        ("the view is hidden", laid(vec![(W, SIZE)])),
        ("the view moves", scrolled),
        ("the view is gone", Event::Gone(vec![V])),
        ("the terminal is freed", Event::Free),
    ] {
        let mut views = showing(&[V, W]);
        on(&mut views, clicked(click));
        let waits = link_came(click, opening::Came::Missing(NEED.reserve));
        let request = text_requests(&on(&mut views, waits))[0];
        assert!(views.opens(V, click), "not answered yet");

        let effects = on(&mut views, leaves);
        let answer = Effect::Opened { click, link: None };
        assert_eq!(alike(&effects, &answer), [&answer], "{what}");
        let dropped = Effect::DropText {
            view: V,
            request: Some(request),
        };
        assert!(effects.contains(&dropped), "{what}: {effects:?}");

        for late in [
            Event::TextLoaded { view: V, request },
            Event::TextFailed { view: V, request },
            link_came(click, opening::Came::Told(Some(read.clone()))),
        ] {
            assert!(on(&mut views, late).is_empty(), "{what}: answered already");
        }
    }
}

/// A click on a link and a double click on a word, each short of a record:
/// another request's answer is nothing to them, their own takes them on once.
/// Still short of that record, or refused it, they are over and ask for it no
/// more: the click with no link, the selection by the cells it shows.
#[test]
fn a_click_and_a_selection_ask_for_the_record_they_wait_for_only_once() {
    let click = opening::ClickId(7);
    let cell = TextPoint {
        line: LineNo(10),
        col: 2,
    };
    let unread = TextHit {
        point: cell,
        row: Unit::at(cell),
        beyond: 0,
        word: None,
        line: None,
    };
    let double_click = Event::Pointer {
        view: V,
        pointer: Pointer {
            at: POINT,
            button: Button::Left,
            action: Action::Down,
            clicks: 2,
            mods: Mods::default(),
        },
        hit: Box::new(Hit {
            text: Some(unread),
            link: None,
        }),
        tracking: false,
        thumb: false,
        seen: None,
    };
    let ask = taking::Ask {
        part: taking::Part::Start,
        grain: Grain::Word,
        behind: false,
    };
    let by_cells = Selection::new(Unit::at(cell), Kind::Cells, false);
    let presses = [
        (
            clicked(click),
            Event::LinkCame {
                view: V,
                click,
                came: opening::Came::Missing(NEED.reserve),
            },
            Effect::GoOpen { view: V, click },
            Effect::Opened { click, link: None },
            None,
        ),
        (
            double_click,
            Event::Took {
                view: V,
                ask,
                came: taking::Came::Missing(NEED.reserve),
            },
            Effect::Take { view: V, ask },
            Effect::SelectionRead {
                view: V,
                ended: taking::Ended::Cells,
            },
            Some(by_cells),
        ),
    ];
    for (press, short, goes_on, over, selection) in presses {
        for loaded in [true, false] {
            let mut views = showing(&[V]);
            on(&mut views, press.clone());
            let asked = text_requests(&on(&mut views, short.clone()));
            let [request] = asked[..] else {
                panic!("asked for once: {asked:?}");
            };

            let other = RequestId(request.0 + 1);
            for answer in [
                Event::TextLoaded {
                    view: V,
                    request: other,
                },
                Event::TextFailed {
                    view: V,
                    request: other,
                },
            ] {
                let effects = on(&mut views, answer);
                assert!(effects.is_empty(), "another's: {effects:?}");
            }

            let last = if loaded {
                let effects = on(&mut views, Event::TextLoaded { view: V, request });
                assert_eq!(alike(&effects, &goes_on), [&goes_on]);
                assert!(alike(&effects, &over).is_empty(), "{effects:?}");
                on(&mut views, short.clone())
            } else {
                let effects = on(&mut views, Event::TextFailed { view: V, request });
                assert!(alike(&effects, &goes_on).is_empty(), "{effects:?}");
                effects
            };
            assert_eq!(alike(&last, &over), [&over], "loaded: {loaded}");
            assert!(text_requests(&last).is_empty(), "loaded: {loaded}");
            assert_eq!(views.rows[&V].selection, selection, "loaded: {loaded}");
        }
    }
}

/// The ends of clicks' waits for open frames that `views` owe, each with its
/// delay.
fn open_waits(views: &Views) -> Vec<(Duration, Event)> {
    work(views)
        .into_iter()
        .filter_map(|work| match work {
            Work::After(delay, event @ Event::OpenLapsed { .. }) => Some((delay, event)),
            _ => None,
        })
        .collect()
}

/// A click has one second for open frames, from the first it meets on, be that
/// after a record's read: neither the close of a frame nor another open one
/// starts it anew. It is refused once: as the second is out, or, when a record
/// is read just then, by the first open frame after.
#[test]
fn a_click_waits_a_second_in_all_for_open_frames_and_is_refused_once() {
    let click = opening::ClickId(7);
    let lapse = Event::OpenLapsed { view: V, click };
    let goes_on = Effect::GoOpen { view: V, click };
    let refusal = Effect::Opened { click, link: None };
    let open = || link_came(click, opening::Came::Open);
    let missing = || link_came(click, opening::Came::Missing(NEED.reserve));
    for reads_as_time_ends in [false, true] {
        let mut views = showing(&[V]);
        on(&mut views, clicked(click));
        let request = text_requests(&on(&mut views, missing()))[0];
        let effects = on(&mut views, Event::TextLoaded { view: V, request });
        assert_eq!(alike(&effects, &goes_on), [&goes_on]);
        assert!(open_waits(&views).is_empty(), "no frame was open yet");

        let second = [(ms(1000), lapse.clone())];
        assert!(alike(&on(&mut views, open()), &refusal).is_empty());
        assert_eq!(open_waits(&views), second, "from the first open frame");
        let effects = on(&mut views, changed());
        assert_eq!(alike(&effects, &goes_on), [&goes_on]);
        assert_eq!(open_waits(&views), second, "the same as the frame closes");
        assert!(alike(&on(&mut views, open()), &refusal).is_empty());
        assert_eq!(open_waits(&views), second, "the same for another one");

        let last = if reads_as_time_ends {
            on(&mut views, changed());
            let request = text_requests(&on(&mut views, missing()))[0];
            assert_eq!(open_waits(&views), second, "the same as a record is read");
            assert!(on(&mut views, lapse.clone()).is_empty(), "the read goes on");
            assert!(open_waits(&views).is_empty(), "its time is out");
            let effects = on(&mut views, Event::TextLoaded { view: V, request });
            assert_eq!(alike(&effects, &goes_on), [&goes_on]);
            on(&mut views, open())
        } else {
            on(&mut views, lapse.clone())
        };
        assert_eq!(alike(&last, &refusal), [&refusal]);
        assert!(open_waits(&views).is_empty());
        for late in [lapse.clone(), open()] {
            assert!(on(&mut views, late).is_empty(), "refused already");
        }
    }
}

/// A click takes the place of one that waits for an open frame: the old one is
/// refused then, once, and its time running out late leaves the new one its
/// own.
#[test]
fn a_new_click_refuses_the_one_waiting_and_outlives_its_time() {
    let [old, new] = [7, 8].map(opening::ClickId);
    let lapse = |click| Event::OpenLapsed { view: V, click };
    let refusal = |click| Effect::Opened { click, link: None };
    let mut views = showing(&[V]);
    on(&mut views, clicked(old));
    on(&mut views, link_came(old, opening::Came::Open));
    assert_eq!(open_waits(&views), [(ms(1000), lapse(old))]);

    let effects = on(&mut views, clicked(new));
    assert_eq!(alike(&effects, &refusal(old)), [&refusal(old)]);
    assert!(open_waits(&views).is_empty(), "the old one's time goes too");
    on(&mut views, link_came(new, opening::Came::Open));
    let own = [(ms(1000), lapse(new))];
    assert_eq!(open_waits(&views), own);

    assert!(on(&mut views, lapse(old)).is_empty(), "refused already");
    assert!(views.opens(V, new), "the new one still waits");
    assert_eq!(open_waits(&views), own);
    let effects = on(&mut views, lapse(new));
    assert_eq!(alike(&effects, &refusal(new)), [&refusal(new)]);
}
