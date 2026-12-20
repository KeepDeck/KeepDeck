//! What lies under the pointer, on what keepdeck-vt read from real bytes,
//! and the pointer's arithmetic.

use std::sync::Arc;

use keepdeck_lifecycle_api::SessionId;
use keepdeck_vt::{LineNo, RowId};

use super::*;
use crate::domain::display::FrameSource;
use crate::domain::frame::{build, Bar, CursorLook, Overlay, Viewport};
use crate::domain::links::{Link, LinkKind};
use crate::domain::metrics::CellMetrics;
use crate::domain::screen_for_tests::screen;
use crate::domain::selection::LINE_END;
use crate::domain::theme::{Rgba, TerminalTheme};
use crate::domain::under::{LineRead, LinkRead, Moment, WordRead};
use crate::domain::views::Metrics;

/// 8 × 10 px cells at 2×: a cell 4 points wide, a row 5 tall.
const METRICS: Metrics = Metrics {
    cell: CellMetrics {
        width: 8,
        height: 10,
    },
    scale: 2.0,
};

fn point(line: u64, col: u32) -> TextPoint {
    TextPoint {
        line: LineNo(line),
        col,
    }
}

/// Three lines on a 20 × 3 screen: a word, wide characters, a URL.
fn three() -> VtEmulator {
    screen(
        20,
        3,
        "hello there\r\n日本 x\r\nsee https://a.b/c".as_bytes(),
    )
}

fn at(x: f64, y: f64) -> CssPoint {
    CssPoint { x, y }
}

/// The frame a view `cols` × `rows` draws of `em` through `viewport`.
fn drawn(
    em: &mut VtEmulator,
    cols: u16,
    rows: u16,
    viewport: Viewport,
    metrics: Metrics,
) -> Drawn {
    let grey = Rgba {
        r: 128,
        g: 128,
        b: 128,
        a: 255,
    };
    let theme = TerminalTheme {
        foreground: grey,
        background: grey,
        cursor: grey,
        selection: grey,
        found: grey,
        found_current: grey,
        scrollbar: grey,
        ansi: [grey; 16],
    };
    let overlay = Overlay {
        found: None,
        highlights: &[],
        cursor: CursorLook::Focused { on: true },
        preedit: None,
        bar: Bar::default(),
    };
    let view = em.view_at(usize::from(cols));
    let built = build(view, viewport, usize::from(rows), &theme, &overlay);
    Drawn {
        frame: Arc::new(built.frame),
        source: FrameSource {
            session: SessionId(1),
            revision: 0,
            buffer: 0,
            cols,
            rows,
            metrics: Some(metrics),
        },
    }
}

/// What lies under `at` in that frame, all of it read, the screen as it was
/// drawn.
fn hit(
    em: &mut VtEmulator,
    cols: u16,
    rows: u16,
    viewport: Viewport,
    metrics: Metrics,
    at: CssPoint,
) -> Hit {
    let drawn = drawn(em, cols, rows, viewport, metrics);
    let Some(place) = Place::of(&drawn, at) else {
        return Hit::default();
    };
    let now = Moment {
        buffer: drawn.source.buffer,
        revision: drawn.source.revision,
    };
    let word = WordRead::of(&drawn, &place).step(em, now);
    let line = LineRead::of(&drawn, &place).step(em, now);
    let link = place
        .cell
        .and_then(|_| LinkRead::over(&drawn, &place).step(em, now).expect("read"));
    Hit {
        text: Some(TextHit {
            word: word.expect("read"),
            line: Some(line.expect("read")),
            ..TextHit::of(&place)
        }),
        link: link.map(|told| told.found),
    }
}

/// The link a click at `at` in that frame opens.
fn link(
    em: &mut VtEmulator,
    cols: u16,
    rows: u16,
    viewport: Viewport,
    metrics: Metrics,
    at: CssPoint,
) -> Option<Link> {
    let drawn = drawn(em, cols, rows, viewport, metrics);
    super::link(em, &drawn, at, true)
}

/// The cell under `at` in a view of the whole screen of [`three`].
fn cell(em: &mut VtEmulator, x: f64, y: f64) -> Option<TextPoint> {
    let drawn = drawn(em, 20, 3, Viewport::Bottom, METRICS);
    Place::of(&drawn, at(x, y)).and_then(|place| place.cell)
}

