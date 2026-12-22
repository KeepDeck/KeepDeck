//! The builder's rules, each on a screen keepdeck-vt drew from real bytes.

use std::time::Duration;

use keepdeck_terminal_api::Grid;
use keepdeck_vt::{LineNo, RowId, ScrollExtent, Setup, VtEmulator};

use super::contrast::readable;
use super::shown::RowSource;
use super::*;
use crate::domain::attempt::Attempt;
use crate::domain::links::LONGEST;
use crate::domain::scroll::{stops_after, Segment};
use crate::domain::search::{Finding, Found, History, SearchOptions};
use crate::domain::theme::{Rgba, TerminalTheme};

fn rgba(r: u8, g: u8, b: u8, a: u8) -> Rgba {
    Rgba { r, g, b, a }
}

fn theme() -> TerminalTheme {
    TerminalTheme {
        foreground: rgba(212, 212, 216, 255),
        background: rgba(18, 18, 20, 255),
        cursor: rgba(236, 236, 239, 255),
        selection: rgba(114, 165, 243, 82),
        found: rgba(255, 254, 61, 89),
        found_current: rgba(238, 146, 59, 140),
        scrollbar: rgba(255, 255, 255, 89),
        ansi: std::array::from_fn(|i| {
            let i = 10 * i as u8;
            rgba(i, i + 1, i + 2, 255)
        }),
    }
}

/// An emulator in the theme's palette, with `scrollback` lines of history.
fn emulator(cols: usize, rows: usize, scrollback: usize) -> VtEmulator {
    VtEmulator::new(Setup {
        cols,
        rows,
        scrollback,
        palette: theme().palette(),
        new_line_mode: false,
        cursor_blink: true,
    })
}

/// Gives the emulator every byte, however many it takes a call.
fn feed(em: &mut VtEmulator, mut bytes: &[u8]) {
    while !bytes.is_empty() {
        let taken = em.process(bytes).unwrap_or(bytes.len());
        bytes = &bytes[taken..];
    }
}

fn screen(cols: usize, rows: usize, bytes: &[u8]) -> VtEmulator {
    let mut em = emulator(cols, rows, 100);
    feed(&mut em, bytes);
    em
}

/// 4 × 2 with lines 0–3 written: `1`, `2` in history, `3`, `4` on screen.
fn history() -> VtEmulator {
    screen(4, 2, b"1\r\n2\r\n3\r\n4")
}

/// What a view with the focus lays over its screen, the cursor shown:
/// `highlights`, and no composition.
fn focused(highlights: &[Highlight]) -> Overlay<'_> {
    Overlay {
        found: None,
        highlights,
        cursor: CursorLook::Focused { on: true },
        preedit: None,
        bar: Bar::default(),
    }
}

/// The Frame of a view with the focus as tall as the screen.
fn frame(em: &VtEmulator, viewport: Viewport, highlights: &[Highlight]) -> Frame {
    let rows = em.view().visible_rows();
    build(em.view(), viewport, rows, &theme(), &focused(highlights)).frame
}

/// The Frame of a view with the focus `rows` rows tall.
fn tall(em: &VtEmulator, viewport: Viewport, rows: usize, highlights: &[Highlight]) -> Frame {
    build(em.view(), viewport, rows, &theme(), &focused(highlights)).frame
}

fn at(top: u64, offset_px: f32) -> Viewport {
    Viewport::At {
        top: RowId {
            line: LineNo(top),
            sub: 0,
        },
        offset_px,
    }
}

fn lines(frame: &Frame) -> Vec<u64> {
    frame.rows.iter().map(|row| row.id.line.0).collect()
}

/// The first cell's text of every row.
fn texts(frame: &Frame) -> Vec<CellText> {
    frame
        .rows
        .iter()
        .map(|row| row.cells[0].text.clone())
        .collect()
}

fn cell(frame: &Frame, row: usize, col: usize) -> &FrameCell {
    &frame.rows[row].cells[col]
}

fn selection(start: (u64, u32), end: (u64, u32)) -> Highlight {
    let point = |(line, col): (u64, u32)| TextPoint {
        line: LineNo(line),
        col,
    };
    Highlight {
        kind: HighlightKind::Selection,
        start: point(start),
        end: point(end),
        shape: Shape::Linear,
    }
}

#[test]
fn text_fills_its_row_in_the_theme_s_default_colours() {
    // The cursor is hidden: a block cursor's colours are its cell's.
    let f = frame(&screen(4, 2, b"\x1b[?25lhi"), Viewport::Bottom, &[]);
    let t = theme();
    assert_eq!(f.rows.len(), 2);
    assert_eq!(f.rows[0].cells.len(), 4);
    assert_eq!(cell(&f, 0, 0).text, CellText::Char('h'));
    assert_eq!(cell(&f, 0, 1).text, CellText::Char('i'));
    assert_eq!(cell(&f, 0, 2).text, CellText::Blank);
    for c in f.rows.iter().flat_map(|row| &row.cells) {
        assert_eq!(c.fg, t.foreground);
        assert_eq!(c.bg, t.background);
        assert_eq!(c.width, CellWidth::Single);
        assert_eq!(c.style, CellStyle::default());
    }
}

#[test]
fn a_wide_char_takes_its_cell_and_a_tail() {
    let f = frame(&screen(4, 1, "日x".as_bytes()), Viewport::Bottom, &[]);
    assert_eq!(
        (&cell(&f, 0, 0).text, cell(&f, 0, 0).width),
        (&CellText::Char('日'), CellWidth::Wide)
    );
    assert_eq!(
        (&cell(&f, 0, 1).text, cell(&f, 0, 1).width),
        (&CellText::Blank, CellWidth::WideTail)
    );
    assert_eq!(cell(&f, 0, 2).text, CellText::Char('x'));
}

#[test]
fn palette_colours_come_from_the_theme_and_the_xterm_table() {
    let em = screen(10, 1, b"\x1b[31mA\x1b[38;5;196mB\x1b[38;2;1;2;3mC\x1b[41mD");
    let f = frame(&em, Viewport::Bottom, &[]);
    let t = theme();
    assert_eq!(cell(&f, 0, 0).fg, t.ansi[1]);
    assert_eq!(cell(&f, 0, 1).fg, rgba(255, 0, 0, 255));
    assert_eq!(cell(&f, 0, 2).fg, rgba(1, 2, 3, 255));
    assert_eq!(cell(&f, 0, 3).bg, t.ansi[1]);
}

#[test]
fn bold_makes_the_eight_base_colours_bright() {
    let em = screen(10, 1, b"\x1b[1;31mA\x1b[22;31mB\x1b[1;38;5;9mC\x1b[0;1mD");
    let f = frame(&em, Viewport::Bottom, &[]);
    let t = theme();
    assert_eq!(cell(&f, 0, 0).fg, t.ansi[9]);
    assert!(cell(&f, 0, 0).style.bold);
    assert_eq!(cell(&f, 0, 1).fg, t.ansi[1]);
    assert_eq!(cell(&f, 0, 2).fg, t.ansi[9]);
    assert_eq!(cell(&f, 0, 3).fg, t.foreground);
    assert!(cell(&f, 0, 3).style.bold);
}

#[test]
fn inverse_swaps_the_resolved_colours() {
    let f = frame(
        &screen(10, 1, b"\x1b[7mA\x1b[31;42;7mB"),
        Viewport::Bottom,
        &[],
    );
    let t = theme();
    assert_eq!(
        (cell(&f, 0, 0).fg, cell(&f, 0, 0).bg),
        (t.background, t.foreground)
    );
    assert_eq!(
        (cell(&f, 0, 1).fg, cell(&f, 0, 1).bg),
        (t.ansi[2], t.ansi[1])
    );
}

#[test]
fn bold_brightens_the_foreground_inverse_leaves_it_and_never_the_background() {
    // As xterm.js draws it: the codes are swapped first, then the foreground
    // that results is made bright; the background never is.
    let em = screen(10, 1, b"\x1b[1;7;31;42mB\x1b[0;1;7;31mC\x1b[0;1;7;38;5;3mD");
    let f = frame(&em, Viewport::Bottom, &[]);
    let t = theme();
    assert_eq!(
        (cell(&f, 0, 0).fg, cell(&f, 0, 0).bg),
        (t.ansi[10], t.ansi[1])
    );
    assert_eq!(
        (cell(&f, 0, 1).fg, cell(&f, 0, 1).bg),
        (t.background, t.ansi[1])
    );
    assert_eq!(
        (cell(&f, 0, 2).fg, cell(&f, 0, 2).bg),
        (t.background, t.ansi[3])
    );
}

#[test]
fn faint_halves_the_foreground_alpha_rounding_up() {
    let f = frame(&screen(10, 1, b"\x1b[2mA"), Viewport::Bottom, &[]);
    assert_eq!(
        cell(&f, 0, 0).fg,
        Rgba {
            a: 128,
            ..theme().foreground
        }
    );
}

