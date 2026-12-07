//! The builder's rules, each on a screen keepdeck-vt drew from real bytes.

use keepdeck_vt::{LineNo, RowId, Setup, VtEmulator};

use super::*;
use crate::domain::theme::{Rgba, TerminalTheme};

fn rgba(r: u8, g: u8, b: u8, a: u8) -> Rgba {
    Rgba { r, g, b, a }
}

fn theme() -> TerminalTheme {
    TerminalTheme {
        foreground: rgba(212, 212, 216, 255),
        background: rgba(18, 18, 20, 255),
        cursor: rgba(236, 236, 239, 255),
        cursor_text: rgba(1, 2, 3, 255),
        selection: rgba(114, 165, 243, 82),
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

fn frame(em: &VtEmulator, viewport: Viewport, highlights: &[Highlight]) -> Frame {
    build(em.view(), viewport, &theme(), highlights)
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
    let f = frame(&screen(10, 1, b"\x1b[8;4;9;41mA"), Viewport::Bottom, &[]);
    let a = cell(&f, 0, 0);
    assert_eq!(a.text, CellText::Blank);
    assert_eq!(a.bg, theme().ansi[1]);
    assert_eq!(a.style.underline, None);
    assert!(!a.style.strike);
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
    assert_eq!(
        (cell(&f, 0, 1).fg, cell(&f, 0, 1).bg),
        (t.cursor_text, t.cursor)
    );
    assert_eq!(
        (cell(&f, 0, 0).fg, cell(&f, 0, 0).bg),
        (t.foreground, t.background)
    );
}

#[test]
fn an_underline_under_a_block_cursor_takes_the_cursor_s_text_colour() {
    let f = frame(&screen(4, 2, b"\x1b[4mab\x1b[D"), Viewport::Bottom, &[]);
    let t = theme();
    assert_eq!(
        cell(&f, 0, 1).style.underline.map(|u| u.color),
        Some(t.cursor_text)
    );
    assert_eq!(
        cell(&f, 0, 0).style.underline.map(|u| u.color),
        Some(t.foreground)
    );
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
            window(&em.view(), viewport),
            (f.rows[0].id, f.rows.len()),
            "{viewport:?}"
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
                color
            },
            FrameSpan {
                row: 1,
                start_col: 0,
                end_col: 4,
                color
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
            color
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
        b"\x1b[?25l\x1b[4;58;2;1;2;3mA\x1b[58;5;2mB\x1b[1;58;5;2mC\x1b[22;59mD\x1b[2;58;5;2mE",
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
    assert_eq!(
        colour(4),
        Some(Rgba {
            a: 128,
            ..t.ansi[2]
        }),
        "faint halves it"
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