fn text(em: &mut VtEmulator, viewport: Viewport, x: f64, y: f64) -> TextHit {
    hit(em, 20, 3, viewport, METRICS, at(x, y))
        .text
        .expect("a row under it")
}

#[test]
fn a_boundary_is_the_nearest_one_to_the_pointer() {
    let mut em = three();
    let on = |em: &mut VtEmulator, x| text(em, Viewport::Bottom, x, 1.0);
    // The cell is the one under it; the boundary moves on past its middle.
    assert_eq!(cell(&mut em, 1.0, 1.0), Some(point(0, 0)));
    assert_eq!(on(&mut em, 2.0).point, point(0, 0));
    assert_eq!(on(&mut em, 2.1).point, point(0, 1));
    assert_eq!(cell(&mut em, 2.1, 1.0), Some(point(0, 0)));
    // From the first column to past the last.
    assert_eq!(on(&mut em, -30.0).point, point(0, 0));
    assert_eq!(on(&mut em, 500.0).point, point(0, 20));
    assert_eq!(cell(&mut em, 500.0, 1.0), None, "beside the grid");
}

#[test]
fn a_boundary_on_a_wide_character_s_tail_moves_past_it() {
    let mut em = three();
    // Row 1: `日` in cells 0–1. Its middle rounds to its tail: past it.
    assert_eq!(text(&mut em, Viewport::Bottom, 4.0, 6.0).point, point(1, 2));
}

#[test]
fn the_row_under_the_pointer_and_past_the_view_its_edge_row() {
    let mut em = three();
    let below = text(&mut em, Viewport::Bottom, 2.1, 100.0);
    assert_eq!(below.point, point(2, 1), "the last row shown");
    assert_eq!(below.beyond, 15);
    let above = text(&mut em, Viewport::Bottom, 2.1, -10.0);
    assert_eq!(above.point, point(0, 1));
    assert_eq!(above.beyond, -4);
    assert_eq!(text(&mut em, Viewport::Bottom, 2.1, 7.0).beyond, 0);
    // A view a row tall pinned on line 1: its row is it.
    let pinned = Viewport::At {
        top: RowId {
            line: LineNo(1),
            sub: 0,
        },
        offset_px: 0.0,
    };
    let pinned = hit(&mut em, 20, 1, pinned, METRICS, at(1.0, 1.0)).text;
    assert_eq!(pinned.map(|hit| hit.point), Some(point(1, 0)));
}

#[test]
fn the_word_and_the_line_under_the_pointer() {
    let mut em = screen(4, 3, b"ab cdefg\r\nxy");
    // Line 0 takes rows `ab c` and `defg`; the pointer on `e`, row 1.
    let hit = text_at(&mut em, 5.0, 6.0);
    assert_eq!(hit.row.start, point(0, 4));
    assert_eq!(hit.row.end, point(0, LINE_END));
    let word = hit.word.expect("a word");
    assert_eq!((word.unit.start, word.unit.end), (point(0, 3), point(0, 8)));
    let line = hit.line.expect("the line as it was drawn");
    assert_eq!(
        (line.start, line.end),
        (point(0, 0), point(0, LINE_END))
    );
    // The first row ends where the second starts.
    assert_eq!(text_at(&mut em, 1.0, 1.0).row.end, point(0, 4));
}

#[test]
fn a_line_is_every_piece_of_it() {
    let mut em = screen(4, 3, b"one\r\nabcdefgh\r\nx");
    // `one` is above the view: its first row is `abcd`.
    let line = text_at(&mut em, 1.0, 1.0).line.expect("the line");
    assert_eq!(line.start, point(1, 0));
    assert_eq!(line.end, point(1, LINE_END));
}

fn text_at(em: &mut VtEmulator, x: f64, y: f64) -> TextHit {
    hit(em, 4, 3, Viewport::Bottom, METRICS, at(x, y))
        .text
        .expect("a row under it")
}