#[test]
fn hidden_text_keeps_only_its_background() {
    let f = frame(&screen(10, 1, b"\x1b[8;4;9;53;41mA"), Viewport::Bottom, &[]);
    let a = cell(&f, 0, 0);
    assert_eq!(a.text, CellText::Blank);
    assert_eq!(a.bg, theme().ansi[1]);
    assert_eq!(a.style.underline, None);
    assert!(!a.style.strike);
    assert!(!a.style.overline);
}

#[test]
fn the_overline_reaches_both_columns_of_a_wide_character() {
    let f = frame(
        &screen(10, 1, "\x1b[?25l\x1b[53mA日\x1b[55mB".as_bytes()),
        Viewport::Bottom,
        &[],
    );
    let overline = |col| cell(&f, 0, col).style.overline;
    assert!(overline(0));
    assert!(overline(1) && overline(2), "the head and its tail");
    assert!(!overline(3), "55 ends it");
}

#[test]
fn underline_styles_and_strike() {
    let f = frame(
        &screen(10, 1, b"\x1b[4mA\x1b[4:2mB\x1b[24;9mC"),
        Viewport::Bottom,
        &[],
    );
    assert_eq!(
        cell(&f, 0, 0).style.underline,
        Some(Underline {
            style: UnderlineStyle::Single,
            color: theme().foreground
        })
    );
    assert_eq!(
        cell(&f, 0, 1).style.underline.map(|u| u.style),
        Some(UnderlineStyle::Double)
    );
    assert!(cell(&f, 0, 2).style.strike);
    assert_eq!(cell(&f, 0, 2).style.underline, None);
}

#[test]
fn italic_is_carried() {
    let f = frame(&screen(10, 1, b"\x1b[3mA"), Viewport::Bottom, &[]);
    assert!(cell(&f, 0, 0).style.italic);
}

#[test]
fn a_block_cursor_paints_its_cell_in_cursor_colours() {
    let f = frame(&screen(4, 2, b"ab\x1b[D"), Viewport::Bottom, &[]);
    let t = theme();
    assert_eq!(
        f.cursor,
        Some(FrameCursor {
            row: 0,
            col: 1,
            columns: 1,
            shape: CursorShape::Block,
            color: t.cursor
        })
    );
    assert_eq!(cell(&f, 0, 1).bg, t.cursor);
    assert_eq!(
        (cell(&f, 0, 0).fg, cell(&f, 0, 0).bg),
        (t.foreground, t.background)
    );
}

/// What `read` finds in the Frame of `bytes` written on a 6 × 2 screen, the
/// cursor moved onto column 1 of its first row, `highlights` laid over:
/// under a focused block cursor in its blink's on phase, then under every
/// other cursor — the block's off phase, a hollow one, an underline and a
/// bar.
fn under_each_cursor<T>(
    bytes: &str,
    highlights: &[Highlight],
    read: impl Fn(&Frame) -> T,
) -> (T, [T; 4]) {
    let drawn = |decscusr: u8, cursor: CursorLook| {
        let bytes = format!("{bytes}\x1b[1;2H\x1b[{decscusr} q");
        let em = screen(6, 2, bytes.as_bytes());
        let overlay = Overlay {
            found: None,
            highlights,
            cursor,
            preedit: None,
            bar: Bar::default(),
        };
        read(&build(em.view(), Viewport::Bottom, 2, &theme(), &overlay).frame)
    };
    let on = CursorLook::Focused { on: true };
    (
        drawn(2, on),
        [
            drawn(2, CursorLook::Focused { on: false }),
            drawn(2, CursorLook::Unfocused),
            drawn(4, on),
            drawn(6, on),
        ],
    )
}

#[test]
fn a_block_cursor_s_cells_show_no_sgr_underline_of_any_style() {
    // On a wide character, so on both its columns.
    for sgr in ["4", "4:2", "4:3", "4:4", "4:5"] {
        let bytes = format!("a\x1b[{sgr}m日");
        let (block, others) = under_each_cursor(&bytes, &[], |f| {
            [1, 2].map(|col| cell(f, 0, col).style.underline.is_some())
        });
        assert_eq!(block, [false; 2], "SGR {sgr} under the block");
        assert_eq!(others, [[true; 2]; 4], "SGR {sgr} under any other cursor");
    }
}

#[test]
fn a_block_cursor_s_cell_shows_no_strike_through() {
    let (block, others) = under_each_cursor("a\x1b[9mb", &[], |f| cell(f, 0, 1).style.strike);
    assert!(!block);
    assert_eq!(others, [true; 4]);
}

#[test]
fn a_block_cursor_s_cell_shows_no_overline() {
    let (block, others) = under_each_cursor("a\x1b[53mb", &[], |f| cell(f, 0, 1).style.overline);
    assert!(!block);
    assert_eq!(others, [true; 4]);
}

#[test]
fn a_block_cursor_s_glyph_keeps_its_bold_face() {
    let (block, others) = under_each_cursor("a\x1b[1mb", &[], |f| {
        (cell(f, 0, 1).text.clone(), cell(f, 0, 1).style.bold)
    });
    assert_eq!(block, (CellText::Char('b'), true));
    for other in others {
        assert_eq!(other, (CellText::Char('b'), true));
    }
}

#[test]
fn a_block_cursor_s_glyph_keeps_its_italic_face() {
    let (block, others) = under_each_cursor("a\x1b[3mb", &[], |f| {
        (cell(f, 0, 1).text.clone(), cell(f, 0, 1).style.italic)
    });
    assert_eq!(block, (CellText::Char('b'), true));
    for other in others {
        assert_eq!(other, (CellText::Char('b'), true));
    }
}

#[test]
fn a_block_cursor_s_glyph_keeps_its_own_colour_where_it_reads_on_the_cursor() {
    let t = theme();
    // ANSI 1 is dark here, and so is the background an inverse cell's
    // glyph takes: both read on the light cursor.
    for (bytes, own) in [("a\x1b[31mb", t.ansi[1]), ("a\x1b[7mb", t.background)] {
        let (block, others) = under_each_cursor(bytes, &[], |f| cell(f, 0, 1).fg);
        assert_eq!(block, own, "{bytes:?} under the block");
        assert_eq!(others, [own; 4], "{bytes:?} under any other cursor");
    }
}

#[test]
fn a_block_cursor_s_glyph_too_close_to_the_cursor_moves_until_it_reads() {
    let t = theme();
    // The foreground is light, as the cursor is. Faint ANSI 1 is dark, but
    // half see-through it shows mid grey on the cursor.
    let faint = Rgba {
        a: 128,
        ..t.ansi[1]
    };
    for (bytes, own) in [("ab", t.foreground), ("a\x1b[2;31mb", faint)] {
        let (block, others) = under_each_cursor(bytes, &[], |f| cell(f, 0, 1).fg);
        let moved = readable(own, t.cursor);
        assert_ne!(moved, own, "{bytes:?} is too close to the cursor");
        assert_eq!(block, moved, "{bytes:?} under the block");
        assert_eq!(others, [own; 4], "{bytes:?} under any other cursor");
    }
}

/// A Frame's spans, each its row and its columns ([`spans_of`]).
type Spans = Vec<(u16, u16, u16)>;

/// The spans a highlight of `kind` over the first four cells of `bytes`
/// lays, the cursor on column 1: under a focused block cursor and under
/// every other cursor ([`under_each_cursor`]).
fn spans_around_the_cursor(bytes: &str, kind: HighlightKind) -> (Spans, [Spans; 4]) {
    let laid = [highlight(kind, Shape::Linear, (0, 0), (0, 4))];
    under_each_cursor(bytes, &laid, spans_of)
}

#[test]
fn a_block_cursor_s_cell_shows_no_link_line() {
    let (block, others) = spans_around_the_cursor("abcd", HighlightKind::Link);
    assert_eq!(block, [(0, 0, 1), (0, 2, 4)]);
    for spans in others {
        assert_eq!(spans, [(0, 0, 4)]);
    }
}

#[test]
fn a_block_cursor_s_cells_keep_the_selection_under_their_glyph() {
    use SpanLook::{Tint, TintUnderGlyph as Under};
    let laid = [highlight(
        HighlightKind::Selection,
        Shape::Linear,
        (0, 0),
        (0, 4),
    )];
    let looks = |f: &Frame| {
        f.highlights
            .iter()
            .map(|span| (span.start_col, span.end_col, span.look))
            .collect::<Vec<_>>()
    };
    let (block, others) = under_each_cursor("abcd", &laid, looks);
    assert_eq!(block, [(0, 1, Tint), (1, 2, Under), (2, 4, Tint)]);
    for spans in others {
        assert_eq!(spans, [(0, 4, Tint)]);
    }
    let (block, _) = under_each_cursor("a日d", &laid, looks);
    assert_eq!(
        block,
        [(0, 1, Tint), (1, 3, Under), (3, 4, Tint)],
        "both columns of a wide one"
    );
}

#[test]
fn a_block_cursor_cuts_only_its_own_row_s_spans() {
    let laid = [highlight(
        HighlightKind::Found,
        Shape::Linear,
        (0, 0),
        (1, 4),
    )];
    let (block, others) = under_each_cursor("abcd\r\nefgh", &laid, spans_of);
    assert_eq!(block, [(0, 0, 1), (0, 2, 6), (1, 0, 4)]);
    for spans in others {
        assert_eq!(spans, [(0, 0, 6), (1, 0, 4)]);
    }
}

#[test]
fn a_block_cursor_s_cell_shows_no_found_tint() {
    for kind in [HighlightKind::Found, HighlightKind::FoundCurrent] {
        let (block, others) = spans_around_the_cursor("abcd", kind);
        assert_eq!(block, [(0, 0, 1), (0, 2, 4)], "{kind:?}");
        for spans in others {
            assert_eq!(spans, [(0, 0, 4)], "{kind:?}");
        }
    }
}

#[test]
fn cursor_shape_follows_decscusr() {
    let t = theme();
    for (decscusr, shape) in [
        (1, CursorShape::Block),
        (2, CursorShape::Block),
        (3, CursorShape::Underline),
        (4, CursorShape::Underline),
        (5, CursorShape::Beam),
        (6, CursorShape::Beam),
    ] {
        let bytes = format!("ab\x1b[D\x1b[{decscusr} q");
        let f = frame(&screen(4, 2, bytes.as_bytes()), Viewport::Bottom, &[]);
        assert_eq!(
            f.cursor.map(|c| c.shape),
            Some(shape),
            "DECSCUSR {decscusr}"
        );
        if shape != CursorShape::Block {
            assert_eq!(
                (cell(&f, 0, 1).fg, cell(&f, 0, 1).bg),
                (t.foreground, t.background),
                "DECSCUSR {decscusr} leaves the cell's colours"
            );
        }
    }
}

#[test]
fn a_hidden_cursor_is_not_in_the_frame() {
    let f = frame(&screen(4, 2, b"ab\x1b[?25l"), Viewport::Bottom, &[]);
    assert_eq!(f.cursor, None);
    let cursor = theme().cursor;
    assert!(f
        .rows
        .iter()
        .flat_map(|row| &row.cells)
        .all(|c| c.bg != cursor));
}

#[test]
fn a_cursor_at_a_pending_wrap_stands_on_the_last_column() {
    let em = screen(4, 2, b"abcd");
    assert_eq!(
        em.view().cursor().col,
        4,
        "the fork reports the pending wrap"
    );
    let f = frame(&em, Viewport::Bottom, &[]);
    assert_eq!(f.cursor.map(|c| c.col), Some(3));
}

#[test]
fn a_cursor_on_a_wide_char_covers_both_cells() {
    let f = frame(&screen(4, 2, "日\x1b[2D".as_bytes()), Viewport::Bottom, &[]);
    let cursor = theme().cursor;
    assert_eq!(f.cursor.map(|c| (c.col, c.columns)), Some((0, 2)));
    assert_eq!(cell(&f, 0, 0).bg, cursor);
    assert_eq!(cell(&f, 0, 1).bg, cursor);
    assert_ne!(cell(&f, 0, 2).bg, cursor);
}

#[test]
fn the_cursor_outside_the_viewport_is_not_drawn() {
    let f = frame(&history(), at(0, 0.0), &[]);
    assert_eq!(f.cursor, None);
}

#[test]
fn the_viewport_shows_lines_from_its_top() {
    let em = history();
    let top = frame(&em, at(0, 0.0), &[]);
    assert_eq!(lines(&top), [0, 1]);
    assert_eq!(texts(&top), [CellText::Char('1'), CellText::Char('2')]);
    assert_eq!(lines(&frame(&em, Viewport::Bottom, &[])), [2, 3]);
}

#[test]
fn top_is_clamped_to_the_lines_held() {
    let mut em = emulator(4, 2, 2);
    feed(&mut em, b"1\r\n2\r\n3\r\n4\r\n5\r\n6");
    assert_eq!(em.view().first(), LineNo(2), "the fork keeps lines 2–5");
    assert_eq!(lines(&frame(&em, at(0, 0.0), &[])), [2, 3]);
    assert_eq!(lines(&frame(&em, at(3, 0.0), &[])), [3, 4]);
    assert_eq!(lines(&frame(&em, at(99, 0.0), &[])), [4, 5]);
    let bottom = frame(&em, Viewport::Bottom, &[]);
    assert_eq!(lines(&bottom), [4, 5]);
    assert_eq!(texts(&bottom), [CellText::Char('5'), CellText::Char('6')]);
}

#[test]
fn a_frame_s_grid_is_its_rows_cells_by_the_screen_s_rows_without_the_offset_s_extra_row() {
    let em = history();
    let whole = Grid { cols: 4, rows: 2 };
    assert_eq!(frame(&em, at(0, 0.0), &[]).grid(), whole);
    assert_eq!(
        frame(&em, at(0, 7.5), &[]).grid(),
        whole,
        "the row a sub-row offset adds is not the grid's"
    );
    assert_eq!(
        tall(&em, at(0, 0.0), 1, &[]).grid(),
        Grid { cols: 4, rows: 1 }
    );
}

#[test]
fn a_sub_row_offset_adds_the_row_below_and_none_at_the_bottom() {
    let em = history();
    let up = frame(&em, at(0, 7.5), &[]);
    assert_eq!(lines(&up), [0, 1, 2]);
    assert_eq!(up.offset_px, 7.5);
    let bottom = frame(&em, at(2, 7.5), &[]);
    assert_eq!(lines(&bottom), [2, 3]);
    assert_eq!(bottom.offset_px, 0.0);
    for offset_px in [-3.0, f32::NAN, f32::INFINITY] {
        let f = frame(&em, at(0, offset_px), &[]);
        assert_eq!(lines(&f), [0, 1], "offset {offset_px}");
        assert_eq!(f.offset_px, 0.0, "offset {offset_px}");
    }
}

#[test]
fn the_window_is_the_rows_the_frame_shows() {
    let mut em = emulator(4, 2, 100);
    // Line 0 wraps into two rows: the window names a row, not a line.
    feed(&mut em, b"abcdef\r\n2\r\n3\r\n4");
    for viewport in [
        Viewport::Bottom,
        at(0, 0.0),
        at(0, 7.5),
        Viewport::At {
            top: RowId {
                line: LineNo(0),
                sub: 1,
            },
            offset_px: 0.0,
        },
        at(99, 0.0),
    ] {
        let f = frame(&em, viewport, &[]);
        assert_eq!(
            window(&em.view(), viewport, 2),
            (f.rows[0].id, f.rows.len()),
            "{viewport:?}"
        );
    }
    // A taller view's, and a glide's every row.
    let em = numbered(200);
    for (viewport, rows) in [
        (Viewport::Bottom, 5),
        (at(3, 7.5), 4),
        (gliding(10, 0.0, 2000.0), 2),
        (gliding(100, 3.0, -2000.0), 3),
    ] {
        let f = tall(&em, viewport, rows, &[]);
        assert_eq!(
            window(&em.view(), viewport, rows),
            (f.rows[0].id, f.rows.len()),
            "{viewport:?} in {rows} rows"
        );
    }
}

#[test]
fn a_selection_is_one_span_per_row_clipped_to_the_frame() {
    let f = frame(&history(), at(1, 0.0), &[selection((1, 2), (3, 1))]);
    let color = theme().selection;
    assert_eq!(lines(&f), [1, 2]);
    assert_eq!(
        f.highlights,
        [
            FrameSpan {
                row: 0,
                start_col: 2,
                end_col: 4,
                color,
                look: SpanLook::Tint,
            },
            FrameSpan {
                row: 1,
                start_col: 0,
                end_col: 4,
                color,
                look: SpanLook::Tint,
            },
        ]
    );
    // From a line above the frame to one inside it: nothing past its end.
    let f = frame(&history(), at(1, 0.0), &[selection((0, 1), (1, 3))]);
    assert_eq!(
        f.highlights,
        [FrameSpan {
            row: 0,
            start_col: 0,
            end_col: 3,
            color,
            look: SpanLook::Tint,
        }]
    );
}

#[test]
fn a_selection_is_clipped_to_the_row_s_columns() {
    let f = frame(&history(), at(1, 0.0), &[selection((1, 9), (2, 7))]);
    assert_eq!(
        f.highlights
            .iter()
            .map(|s| (s.row, s.start_col, s.end_col))
            .collect::<Vec<_>>(),
        [(1, 0, 4)]
    );
}

#[test]
fn a_reversed_highlight_is_normalised_and_an_empty_one_draws_nothing() {
    let em = history();
    let forward = frame(&em, at(1, 0.0), &[selection((1, 2), (3, 1))]);
    let reversed = frame(&em, at(1, 0.0), &[selection((3, 1), (1, 2))]);
    assert_eq!(reversed.highlights, forward.highlights);
    let empty = frame(&em, at(1, 0.0), &[selection((1, 2), (1, 2))]);
    assert_eq!(empty.highlights, []);
}