#[test]
fn the_link_on_the_cell_under_the_pointer() {
    let mut em = three();
    let link = |em: &mut VtEmulator, x| hit(em, 20, 3, Viewport::Bottom, METRICS, at(x, 11.0)).link;
    // `see ` then the URL from cell 4.
    assert_eq!(
        link(&mut em, 18.0).map(|found| found.link),
        Some(Link {
            kind: LinkKind::Url,
            target: "https://a.b/c".into(),
        })
    );
    assert_eq!(link(&mut em, 15.0), None, "the space before it");
    // A hyperlink the program wrote.
    let mut em = screen(20, 3, b"\x1b]8;;https://x.dev\x1b\\docs\x1b]8;;\x1b\\");
    let found = hit(&mut em, 20, 3, Viewport::Bottom, METRICS, at(1.0, 1.0)).link;
    assert_eq!(
        found.map(|found| found.link.target),
        Some("https://x.dev".into())
    );
}

#[test]
fn the_link_under_the_pointer_runs_across_a_program_s_own_wrap() {
    // A path a program 10 wide wrapped itself, indented by two.
    let mut em = screen(10, 3, b"/aa/bb/ccc\r\n  dd.ts");
    let path = "/aa/bb/cccdd.ts".to_string();
    // Over its tail: cell 3 of the second row.
    let under = hit(&mut em, 10, 3, Viewport::Bottom, METRICS, at(13.0, 6.0)).link;
    assert_eq!(
        under.map(|found| (found.start, found.end, found.link.target)),
        Some((point(0, 0), point(1, 7), path.clone()))
    );
    let opened = link(&mut em, 10, 3, Viewport::Bottom, METRICS, at(13.0, 6.0));
    assert_eq!(opened.map(|link| link.target), Some(path));
}

#[test]
fn a_click_opens_the_link_under_it_or_a_cell_from_it() {
    let mut em = three();
    let opens = |em: &mut VtEmulator, x| {
        link(em, 20, 3, Viewport::Bottom, METRICS, at(x, 11.0)).map(|link| link.target)
    };
    // The URL from cell 4: cell 3 is a cell from it, cell 2 two.
    assert_eq!(opens(&mut em, 18.0), Some("https://a.b/c".into()));
    assert_eq!(opens(&mut em, 13.0), Some("https://a.b/c".into()));
    assert_eq!(opens(&mut em, 9.0), None);
    // The program's hyperlink, a cell past its end.
    let mut em = screen(20, 3, b"\x1b]8;;https://x.dev\x1b\\docs\x1b]8;;\x1b\\");
    let past = link(&mut em, 20, 3, Viewport::Bottom, METRICS, at(17.0, 1.0));
    assert_eq!(past.map(|link| link.target), Some("https://x.dev".into()));
}

#[test]
fn a_view_with_no_row_or_no_measure_has_nothing_under_it() {
    let mut em = three();
    let unmeasured = Metrics {
        cell: CellMetrics {
            width: 0,
            height: 10,
        },
        ..METRICS
    };
    assert_eq!(
        hit(&mut em, 20, 3, Viewport::Bottom, unmeasured, at(1.0, 1.0)).text,
        None
    );
}

#[test]
fn a_drag_past_the_view_scrolls_one_line_and_up_to_fourteen_more() {
    // A view 100 points tall.
    assert_eq!(drag_scroll(0.0, 100.0), 0);
    assert_eq!(drag_scroll(100.0, 100.0), 0);
    assert_eq!(drag_scroll(f64::NAN, 100.0), 0);
    assert_eq!(drag_scroll(100.1, 100.0), 1);
    assert_eq!(drag_scroll(125.0, 100.0), 8);
    assert_eq!(drag_scroll(150.0, 100.0), 15);
    assert_eq!(drag_scroll(900.0, 100.0), 15);
    assert_eq!(drag_scroll(-0.1, 100.0), -1);
    assert_eq!(drag_scroll(-25.0, 100.0), -8);
    // Halves round up, as JavaScript rounds.
    assert_eq!(drag_scroll(112.5, 100.0), 5);
    assert_eq!(drag_scroll(-12.5, 100.0), -4);
    assert_eq!(drag_scroll(-900.0, 100.0), -15);
}

#[test]
fn the_cursor_is_the_scrollbar_s_then_a_link_s_then_option_s_then_the_mouse_s() {
    use CursorKind::*;
    assert_eq!(cursor(true, true, true, true), Default);
    assert_eq!(cursor(false, true, true, true), Pointer);
    assert_eq!(cursor(false, false, true, true), Crosshair);
    assert_eq!(cursor(false, false, false, true), Default);
    assert_eq!(cursor(false, false, false, false), Text);
}