#[test]
fn highlights_keep_the_order_given() {
    let em = history();
    let f = frame(
        &em,
        at(1, 0.0),
        &[selection((2, 0), (2, 1)), selection((1, 0), (1, 1))],
    );
    assert_eq!(
        f.highlights.iter().map(|s| s.row).collect::<Vec<_>>(),
        [1, 0]
    );
}

/// The hits of `query` on `em`'s lines, as a view's search finds them:
/// its live lines read, then its history, chunk by chunk.
fn found_on(em: &mut VtEmulator, query: &str) -> Found {
    let attempt = Attempt::default().next();
    let change = Finding::find(1, query, SearchOptions::default(), attempt, History::of(em));
    let mut finding = change.finding;
    let mut pages: std::collections::VecDeque<crate::domain::search::Page> =
        change.pages.into();
    loop {
        if let Some(page) = pages.pop_front() {
            let scanned = page.read(em);
            let next = finding
                .page_scanned(&page, &scanned)
                .expect("its own page");
            finding = next.finding;
            pages.extend(next.pages);
            continue;
        }
        let Some((out, chunk)) = finding.chunk() else {
            break;
        };
        finding = out;
        let scanned = chunk.read(em);
        let next = finding
            .scanned(chunk.attempt, &scanned)
            .expect("its own chunk");
        finding = next.finding;
        pages.extend(next.pages);
    }
    finding.found().clone()
}

#[test]
fn a_search_s_hits_are_tinted_on_the_shown_rows_alone_under_the_selection_and_the_link() {
    // `ab` and `ab ab` in the history, `cd ab` and `zz` on the screen.
    let mut em = screen(6, 2, b"ab\r\nab ab\r\ncd ab\r\nzz");
    let found = found_on(&mut em, "ab");
    assert_eq!(found.count(), 4);
    // Lines 1 and 2 whole: the text's end, the start of line 3, is not in it.
    let shown = TextPoint {
        line: LineNo(1),
        col: 0,
    }..TextPoint {
        line: LineNo(3),
        col: 0,
    };
    let found_hits = found.tinted(&found.shown(&mut em, shown));
    let link = Highlight {
        kind: HighlightKind::Link,
        ..selection((1, 0), (1, 2))
    };
    let laid = [selection((2, 0), (2, 5)), link];
    let overlay = Overlay {
        found: Some(found_hits.as_slice()),
        ..focused(&laid)
    };
    let f = build(em.view(), at(1, 0.0), 2, &theme(), &overlay).frame;
    assert_eq!(lines(&f), [1, 2]);
    let t = theme();
    let spans: Vec<_> = f
        .highlights
        .iter()
        .map(|span| {
            (
                span.row,
                span.start_col,
                span.end_col,
                span.color,
                span.look,
            )
        })
        .collect();
    assert_eq!(
        spans,
        [
            (0, 0, 2, t.found, SpanLook::Tint),
            (0, 3, 5, t.found, SpanLook::Tint),
            (1, 3, 5, t.found_current, SpanLook::Tint),
            (1, 0, 5, t.selection, SpanLook::Tint),
            (0, 0, 2, t.foreground, SpanLook::Underline),
        ],
        "line 0's hit is not shown; the newest is the current one"
    );
}

#[test]
fn a_wide_tail_draws_no_glyph() {
    let f = frame(
        &screen(4, 1, "\x1b[?25l漢".as_bytes()),
        Viewport::Bottom,
        &[],
    );
    assert_eq!(cell(&f, 0, 0).text, CellText::Char('漢'));
    assert_eq!(cell(&f, 0, 1).text, CellText::Blank);
    assert_eq!(cell(&f, 0, 1).width, CellWidth::WideTail);
}

#[test]
fn a_cluster_is_one_cell_of_text() {
    let f = frame(
        &screen(4, 1, "\x1b[?25le\u{301} \u{301}".as_bytes()),
        Viewport::Bottom,
        &[],
    );
    assert_eq!(cell(&f, 0, 0).text, CellText::Cluster("e\u{301}".into()));
    assert_eq!(cell(&f, 0, 1).text, CellText::Cluster(" \u{301}".into()));
    assert_eq!(cell(&f, 0, 2).text, CellText::Blank);
}

#[test]
fn sgr_58_colours_underline() {
    let em = screen(
        10,
        1,
        b"\x1b[?25l\x1b[4;58;2;1;2;3mA\x1b[58;5;2mB\x1b[1;58;5;2mC\x1b[22;59mD\x1b[2;58;5;2mE\x1b[59mF",
    );
    let f = frame(&em, Viewport::Bottom, &[]);
    let t = theme();
    let colour = |col| cell(&f, 0, col).style.underline.map(|u| u.color);
    assert_eq!(colour(0), Some(rgba(1, 2, 3, 255)));
    assert_eq!(colour(1), Some(t.ansi[2]));
    assert_eq!(colour(2), Some(t.ansi[10]), "bold brightens an index");
    assert_eq!(
        colour(3),
        Some(t.foreground),
        "SGR 59 goes back to the text's"
    );
    assert_eq!(colour(4), Some(t.ansi[2]), "faint leaves it whole");
    assert_eq!(
        colour(5),
        Some(Rgba {
            a: 128,
            ..t.foreground
        }),
        "with none, the text's as faint draws it"
    );
}

#[test]
fn underline_colour_ignores_inverse() {
    let em = screen(10, 1, b"\x1b[?25l\x1b[4;7;31;58;5;2mA\x1b[59mB");
    let f = frame(&em, Viewport::Bottom, &[]);
    let t = theme();
    assert_eq!(
        cell(&f, 0, 0).style.underline.map(|u| u.color),
        Some(t.ansi[2])
    );
    assert_eq!(
        cell(&f, 0, 1).style.underline.map(|u| u.color),
        Some(t.background),
        "with none, the drawn foreground"
    );
}

#[test]
fn curly_underline_reaches_frame() {
    let em = screen(10, 1, b"\x1b[?25l\x1b[4:3mA\x1b[4:4mB\x1b[4:5mC\x1b[4:0mD");
    let f = frame(&em, Viewport::Bottom, &[]);
    let style = |col| cell(&f, 0, col).style.underline.map(|u| u.style);
    assert_eq!(style(0), Some(UnderlineStyle::Curly));
    assert_eq!(style(1), Some(UnderlineStyle::Dotted));
    assert_eq!(style(2), Some(UnderlineStyle::Dashed));
    assert_eq!(style(3), None);
}

#[test]
fn a_row_tells_that_it_goes_on_from_the_one_above_painted_again_too() {
    let em = screen(4, 3, b"abcdef\r\ngh");
    let f = frame(&em, Viewport::Bottom, &[]);
    let read: Vec<bool> = f.rows.iter().map(|row| row.continues).collect();
    assert_eq!(read, [false, true, false]);
    let painted = f.rows.iter().map(|row| RowSource::Painted(row).continues());
    assert_eq!(painted.collect::<Vec<bool>>(), read);
}

/// `text` written under an OSC 8 link to `uri`, the link closed after it.
fn linked(uri: &str, text: &str) -> String {
    format!("\x1b]8;;{uri}\x1b\\{text}\x1b]8;;\x1b\\")
}

#[test]
fn a_print_tells_apart_the_addresses_that_open_and_no_others() {
    // An address of `len` bytes that ends in `last`.
    let sized = |len: usize, last: char| {
        let width = len - 1;
        format!("{:x<width$}{last}", "https://a.b/")
    };
    let live = |bytes: &str| screen(10, 2, bytes.as_bytes()).view().row(0).into_owned();
    let under = |uri: &str| live(&linked(uri, "界b"));
    // Painted from the history, whose cells only say that there is a link.
    let em = screen(10, 1, (linked("https://a.b", "界b") + "\r\n").as_bytes());
    let top = RowId {
        line: LineNo(0),
        sub: 0,
    };
    let shown = em.view().display_rows(top, 1);
    let untold = &*shown.rows[0].row;
    let head = &untold.cells()[0];
    assert!(head.has_hyperlink() && head.hyperlink().is_none());

    let long = RowPrint::of(&under(&sized(LONGEST + 1, '1')));
    assert!(long.tells_uris());
    assert!(long.matches(&under(&sized(LONGEST + 1, '2'))), "as long");
    assert!(long.matches(untold), "one not told");
    assert!(!long.matches(&live("界b")), "no link");
    assert!(!long.matches(&under(&sized(LONGEST, '1'))), "it opens");

    let most = RowPrint::of(&under(&sized(LONGEST, '1')));
    assert!(most.matches(&under(&sized(LONGEST, '1'))), "the same");
    assert!(!most.matches(&under(&sized(LONGEST, '2'))), "another");
    assert!(!most.matches(untold), "one not told");

    // One that opens nothing beside one that opens is not the same going on.
    let (one, none) = ("http://x", sized(LONGEST + 1, '1'));
    let beside = live(&(linked(one, "a") + &linked(&none, "b")));
    let on_both = live(&linked(one, "ab"));
    assert_ne!(RowPrint::of(&beside), RowPrint::of(&on_both));
}

#[test]
fn every_cell_of_an_osc_8_link_is_dashed_without_sgr_4_or_the_pointer() {
    // Any URI, not only one a click opens; the space in its text too.
    let bytes = format!("\x1b[?25lx{}y", linked("file:///a", "a b"));
    let em = screen(10, 1, bytes.as_bytes());
    let dashed = Some(Underline {
        style: UnderlineStyle::Dashed,
        color: theme().foreground,
    });
    let underline = |f: &Frame, col| cell(f, 0, col).style.underline;
    let f = frame(&em, Viewport::Bottom, &[]);
    assert_eq!(underline(&f, 0), None, "before it");
    for col in 1..4 {
        assert_eq!(underline(&f, col), dashed, "column {col}");
    }
    assert_eq!(underline(&f, 4), None, "after it");
    // Under the pointer: the same dashes, its line over them.
    let hovered = [highlight(
        HighlightKind::Link,
        Shape::Linear,
        (0, 1),
        (0, 4),
    )];
    let f = frame(&em, Viewport::Bottom, &hovered);
    for col in 1..4 {
        assert_eq!(underline(&f, col), dashed, "hovered, column {col}");
    }
    let looks: Vec<_> = f
        .highlights
        .iter()
        .map(|span| (span.start_col, span.end_col, span.look))
        .collect();
    assert_eq!(looks, [(1, 4, SpanLook::Underline)]);
}

#[test]
fn a_link_s_dash_takes_the_place_of_any_sgr_4_style_in_the_underline_s_colour() {
    let t = theme();
    let inside =
        "\x1b[4mA\x1b[4:2mB\x1b[4:3mC\x1b[4:4mD\x1b[24mE\x1b[58;5;2mF\x1b[0;7;31mG\x1b[0;2mH";
    let bytes = format!("\x1b[?25l{}\x1b[4:3mI", linked("https://k.d", inside));
    let f = frame(&screen(12, 1, bytes.as_bytes()), Viewport::Bottom, &[]);
    let underline = |col| cell(&f, 0, col).style.underline;
    let dashed = |color| {
        Some(Underline {
            style: UnderlineStyle::Dashed,
            color,
        })
    };
    for (col, sgr) in ["4", "4:2", "4:3", "4:4", "24"].into_iter().enumerate() {
        assert_eq!(underline(col), dashed(t.foreground), "SGR {sgr}");
    }
    assert_eq!(underline(5), dashed(t.ansi[2]), "SGR 58's colour");
    assert_eq!(
        underline(6),
        dashed(t.background),
        "inverse: the drawn foreground"
    );
    assert_eq!(
        underline(7),
        dashed(Rgba {
            a: 128,
            ..t.foreground
        }),
        "faint: the text's as faint draws it"
    );
    assert_eq!(
        underline(8).map(|u| u.style),
        Some(UnderlineStyle::Curly),
        "past the link, SGR 4's again"
    );
}

#[test]
fn a_link_s_dash_reaches_both_columns_of_a_wide_character() {
    let bytes = format!("\x1b[?25l{}x", linked("https://k.d", "日"));
    let f = frame(&screen(10, 1, bytes.as_bytes()), Viewport::Bottom, &[]);
    let style = |col| cell(&f, 0, col).style.underline.map(|u| u.style);
    assert_eq!(style(0), Some(UnderlineStyle::Dashed));
    assert_eq!(style(1), Some(UnderlineStyle::Dashed), "its tail");
    assert_eq!(style(2), None);
}

#[test]
fn hidden_link_text_shows_no_dash() {
    let hidden = format!("\x1b[?25l\x1b[8m{}", linked("https://k.d", "ab"));
    let f = frame(&screen(10, 1, hidden.as_bytes()), Viewport::Bottom, &[]);
    assert_eq!(cell(&f, 0, 0).style.underline, None, "hidden text");
}

#[test]
fn a_link_s_cell_under_a_block_cursor_shows_no_dash_but_shows_it_off_phase_and_hollow() {
    // The cursor on the link's middle cell, its text underlined by SGR 4 too.
    let bytes = format!("\x1b[4m{}\x1b[2D", linked("https://k.d", "abc"));
    let em = screen(10, 2, bytes.as_bytes());
    let style = |look| {
        let f = overlaid(&em, look, None).frame;
        (0..3)
            .map(|col| cell(&f, 0, col).style.underline.map(|u| u.style))
            .collect::<Vec<_>>()
    };
    let dashed = Some(UnderlineStyle::Dashed);
    assert_eq!(
        style(CursorLook::Focused { on: true }),
        [dashed, None, dashed],
        "a block cursor covers its cell's"
    );
    assert_eq!(
        style(CursorLook::Focused { on: false }),
        [dashed; 3],
        "the blink's off phase"
    );
    assert_eq!(style(CursorLook::Unfocused), [dashed; 3], "a hollow cursor");
}

#[test]
fn cursor_bar_becomes_beam() {
    let f = frame(&screen(4, 2, b"\x1b[6 q"), Viewport::Bottom, &[]);
    assert_eq!(f.cursor.map(|c| c.shape), Some(CursorShape::Beam));
}

#[test]
fn the_frame_background_is_the_theme_s() {
    let f = frame(&screen(4, 2, b"\x1b[41mx"), Viewport::Bottom, &[]);
    assert_eq!(f.background, theme().background);
}

#[test]
fn osc_11_colours_frame_background() {
    let f = frame(
        &screen(4, 2, b"\x1b]11;#102030\x07x"),
        Viewport::Bottom,
        &[],
    );
    let set = rgba(0x10, 0x20, 0x30, 255);
    assert_eq!(f.background, set);
    assert_eq!(
        cell(&f, 0, 0).bg,
        set,
        "a default background is the set one"
    );
}

#[test]
fn osc_4_colours_indexed_cells() {
    let f = frame(
        &screen(
            4,
            2,
            b"\x1b]4;1;rgb:ff/80/00;200;#010203\x07\x1b[31ma\x1b[38;5;200mb",
        ),
        Viewport::Bottom,
        &[],
    );
    assert_eq!(cell(&f, 0, 0).fg, rgba(0xff, 0x80, 0x00, 255));
    assert_eq!(cell(&f, 0, 1).fg, rgba(0x01, 0x02, 0x03, 255));
}

#[test]
fn osc_12_colours_cursor() {
    let f = frame(
        &screen(4, 2, b"ab\x1b[D\x1b]12;#405060\x07"),
        Viewport::Bottom,
        &[],
    );
    let set = rgba(0x40, 0x50, 0x60, 255);
    assert_eq!(f.cursor.map(|cursor| cursor.color), Some(set));
    assert_eq!(cell(&f, 0, 1).bg, set, "the cell under a block cursor too");
}

#[test]
fn a_redraw_of_the_same_screen_builds_an_equal_frame() {
    // A beam cursor leaves its cell's colours, so moving it changes no row.
    let mut em = screen(4, 2, b"\x1b[5 qhi");
    let first = frame(&em, Viewport::Bottom, &[]);
    feed(&mut em, b"\x1b[H\x1b[2Jhi");
    let again = frame(&em, Viewport::Bottom, &[]);
    assert_eq!(again, first);
    feed(&mut em, b"\x1b[2;1Hx");
    let changed = frame(&em, Viewport::Bottom, &[]);
    assert_ne!(changed, again);
    assert_eq!(changed.rows[0], again.rows[0]);
    assert_ne!(changed.rows[1], again.rows[1]);
}

#[test]
fn a_wrapped_history_line_draws_one_row_per_sub() {
    // `abcdef` wraps at 4 and leaves the screen whole: one line, two rows.
    let em = screen(4, 2, b"abcdef\r\nx\r\ny");
    let f = frame(&em, at(0, 0.0), &[selection((0, 2), (0, 5))]);
    let ids: Vec<(u64, u32)> = f
        .rows
        .iter()
        .map(|row| (row.id.line.0, row.id.sub))
        .collect();
    assert_eq!(ids, [(0, 0), (0, 1)]);
    assert_eq!(texts(&f), [CellText::Char('a'), CellText::Char('e')]);
    // Cells 2..5 of the line: `cd` on its first row, `e` on its second.
    let spans: Vec<(u16, u16, u16)> = f
        .highlights
        .iter()
        .map(|span| (span.row, span.start_col, span.end_col))
        .collect();
    assert_eq!(spans, [(0, 2, 4), (1, 0, 1)]);
    // A row of the line is a viewport's top.
    let second = Viewport::At {
        top: RowId {
            line: LineNo(0),
            sub: 1,
        },
        offset_px: 0.0,
    };
    assert_eq!(
        texts(&frame(&em, second, &[])),
        [CellText::Char('e'), CellText::Char('x')]
    );
}

#[test]
fn a_kimi_cycle_leaves_the_frame_equal() {
    // A program that redraws its whole output: clear, home, ED3, print it
    // all again. The frame's close matches the reprint to the history it
    // set aside, so every row keeps its id.
    let output: Vec<u8> = (0..12)
        .flat_map(|n| format!("line {n}\r\n").into_bytes())
        .collect();
    let mut em = emulator(8, 4, 100);
    feed(&mut em, &output);
    em.close_frame();
    let views = [at(2, 0.0), Viewport::Bottom];
    let before: Vec<Frame> = views.iter().map(|&view| frame(&em, view, &[])).collect();
    for _ in 0..3 {
        feed(&mut em, b"\x1b[2J\x1b[H\x1b[3J");
        feed(&mut em, &output);
        em.close_frame();
    }
    let after: Vec<Frame> = views.iter().map(|&view| frame(&em, view, &[])).collect();
    assert_eq!(after, before);
}

/// 4 × 2 with lines 0 to `n − 1` written, each its own number: the last two
/// on the screen, the rest in a history that keeps them all.
fn numbered(n: u64) -> VtEmulator {
    let mut em = emulator(4, 2, 1000);
    let lines: Vec<String> = (0..n).map(|line| line.to_string()).collect();
    feed(&mut em, lines.join("\r\n").as_bytes());
    em
}

const ROW_PX: f64 = 10.0;

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

/// A glide starting at 100 ms at `v0` px a second.
fn segment(v0: f64) -> Segment {
    Segment {
        o0: 0.0,
        v0,
        t0: ms(100),
    }
}

/// A glide at `v0` from line `top`, `offset_px` down it, over rows of
/// [`ROW_PX`].
fn gliding(top: u64, offset_px: f32, v0: f64) -> Viewport {
    Viewport::Glide {
        top: RowId {
            line: LineNo(top),
            sub: 0,
        },
        offset_px,
        segment: segment(v0),
        stop: stop(v0),
        row_px: ROW_PX,
    }
}

/// Where the glide of `segment(v0)` stops.
fn stop(v0: f64) -> Duration {
    ms(100) + stops_after(v0)
}

#[test]
fn a_view_shows_as_many_rows_as_it_is_tall() {
    let em = numbered(10);
    // Taller than the screen: the history above it; the cursor on the
    // screen's last row is the view's last.
    let taller = tall(&em, Viewport::Bottom, 5, &[]);
    assert_eq!(lines(&taller), [5, 6, 7, 8, 9]);
    assert_eq!(taller.cursor.map(|cursor| cursor.row), Some(4));
    // Shorter: the screen cut at its top.
    assert_eq!(lines(&tall(&em, Viewport::Bottom, 1, &[])), [9]);
    // From a top, as many rows; a top too near the newest rows shows them.
    assert_eq!(lines(&tall(&em, at(2, 0.0), 3, &[])), [2, 3, 4]);
    assert_eq!(lines(&tall(&em, at(2, 5.0), 3, &[])), [2, 3, 4, 5]);
    assert_eq!(lines(&tall(&em, at(9, 0.0), 3, &[])), [7, 8, 9]);
    // Taller than everything held: all of it.
    assert_eq!(
        lines(&tall(&em, Viewport::Bottom, 40, &[])),
        (0..10).collect::<Vec<_>>()
    );
    // A view of no rows shows one.
    assert_eq!(lines(&tall(&em, Viewport::Bottom, 0, &[])), [9]);
}

#[test]
fn a_gliding_frame_holds_every_row_its_glide_passes_over() {
    let em = numbered(200);
    // From 2000 px/s the glide goes ≈ 491.7 px: 50 rows down from line 10,
    // and the view's two below them.
    let down = tall(&em, gliding(10, 0.0, 2000.0), 2, &[]);
    assert_eq!(lines(&down), (10..62).collect::<Vec<_>>());
    let glide = down.glide.expect("a gliding Frame");
    assert_eq!(glide.segment.o0, 0.0, "the view stands at the Frame's top");
    assert_eq!((glide.rows, glide.row_px), (2, ROW_PX));
    assert_eq!(down.offset_px, 0.0);
    // Up from line 100, 3 px down it: from line 51, ≈ 491.7 px above, the
    // view's place counted from there, to the row below the view's last.
    let up = tall(&em, gliding(100, 3.0, -2000.0), 2, &[]);
    assert_eq!(lines(&up), (51..103).collect::<Vec<_>>());
    assert_eq!(up.glide.map(|glide| glide.segment.o0), Some(493.0));
    // Clamped to the rows held, both ways.
    let top = tall(&em, gliding(10, 0.0, -2000.0), 2, &[]);
    assert_eq!(lines(&top), (0..12).collect::<Vec<_>>());
    assert_eq!(top.glide.map(|glide| glide.segment.o0), Some(100.0));
    let bottom = tall(&em, gliding(190, 0.0, 2000.0), 2, &[]);
    assert_eq!(lines(&bottom), (190..200).collect::<Vec<_>>());
    // No row height: no glide, the place it stands at.
    let flat = Viewport::Glide {
        top: RowId {
            line: LineNo(10),
            sub: 0,
        },
        offset_px: 0.0,
        segment: segment(2000.0),
        stop: stop(2000.0),
        row_px: 0.0,
    };
    assert_eq!(tall(&em, flat, 2, &[]), tall(&em, at(10, 0.0), 2, &[]));
}

#[test]
fn a_glide_cut_where_it_starts_is_the_frame_of_its_place() {
    let em = numbered(200);
    for v0 in [2000.0, -2000.0] {
        let gliding = tall(&em, gliding(100, 4.0, v0), 2, &[]);
        assert_eq!(
            glide_at(&gliding, ms(100)),
            tall(&em, at(100, 4.0), 2, &[]),
            "v0 {v0}"
        );
        assert_eq!(glide_at(&gliding, ms(0)), glide_at(&gliding, ms(100)));
    }
    let still = tall(&em, at(100, 4.0), 2, &[]);
    assert_eq!(
        glide_at(&still, ms(500)),
        still,
        "a Frame that does not glide"
    );
}

#[test]
fn a_glide_cut_follows_the_glide_to_its_stop_and_stays() {
    let em = numbered(200);
    let down = tall(&em, gliding(10, 0.0, 2000.0), 2, &[]);
    // 491.7 px down when it stops: line 59, 1.7 px into it.
    let end = glide_at(&down, stop(2000.0));
    assert_eq!(lines(&end), [59, 60, 61]);
    assert!((end.offset_px - 1.7).abs() < 0.05, "{}", end.offset_px);
    assert_eq!(glide_at(&down, stop(2000.0) + ms(10_000)), end);
    assert!(end.glide.is_none(), "a cut glides no more");
    // On the way: farther with time.
    let early = glide_at(&down, ms(150));
    let later = glide_at(&down, ms(300));
    assert!(early.rows[0].id < later.rows[0].id && later.rows[0].id < end.rows[0].id);
}

#[test]
fn a_glide_cut_is_clamped_at_both_ends() {
    let em = numbered(200);
    let top = tall(&em, gliding(10, 0.0, -2000.0), 2, &[]);
    let cut = glide_at(&top, stop(-2000.0));
    assert_eq!((lines(&cut), cut.offset_px), (vec![0, 1], 0.0));
    let bottom = tall(&em, gliding(190, 0.0, 2000.0), 2, &[]);
    let cut = glide_at(&bottom, stop(2000.0));
    assert_eq!((lines(&cut), cut.offset_px), (vec![198, 199], 0.0));
    assert_eq!(cut, tall(&em, Viewport::Bottom, 2, &[]));
}

#[test]
fn a_glide_cut_moves_the_cursor_and_the_highlights_along() {
    let em = numbered(30);
    let marked = [selection((28, 0), (28, 1))];
    let gliding = tall(&em, gliding(20, 0.0, 2000.0), 2, &marked);
    assert_eq!(lines(&gliding), (20..30).collect::<Vec<_>>());
    assert_eq!(gliding.cursor.map(|cursor| cursor.row), Some(9));
    assert_eq!(gliding.highlights.len(), 1);

    let start = glide_at(&gliding, ms(100));
    assert_eq!(lines(&start), [20, 21]);
    assert_eq!(start.cursor, None, "the cursor's row is cut off");
    assert!(start.highlights.is_empty(), "so is the highlight's");

    let end = glide_at(&gliding, stop(2000.0));
    assert_eq!(end, tall(&em, Viewport::Bottom, 2, &marked));
    assert_eq!(end.cursor.map(|cursor| cursor.row), Some(1));
    assert_eq!(
        end.highlights
            .iter()
            .map(|span| span.row)
            .collect::<Vec<_>>(),
        [0]
    );
}

#[test]
fn a_glide_stands_still_from_the_stop_it_is_given() {
    let em = numbered(200);
    // A view at 2×: its glide in points stops when 1000 points a second
    // have decayed to the floor, before its 2000 px a second would.
    let sooner = ms(100) + stops_after(1000.0);
    assert!(sooner < stop(2000.0));
    let viewport = Viewport::Glide {
        top: RowId {
            line: LineNo(10),
            sub: 0,
        },
        offset_px: 0.0,
        segment: segment(2000.0),
        stop: sooner,
        row_px: ROW_PX,
    };
    let frame = tall(&em, viewport, 2, &[]);
    let glide = frame.glide.expect("a gliding Frame");
    assert!(glide.moving(sooner - ms(1)));
    assert!(!glide.moving(sooner), "its stop is the one given");
    assert_eq!(
        glide_at(&frame, stop(2000.0)),
        glide_at(&frame, sooner),
        "and it goes no farther after it"
    );
}

#[test]
fn a_glide_moves_until_its_speed_has_decayed_to_a_stop() {
    let glide = |v0| FrameGlide {
        segment: segment(v0),
        stop: stop(v0),
        rows: 2,
        row_px: ROW_PX,
        extent: ScrollExtent { above: 0, held: 10 },
    };
    let fast = glide(2000.0);
    assert!(fast.moving(ms(0)) && fast.moving(ms(100)));
    assert!(fast.moving(stop(2000.0) - ms(1)));
    assert!(!fast.moving(stop(2000.0)));
    assert!(!glide(0.5).moving(ms(100)), "too slow to move at all");
}

// ---- a view of another width ----

/// Every row's text, wide tails skipped, trailing blanks cut.
fn row_texts(frame: &Frame) -> Vec<String> {
    frame
        .rows
        .iter()
        .map(|row| {
            let text: String = row
                .cells
                .iter()
                .filter(|cell| cell.width != CellWidth::WideTail)
                .map(|cell| match &cell.text {
                    CellText::Blank => " ".to_string(),
                    CellText::Char(c) => c.to_string(),
                    CellText::Cluster(cluster) => cluster.to_string(),
                })
                .collect();
            text.trim_end().to_string()
        })
        .collect()
}

#[test]
fn a_view_at_another_width_is_built_of_its_own_rows() {
    // `abcdef` wraps at 4 and leaves the screen whole; the screen holds
    // `wxyz` and `q`.
    let mut em = screen(4, 2, b"abcdef\r\nwxyz\r\nq");
    let narrow = build(em.view_at(3), at(0, 0.0), 4, &theme(), &focused(&[])).frame;
    assert!(narrow.rows.iter().all(|row| row.cells.len() == 3));
    let ids: Vec<(u64, u32)> = narrow
        .rows
        .iter()
        .map(|row| (row.id.line.0, row.id.sub))
        .collect();
    assert_eq!(ids, [(0, 0), (0, 1), (1, 0), (2, 0)]);
    assert_eq!(
        row_texts(&narrow),
        ["abc", "def", "wxy", "q"],
        "the line laid out at 3, the screen cut"
    );
    let wide = build(em.view_at(6), Viewport::Bottom, 3, &theme(), &focused(&[])).frame;
    assert!(wide.rows.iter().all(|row| row.cells.len() == 6));
    assert_eq!(row_texts(&wide), ["abcdef", "wxyz", "q"]);
}

#[test]
fn the_cursor_past_a_narrower_view_s_cut_is_not_drawn_and_a_pending_wrap_stays_on_the_screen_s_last_column(
) {
    let cursor_at = |em: &mut VtEmulator, width: usize| {
        let rows = em.view().visible_rows();
        build(
            em.view_at(width),
            Viewport::Bottom,
            rows,
            &theme(),
            &focused(&[]),
        )
        .frame
        .cursor
        .map(|cursor| (cursor.col, cursor.columns))
    };
    // The wrap pending after `abcd`: on the screen's last column, in a wider
    // view too.
    let mut em = screen(4, 2, b"abcd");
    assert_eq!(cursor_at(&mut em, 6), Some((3, 1)));
    assert_eq!(cursor_at(&mut em, 3), None, "past the cut");
    // On column 2: drawn in a view of 3 columns, not in one of 2.
    let mut em = screen(4, 2, b"ab");
    assert_eq!(cursor_at(&mut em, 3), Some((2, 1)));
    assert_eq!(cursor_at(&mut em, 2), None);
    // On a wide character the cut leaves whole, and on one it splits.
    let mut em = screen(4, 2, "日\x1b[2D".as_bytes());
    assert_eq!(cursor_at(&mut em, 2), Some((0, 2)));
    assert_eq!(cursor_at(&mut em, 1), Some((0, 1)), "its head blanked");
}

/// The Frame and the caret of a view as tall as the screen, `cursor` its
/// look and `preedit` composed in it.
fn overlaid(em: &VtEmulator, cursor: CursorLook, preedit: Option<&str>) -> Built {
    let overlay = Overlay {
        found: None,
        highlights: &[],
        cursor,
        preedit,
        bar: Bar::default(),
    };
    build(
        em.view(),
        Viewport::Bottom,
        em.view().visible_rows(),
        &theme(),
        &overlay,
    )
}

fn caret(row: u16, col: u16) -> Option<Caret> {
    Some(Caret { row, col })
}

#[test]
fn a_view_without_the_focus_draws_any_cursor_hollow_over_its_cell() {
    let t = theme();
    for decscusr in [2, 4, 6] {
        let bytes = format!("ab\x1b[D\x1b[{decscusr} q");
        let em = screen(4, 2, bytes.as_bytes());
        let f = overlaid(&em, CursorLook::Unfocused, None).frame;
        assert_eq!(
            f.cursor.map(|c| (c.col, c.shape)),
            Some((1, CursorShape::Hollow)),
            "DECSCUSR {decscusr}"
        );
        assert_eq!(
            (cell(&f, 0, 1).fg, cell(&f, 0, 1).bg),
            (t.foreground, t.background),
            "its cell keeps its colours"
        );
    }
    let hidden = screen(4, 2, b"ab\x1b[?25l");
    assert_eq!(
        overlaid(&hidden, CursorLook::Unfocused, None).frame.cursor,
        None
    );
}

#[test]
fn the_blinks_hidden_phase_draws_no_cursor_and_the_caret_stays() {
    let t = theme();
    let em = screen(4, 2, b"ab\x1b[D");
    let built = overlaid(&em, CursorLook::Focused { on: false }, None);
    assert_eq!(built.frame.cursor, None);
    assert_eq!(cell(&built.frame, 0, 1).bg, t.background, "no block either");
    assert_eq!(built.caret, caret(0, 1));
}

#[test]
fn the_caret_is_the_cursor_s_cell_hidden_or_not_and_none_off_the_view() {
    let shown = screen(4, 2, b"ab");
    assert_eq!(
        overlaid(&shown, CursorLook::Unfocused, None).caret,
        caret(0, 2)
    );
    // The program hides its cursor: none is drawn, and the text input
    // stands at its cell all the same, as xterm moves its textarea.
    let hidden = screen(4, 2, b"ab\x1b[?25l");
    let built = overlaid(&hidden, CursorLook::Focused { on: true }, None);
    assert_eq!(built.caret, caret(0, 2), "the program hides it");
    assert_eq!(built.frame.cursor, None, "and it is not drawn");
    let built = overlaid(&hidden, CursorLook::Focused { on: true }, Some("x"));
    assert_eq!(
        cell(&built.frame, 0, 2).text,
        CellText::Char('x'),
        "what is composed is laid at it"
    );
    assert_eq!(built.caret, caret(0, 3), "and the caret after it");
    assert_eq!(built.frame.cursor, None);
    let pending = screen(4, 2, b"abcd");
    assert_eq!(
        overlaid(&pending, CursorLook::Unfocused, None).caret,
        caret(0, 3)
    );
    let off = history();
    let overlay = Overlay {
        found: None,
        highlights: &[],
        cursor: CursorLook::Unfocused,
        preedit: Some("x"),
        bar: Bar::default(),
    };
    let built = build(off.view(), at(0, 0.0), 2, &theme(), &overlay);
    assert_eq!(built.caret, None, "its line is not shown");
    assert_eq!(
        texts(&built.frame),
        [CellText::Char('1'), CellText::Char('2')]
    );
}

#[test]
fn composed_text_is_laid_from_the_cursor_underlined_and_the_cursor_after_it() {
    let t = theme();
    let em = screen(6, 2, b"ab\x1b[4mz\x1b[0m\x1b[D");
    let built = overlaid(&em, CursorLook::Focused { on: true }, Some("に1"));
    let f = &built.frame;
    let composed = |cell: &FrameCell| {
        assert_eq!((cell.fg, cell.bg), (t.foreground, f.background));
        assert_eq!(
            cell.style.underline,
            Some(Underline {
                style: UnderlineStyle::Single,
                color: t.foreground
            })
        );
    };
    assert_eq!(
        (&cell(f, 0, 2).text, cell(f, 0, 2).width),
        (&CellText::Char('に'), CellWidth::Wide),
        "over what the screen holds"
    );
    assert_eq!(cell(f, 0, 3).width, CellWidth::WideTail);
    assert_eq!(cell(f, 0, 4).text, CellText::Char('1'));
    for col in 2..5 {
        composed(cell(f, 0, col));
    }
    assert_eq!(
        cell(f, 0, 1).text,
        CellText::Char('b'),
        "before it: untouched"
    );
    assert_eq!(
        f.cursor.map(|c| (c.row, c.col, c.shape)),
        Some((0, 5, CursorShape::Block))
    );
    assert_eq!(cell(f, 0, 5).bg, t.cursor, "the block after it");
    assert_eq!(built.caret, caret(0, 5));
    let none = overlaid(&em, CursorLook::Focused { on: true }, Some(""));
    assert_eq!(none, overlaid(&em, CursorLook::Focused { on: true }, None));
}

#[test]
fn composed_text_wraps_where_a_cluster_does_not_fit_and_is_cut_past_the_last_row() {
    // From column 2 of 4: `xy`, then `zw` on the next row.
    let em = screen(4, 2, b"ab");
    let built = overlaid(&em, CursorLook::Unfocused, Some("xyzw"));
    let row = |f: &Frame, row: usize| -> Vec<CellText> {
        f.rows[row].cells.iter().map(|c| c.text.clone()).collect()
    };
    let char = CellText::Char;
    assert_eq!(
        row(&built.frame, 0),
        [char('a'), char('b'), char('x'), char('y')]
    );
    assert_eq!(row(&built.frame, 1)[..2], [char('z'), char('w')]);
    assert_eq!(built.caret, caret(1, 2));
    // A wide cluster with one column left goes whole to the next row.
    let em = screen(4, 2, b"abc");
    let built = overlaid(&em, CursorLook::Unfocused, Some("日"));
    assert_eq!(cell(&built.frame, 0, 3).text, CellText::Blank);
    assert_eq!(cell(&built.frame, 1, 0).text, char('日'));
    assert_eq!(built.caret, caret(1, 2));
    // On the last row: what does not fit is cut, the cursor on its last
    // column.
    let em = screen(4, 2, b"\r\nab");
    let built = overlaid(&em, CursorLook::Unfocused, Some("xyzw"));
    assert_eq!(
        row(&built.frame, 1),
        [char('a'), char('b'), char('x'), char('y')]
    );
    assert_eq!(built.caret, caret(1, 3));
}

fn highlight(kind: HighlightKind, shape: Shape, start: (u64, u32), end: (u64, u32)) -> Highlight {
    Highlight {
        shape,
        kind,
        ..selection(start, end)
    }
}

fn spans_of(f: &Frame) -> Vec<(u16, u16, u16)> {
    f.highlights
        .iter()
        .map(|span| (span.row, span.start_col, span.end_col))
        .collect()
}

#[test]
fn a_rectangle_spans_the_same_columns_on_every_row_between_its_points() {
    // Four lines on a 4 × 4 screen.
    let em = screen(4, 4, b"abcd\r\nefgh\r\nijkl\r\nmnop");
    let rect = |start, end| [highlight(HighlightKind::Selection, Shape::Rect, start, end)];
    let f = frame(&em, Viewport::Bottom, &rect((0, 3), (2, 1)));
    assert_eq!(spans_of(&f), [(0, 1, 3), (1, 1, 3), (2, 1, 3)]);
    // Its corners in either order, the same rectangle.
    let f = frame(&em, Viewport::Bottom, &rect((2, 1), (0, 3)));
    assert_eq!(spans_of(&f), [(0, 1, 3), (1, 1, 3), (2, 1, 3)]);
    // Equal columns: nothing.
    let f = frame(&em, Viewport::Bottom, &rect((0, 2), (3, 2)));
    assert_eq!(spans_of(&f), []);
}

#[test]
fn a_rectangle_is_read_at_the_view_s_width() {
    // `abcdef` wraps at 4: its cell 5 stands on its second row, column 1.
    let em = screen(4, 3, b"abcdef\r\nxyz");
    let rect = [highlight(
        HighlightKind::Selection,
        Shape::Rect,
        (0, 0),
        (0, 5),
    )];
    let f = frame(&em, Viewport::Bottom, &rect);
    assert_eq!(spans_of(&f), [(0, 0, 1), (1, 0, 1)]);
    let at = |point: (u64, u32)| {
        locate(
            &em.view(),
            TextPoint {
                line: LineNo(point.0),
                col: point.1,
            },
        )
    };
    assert_eq!(at((0, 5)), Some(Located { row: 1, col: 1 }));
    assert_eq!(at((1, 2)), Some(Located { row: 2, col: 2 }));
    assert_eq!(at((7, 0)), None, "a line not held");
}

#[test]
fn a_rectangle_is_drawn_on_the_rows_that_show_its_lines_below_a_history() {
    // Lines 0 to 29 held, 2 rows shown.
    let em = numbered(30);
    let rect = |top: u64, bottom: u64| {
        [highlight(
            HighlightKind::Selection,
            Shape::Rect,
            (top, 0),
            (bottom, 2),
        )]
    };
    let f = frame(&em, Viewport::Bottom, &rect(28, 29));
    assert_eq!(spans_of(&f), [(0, 0, 2), (1, 0, 2)]);
    let f = frame(&em, at(14, 0.0), &rect(14, 15));
    assert_eq!(spans_of(&f), [(0, 0, 2), (1, 0, 2)]);
    // Lines the view does not show: nothing, whatever rows they are held at.
    let f = frame(&em, Viewport::Bottom, &rect(0, 1));
    assert_eq!(spans_of(&f), []);
}

#[test]
fn each_kind_has_its_colour_and_look() {
    let em = history();
    let theme = theme();
    let kinds = [
        (HighlightKind::Found, theme.found, SpanLook::Tint),
        (
            HighlightKind::FoundCurrent,
            theme.found_current,
            SpanLook::Tint,
        ),
        (HighlightKind::Selection, theme.selection, SpanLook::Tint),
        (HighlightKind::Link, theme.foreground, SpanLook::Underline),
    ];
    for (kind, color, look) in kinds {
        let f = frame(
            &em,
            at(1, 0.0),
            &[highlight(kind, Shape::Linear, (1, 0), (1, 2))],
        );
        assert_eq!(
            f.highlights,
            [FrameSpan {
                row: 0,
                start_col: 0,
                end_col: 2,
                color,
                look,
            }],
            "{kind:?}"
        );
    }
}

/// The Frame of a view `rows` tall standing at `viewport` with `bar`.
fn barred(em: &VtEmulator, viewport: Viewport, rows: usize, bar: Bar) -> Frame {
    let overlay = Overlay {
        bar,
        ..focused(&[])
    };
    build(em.view(), viewport, rows, &theme(), &overlay).frame
}

const BAR: Bar = Bar {
    track_px: 30,
    shown: true,
    least: 0.0,
};

#[test]
fn the_thumb_stands_where_the_view_does_down_the_rows_held() {
    // 30 rows held, a view of 2: the thumb is 2/30 of the grid.
    let em = numbered(30);
    let height = 2.0 / 30.0;
    let thumb = |viewport| barred(&em, viewport, 2, BAR).bar.thumb.expect("a thumb");
    let bottom = thumb(Viewport::Bottom);
    assert_eq!((bottom.top, bottom.height), (1.0 - height, height));
    assert!(bottom.shown);
    assert_eq!(bottom.color, theme().scrollbar);
    assert_eq!(thumb(at(0, 0.0)).top, 0.0);
    let half = thumb(at(14, 0.0)).top;
    assert!((half - 0.5 * (1.0 - height)).abs() < 1e-6, "{half}");
    // The track is carried as it is given.
    assert_eq!(barred(&em, Viewport::Bottom, 2, BAR).bar.track_px, 30);
    // Never shorter than its least.
    let least = barred(&em, at(0, 0.0), 2, Bar { least: 0.25, ..BAR });
    assert_eq!(least.bar.thumb.map(|thumb| thumb.height), Some(0.25));
    // Hidden, it is still where it stands.
    let hidden = barred(
        &em,
        Viewport::Bottom,
        2,
        Bar {
            shown: false,
            ..BAR
        },
    );
    assert_eq!(hidden.bar.thumb.map(|thumb| thumb.shown), Some(false));
}

#[test]
fn there_is_no_thumb_while_nothing_is_held_above_the_view() {
    // Two rows on a two-row screen, and a view as tall as all that is held.
    let em = screen(4, 2, b"a\r\nb");
    let f = barred(&em, Viewport::Bottom, 2, BAR);
    assert_eq!(
        f.bar,
        FrameBar {
            track_px: 30,
            thumb: None
        }
    );
    let em = numbered(5);
    assert_eq!(barred(&em, Viewport::Bottom, 5, BAR).bar.thumb, None);
    assert!(barred(&em, Viewport::Bottom, 4, BAR).bar.thumb.is_some());
}

#[test]
fn a_glide_cut_moves_the_thumb_with_the_rows() {
    let em = numbered(200);
    let gliding = barred(&em, gliding(20, 0.0, 2000.0), 2, BAR);
    let start = glide_at(&gliding, ms(100));
    assert_eq!(start.bar, barred(&em, at(20, 0.0), 2, BAR).bar);
    let end = glide_at(&gliding, stop(2000.0));
    let stood = end.rows[0].id.line.0;
    let thumb = end.bar.thumb.expect("a thumb").top;
    let want = barred(&em, at(stood, 0.0), 2, BAR)
        .bar
        .thumb
        .expect("a thumb")
        .top;
    assert!((thumb - want).abs() < 1e-4, "{thumb} against {want}");
}
