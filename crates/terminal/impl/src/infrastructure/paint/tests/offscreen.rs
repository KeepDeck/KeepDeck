//! The painter on the GPU: Frames written by hand — the painter's contract —
//! drawn into a texture and read back. SF Mono 13 on a 16 px line at 2×: cells
//! of 16 × 32 px; the target is 10 columns × 4 rows.

use std::sync::Arc;

use super::{empty_atlas, fill_atlas, painter, Target, TEXT};
use crate::domain::frame::{
    CellStyle, CellText, CellWidth, CursorShape, Frame, FrameBar, FrameCell, FrameCursor, FrameRow,
    FrameSpan, RowPrint, SpanLook, Thumb, Underline, UnderlineStyle,
};
use crate::domain::metrics::{CellMetrics, TextSize};
use crate::domain::theme::Rgba;
use crate::infrastructure::paint::atlas::tests::{filler, whole_layer};
use crate::infrastructure::paint::{Face, PaintError, Painter, PixelSize};
use keepdeck_vt::{LineNo, RowId};

const SCALE: f32 = 2.0;
const COLS: usize = 10;
const ROWS: usize = 4;
const CELL_W: u32 = 16;
const CELL_H: u32 = 32;
const SIZE: PixelSize = PixelSize {
    width: COLS as u32 * CELL_W,
    height: ROWS as u32 * CELL_H,
};

const FOREGROUND: Rgba = rgb(212, 212, 216);
const BACKGROUND: Rgba = rgb(18, 18, 20);
const CURSOR: Rgba = rgb(236, 236, 239);
const SELECTION: Rgba = Rgba {
    r: 114,
    g: 165,
    b: 243,
    a: 82,
};
const ANSI_1: Rgba = rgb(10, 11, 12);

const fn rgb(r: u8, g: u8, b: u8) -> Rgba {
    Rgba { r, g, b, a: 255 }
}

fn blank() -> FrameCell {
    FrameCell {
        text: CellText::Blank,
        width: CellWidth::Single,
        fg: FOREGROUND,
        bg: BACKGROUND,
        style: CellStyle::default(),
    }
}

fn text(ch: char, fg: Rgba) -> FrameCell {
    FrameCell {
        text: CellText::Char(ch),
        fg,
        ..blank()
    }
}

/// A blank Frame of the target's rows and columns in the theme's background.
fn frame() -> Frame {
    Frame {
        rows: (0..ROWS)
            .map(|row| FrameRow {
                id: RowId {
                    line: LineNo(row as u64),
                    sub: 0,
                },
                start: 0,
                end: None,
                continues: false,
                print: RowPrint::default(),
                own_widths: None,
                cells: vec![blank(); COLS],
            })
            .collect(),
        offset_px: 0.0,
        cursor: None,
        highlights: Vec::new(),
        background: BACKGROUND,
        glide: None,
        bar: FrameBar::default(),
        link: None,
    }
}

/// What a target of `size` shows after a Frame is drawn into it, rows top to
/// bottom.
struct Pixels {
    size: PixelSize,
    pixels: Vec<Rgba>,
}

impl Pixels {
    fn at(&self, x: u32, y: u32) -> Rgba {
        self.pixels[(y * self.size.width + x) as usize]
    }

    /// The pixel `x, y` of cell `row, col`, from its top left.
    fn in_cell(&self, row: u32, col: u32, x: u32, y: u32) -> Rgba {
        self.at(col * CELL_W + x, row * CELL_H + y)
    }

    /// Every pixel of cell `row, col`, with its place in the cell.
    fn cell(&self, row: u32, col: u32) -> impl Iterator<Item = (u32, u32, Rgba)> + '_ {
        (0..CELL_H)
            .flat_map(move |y| (0..CELL_W).map(move |x| (x, y, self.in_cell(row, col, x, y))))
    }

    /// Whether every pixel of cell `row, col` is `color`.
    fn cell_is(&self, row: u32, col: u32, color: Rgba) -> bool {
        self.cell(row, col).all(|(_, _, pixel)| pixel == color)
    }
}

/// `frame` drawn at 2× in SF Mono 13.
fn draw(frame: &Frame) -> Pixels {
    draw_at(frame, SCALE, TEXT)
}

/// `frame` drawn by a pane of `text` at `scale` into a target of the size the
/// pane asks for.
fn draw_at(frame: &Frame, scale: f32, text: TextSize) -> Pixels {
    let mut painter = painter();
    let mut pane = painter.pane(scale, text);
    let size = pane.size_for(frame);
    let target = Target::new(&painter, size);
    painter.draw(&mut pane, &target.view, &Arc::new(frame.clone()));
    assert!(pane.shows().is_some(), "drawn whole");
    Pixels {
        size,
        pixels: target.read(&painter),
    }
}

/// `over` with alpha `a` blended onto `under`, as the GPU blends in gamma
/// space.
fn blend(over: Rgba, under: Rgba) -> [f32; 3] {
    let a = f32::from(over.a) / 255.0;
    let mix = |o: u8, u: u8| f32::from(o) * a + f32::from(u) * (1.0 - a);
    [
        mix(over.r, under.r),
        mix(over.g, under.g),
        mix(over.b, under.b),
    ]
}

fn within_one(pixel: Rgba, expected: [f32; 3]) -> bool {
    [pixel.r, pixel.g, pixel.b]
        .iter()
        .zip(expected)
        .all(|(&got, want)| (f32::from(got) - want).abs() <= 1.0)
        && pixel.a == 255
}

#[test]
fn cell_metrics_come_from_sf_mono_on_a_16px_line() {
    let painter = painter();
    assert_eq!(
        painter.cell_metrics(TEXT, 2.0),
        CellMetrics {
            width: 16,
            height: 32
        }
    );
    assert_eq!(
        painter.cell_metrics(TEXT, 1.0),
        CellMetrics {
            width: 8,
            height: 16
        }
    );
    // 14 px: an advance of 8.64 px is floored, as xterm.js floors it.
    assert_eq!(
        painter.cell_metrics(
            TextSize {
                size: 14.0,
                line_height: 17.0
            },
            1.0
        ),
        CellMetrics {
            width: 8,
            height: 17
        }
    );
}

#[test]
fn a_family_no_loaded_face_has_is_refused() {
    let missing = Painter::new(
        Face {
            family: "No Such Mono".to_string(),
            files: Vec::new(),
        },
        |_| {},
    );
    assert!(matches!(missing, Err(PaintError::FontMissing)));
}

#[test]
fn a_face_with_no_advance_to_measure_a_cell_by_is_refused() {
    // Al Bayan, an Arabic face macOS ships, has no "M".
    let unmeasurable = Painter::new(
        Face {
            family: "Al Bayan".to_string(),
            files: Vec::new(),
        },
        |_| {},
    );
    assert!(matches!(unmeasurable, Err(PaintError::FontMissing)));
}

#[test]
fn a_face_file_that_does_not_load_is_refused_with_the_os_s_error() {
    // A family the system has, but a file of it that cannot be read.
    let unreadable = Painter::new(
        Face {
            family: "Menlo".to_string(),
            files: vec!["/nonexistent/Menlo-Regular.ttf".into()],
        },
        |_| {},
    );
    let Err(PaintError::FontUnreadable { file, error }) = unreadable else {
        panic!("an unreadable file is refused as such");
    };
    assert_eq!(file, std::path::Path::new("/nonexistent/Menlo-Regular.ttf"));
    assert_eq!(error.kind(), std::io::ErrorKind::NotFound);
}

#[test]
fn the_background_is_the_frame_s_exactly() {
    for background in [BACKGROUND, rgb(250, 240, 230)] {
        let mut frame = frame();
        frame.background = background;
        for cell in frame.rows.iter_mut().flat_map(|row| &mut row.cells) {
            cell.bg = background;
        }
        let pixels = draw(&frame);
        assert!(
            pixels.pixels.iter().all(|&pixel| pixel == background),
            "{background:?}"
        );
    }
}

#[test]
fn a_glyph_paints_its_cell_and_a_blank_cell_paints_nothing() {
    for fg in [FOREGROUND, rgb(239, 111, 111)] {
        let mut frame = frame();
        frame.rows[0].cells[0] = text('M', fg);
        let pixels = draw(&frame);
        let inked: Vec<Rgba> = pixels
            .cell(0, 0)
            .map(|(_, _, pixel)| pixel)
            .filter(|&pixel| pixel != BACKGROUND)
            .collect();
        assert!(inked.contains(&fg), "the glyph is in its colour: {fg:?}");
        assert!(
            inked.len() >= 20,
            "the glyph is drawn: {} pixels",
            inked.len()
        );
        assert!(pixels.cell_is(0, 1, BACKGROUND), "the blank cell is empty");
    }
}

#[test]
fn a_glyph_stands_on_the_cell_s_baseline() {
    // 25 px from the cell's top at 2×: `M` has no descender, so its lowest
    // row is the one just above the baseline.
    let mut frame = frame();
    frame.rows[1].cells[0] = text('M', FOREGROUND);
    let pixels = draw(&frame);
    let inked: Vec<u32> = pixels
        .cell(1, 0)
        .filter(|&(_, _, pixel)| pixel != BACKGROUND)
        .map(|(_, y, _)| y)
        .collect();
    assert_eq!(inked.iter().max(), Some(&24));
}

#[test]
fn a_media_symbol_is_drawn_in_the_text_colour() {
    // ⏺ is drawn as ●, a glyph of the text's colour, not an emoji bitmap.
    let ink = rgb(239, 111, 111);
    let mut frame = frame();
    frame.rows[0].cells[0] = text('\u{23FA}', ink);
    let pixels = draw(&frame);
    assert!(pixels.cell(0, 0).any(|(_, _, pixel)| pixel == ink));
}

#[test]
fn a_cell_background_fills_exactly_its_cell() {
    let mut frame = frame();
    frame.rows[1].cells[3].bg = ANSI_1;
    let pixels = draw(&frame);
    assert!(pixels.cell_is(1, 3, ANSI_1));
    assert!(pixels.cell_is(1, 2, BACKGROUND));
    assert!(pixels.cell_is(1, 4, BACKGROUND));
    assert!(pixels.cell_is(0, 3, BACKGROUND));
    assert!(pixels.cell_is(2, 3, BACKGROUND));
}

#[test]
fn the_cursor_draws_in_its_shape_and_colour() {
    let cursor = |row, col, shape| FrameCursor {
        row,
        col,
        columns: 1,
        shape,
        color: CURSOR,
    };

    // A block cursor's cell is coloured by the builder; the painter adds
    // nothing.
    let mut block = frame();
    block.cursor = Some(cursor(2, 1, CursorShape::Block));
    block.rows[2].cells[1] = FrameCell {
        fg: ANSI_1,
        bg: CURSOR,
        ..blank()
    };
    let pixels = draw(&block);
    assert!(pixels.cell_is(2, 1, CURSOR));
    assert!(pixels.cell_is(2, 2, BACKGROUND));
    // Its glyph is drawn over it in the colour the cell carries.
    block.rows[2].cells[1].text = CellText::Char('M');
    let pixels = draw(&block);
    assert!(
        pixels.cell(2, 1).any(|(_, _, pixel)| pixel == ANSI_1),
        "the text under a block cursor is drawn over it"
    );

    let mut beam = frame();
    beam.cursor = Some(cursor(2, 4, CursorShape::Beam));
    let pixels = draw(&beam);
    for (x, y, pixel) in pixels.cell(2, 4) {
        let want = if x < 2 { CURSOR } else { BACKGROUND };
        assert_eq!(pixel, want, "beam at ({x}, {y})");
    }

    let mut underline = frame();
    underline.cursor = Some(cursor(3, 1, CursorShape::Underline));
    let pixels = draw(&underline);
    for (x, y, pixel) in pixels.cell(3, 1) {
        let want = if y >= CELL_H - 2 { CURSOR } else { BACKGROUND };
        assert_eq!(pixel, want, "underline at ({x}, {y})");
    }
}

#[test]
fn an_underline_cursor_on_a_wide_character_spans_both_cells() {
    let mut frame = frame();
    frame.cursor = Some(FrameCursor {
        row: 0,
        col: 2,
        columns: 2,
        shape: CursorShape::Underline,
        color: CURSOR,
    });
    let pixels = draw(&frame);
    for col in [2, 3] {
        assert_eq!(
            pixels.in_cell(0, col, 8, CELL_H - 1),
            CURSOR,
            "column {col}"
        );
    }
    assert_eq!(pixels.in_cell(0, 4, 0, CELL_H - 1), BACKGROUND);
}

#[test]
fn a_hollow_cursor_outlines_its_cells_a_stroke_thick() {
    let mut frame = frame();
    frame.cursor = Some(FrameCursor {
        row: 1,
        col: 2,
        columns: 2,
        shape: CursorShape::Hollow,
        color: CURSOR,
    });
    let pixels = draw(&frame);
    for col in [2, 3] {
        for (x, y, pixel) in pixels.cell(1, col) {
            // A CSS px at 2×: two pixels of each edge.
            let x = x + (col - 2) * CELL_W;
            let edge = !(2..2 * CELL_W - 2).contains(&x) || !(2..CELL_H - 2).contains(&y);
            let want = if edge { CURSOR } else { BACKGROUND };
            assert_eq!(pixel, want, "column {col} at ({x}, {y})");
        }
    }
    assert!(pixels.cell_is(1, 4, BACKGROUND));
    assert!(pixels.cell_is(1, 1, BACKGROUND));
}

#[test]
fn a_selection_span_tints_its_cells_and_nothing_else() {
    let mut frame = frame();
    frame.highlights = vec![FrameSpan {
        row: 1,
        start_col: 2,
        end_col: 5,
        color: SELECTION,
        look: SpanLook::Tint,
    }];
    let pixels = draw(&frame);
    let tint = blend(SELECTION, BACKGROUND);
    for col in 2..5 {
        for (x, y, pixel) in pixels.cell(1, col) {
            assert!(within_one(pixel, tint), "({col}: {x}, {y}) is {pixel:?}");
        }
    }
    assert!(pixels.cell_is(1, 1, BACKGROUND));
    assert!(pixels.cell_is(1, 5, BACKGROUND));
    assert!(pixels.cell_is(0, 3, BACKGROUND));
    assert!(pixels.cell_is(2, 3, BACKGROUND));
}

#[test]
fn an_underline_span_draws_a_stroke_along_its_cells_bottom() {
    let mut frame = frame();
    frame.highlights = vec![FrameSpan {
        row: 1,
        start_col: 2,
        end_col: 5,
        color: FOREGROUND,
        look: SpanLook::Underline,
    }];
    let pixels = draw(&frame);
    for col in 2..5 {
        for (x, y, pixel) in pixels.cell(1, col) {
            // A CSS px at 2×: the cell's two bottom pixel rows.
            let want = if y >= CELL_H - 2 {
                FOREGROUND
            } else {
                BACKGROUND
            };
            assert_eq!(pixel, want, "({col}: {x}, {y})");
        }
    }
    assert!(pixels.cell_is(1, 1, BACKGROUND));
    assert!(pixels.cell_is(1, 5, BACKGROUND));
}

#[test]
fn spans_on_every_row_of_a_rectangle_tint_the_same_columns() {
    let mut frame = frame();
    frame.highlights = (0..3)
        .map(|row| FrameSpan {
            row,
            start_col: 1,
            end_col: 3,
            color: SELECTION,
            look: SpanLook::Tint,
        })
        .collect();
    let pixels = draw(&frame);
    let tint = blend(SELECTION, BACKGROUND);
    for row in 0..3 {
        for col in 1..3 {
            assert!(pixels.cell(row, col).all(|(_, _, p)| within_one(p, tint)));
        }
        assert!(pixels.cell_is(row, 0, BACKGROUND));
        assert!(pixels.cell_is(row, 3, BACKGROUND));
    }
    assert!(pixels.cell_is(3, 1, BACKGROUND));
}

const THUMB_COLOR: Rgba = rgb(200, 100, 50);

/// `frame` with a thumb from a quarter of the grid to three quarters,
/// shown or not, beside a track of `track_px`, drawn into a target as wide
/// as the grid and the track: what it shows, by (x, y).
fn barred(track_px: u32, shown: bool) -> impl Fn(u32, u32) -> Rgba {
    let mut frame = frame();
    frame.bar = FrameBar {
        track_px,
        thumb: Some(Thumb {
            top: 0.25,
            height: 0.5,
            shown,
            color: THUMB_COLOR,
        }),
    };
    let pixels = draw(&frame);
    assert_eq!(
        pixels.size.width,
        SIZE.width + track_px,
        "the drawable takes the track"
    );
    move |x, y| pixels.at(x, y)
}

#[test]
fn a_thumb_beside_the_grid_stands_in_the_middle_of_its_track() {
    // A track of 15 CSS px; a thumb of 7 in its middle, from row 1 to 3.
    let at = barred(30, true);
    let grid = SIZE.width;
    for y in [CELL_H, 2 * CELL_H, 3 * CELL_H - 1] {
        assert_eq!(at(grid + 8, y), THUMB_COLOR, "y {y}");
        assert_eq!(at(grid + 21, y), THUMB_COLOR, "y {y}");
        assert_eq!(at(grid + 7, y), BACKGROUND, "y {y}");
        assert_eq!(at(grid + 22, y), BACKGROUND, "y {y}");
        assert_eq!(at(grid - 1, y), BACKGROUND, "the grid, y {y}");
    }
    assert_eq!(at(grid + 15, CELL_H - 1), BACKGROUND, "above it");
    assert_eq!(at(grid + 15, 3 * CELL_H), BACKGROUND, "below it");
}

#[test]
fn a_thumb_over_the_content_stands_at_the_grid_s_right_edge_and_a_hidden_one_draws_nothing() {
    // 7 CSS px wide, 2 from the edge.
    let at = barred(0, true);
    let right = SIZE.width - 4;
    let y = 2 * CELL_H;
    assert_eq!(at(right - 1, y), THUMB_COLOR);
    assert_eq!(at(right - 14, y), THUMB_COLOR);
    assert_eq!(at(right, y), BACKGROUND);
    assert_eq!(at(right - 15, y), BACKGROUND);
    let hidden = barred(0, false);
    for x in 0..SIZE.width {
        assert_eq!(hidden(x, y), BACKGROUND, "x {x}");
    }
}

#[test]
fn a_selection_tints_the_glyph_under_it() {
    let ink = rgb(239, 111, 111);
    let mut plain = frame();
    plain.rows[1].cells[2] = text('M', ink);
    let mut selected = plain.clone();
    selected.highlights = vec![FrameSpan {
        row: 1,
        start_col: 2,
        end_col: 3,
        color: SELECTION,
        look: SpanLook::Tint,
    }];
    let (before, after) = (draw(&plain), draw(&selected));

    let tint = blend(SELECTION, ink);
    let mut inked = 0;
    for (x, y, pixel) in before.cell(1, 2) {
        if pixel == ink {
            inked += 1;
            let over = after.in_cell(1, 2, x, y);
            assert!(within_one(over, tint), "({x}, {y}) is {over:?}");
        }
    }
    assert!(inked > 0, "the glyph has pixels in its colour");
}

#[test]
fn a_tint_under_the_glyph_lies_on_its_cell_and_leaves_the_glyph_whole() {
    // A block cursor's cell: the cursor's colour, a dark glyph on it — a
    // letter, and a block element, drawn as a rect.
    for ch in ['M', '▀'] {
        let mut plain = frame();
        plain.rows[1].cells[2] = FrameCell {
            bg: CURSOR,
            ..text(ch, ANSI_1)
        };
        let mut selected = plain.clone();
        selected.highlights = vec![FrameSpan {
            row: 1,
            start_col: 2,
            end_col: 3,
            color: SELECTION,
            look: SpanLook::TintUnderGlyph,
        }];
        let (before, after) = (draw(&plain), draw(&selected));

        let tint = blend(SELECTION, CURSOR);
        let (mut inked, mut bare) = (0, 0);
        for (x, y, pixel) in before.cell(1, 2) {
            let now = after.in_cell(1, 2, x, y);
            if pixel == ANSI_1 {
                inked += 1;
                assert_eq!(now, ANSI_1, "{ch}: the glyph over the tint at ({x}, {y})");
            } else if pixel == CURSOR {
                bare += 1;
                assert!(within_one(now, tint), "{ch}: ({x}, {y}) is {now:?}");
            }
        }
        assert!(inked > 0 && bare > 0, "{ch}: the cell has glyph and ground");
        assert!(after.cell_is(1, 1, BACKGROUND));
        assert!(after.cell_is(1, 3, BACKGROUND));
    }
}

#[test]
fn a_wide_glyph_reaches_into_its_tail() {
    // Both cells in a background of their own: the tail's is drawn under the
    // glyph, never over it.
    let mut frame = frame();
    frame.rows[0].cells[0] = FrameCell {
        width: CellWidth::Wide,
        bg: ANSI_1,
        ..text('日', FOREGROUND)
    };
    frame.rows[0].cells[1] = FrameCell {
        width: CellWidth::WideTail,
        bg: ANSI_1,
        ..blank()
    };
    let pixels = draw(&frame);
    for col in [0, 1] {
        assert!(
            pixels
                .cell(0, col)
                .any(|(_, _, pixel)| pixel != ANSI_1 && pixel != BACKGROUND),
            "the glyph reaches cell {col}"
        );
    }
}

#[test]
fn rows_move_up_by_the_sub_row_offset() {
    let marked = rgb(40, 200, 90);
    let mut frame = frame();
    frame.rows.push(FrameRow {
        id: RowId {
            line: LineNo(ROWS as u64),
            sub: 0,
        },
        start: 0,
        end: None,
        continues: false,
        print: RowPrint::default(),
        own_widths: None,
        cells: vec![blank(); COLS],
    });
    for cell in &mut frame.rows[1].cells {
        cell.bg = marked;
    }
    for (offset, first_marked) in [(0.0, 32), (10.0, 22)] {
        frame.offset_px = offset;
        let pixels = draw(&frame);
        assert_eq!(pixels.at(5, first_marked), marked, "offset {offset}");
        assert_eq!(
            pixels.at(5, first_marked - 1),
            BACKGROUND,
            "offset {offset}"
        );
    }
}

#[test]
fn a_sub_pixel_offset_is_drawn_on_whole_pixels() {
    let mut frame = frame();
    frame.rows.push(FrameRow {
        id: RowId {
            line: LineNo(ROWS as u64),
            sub: 0,
        },
        start: 0,
        end: None,
        continues: false,
        print: RowPrint::default(),
        own_widths: None,
        cells: vec![blank(); COLS],
    });
    frame.rows[1].cells[0] = text('M', FOREGROUND);
    for (whole, fraction) in [(10.0, 10.4), (11.0, 10.6)] {
        frame.offset_px = whole;
        let on_the_grid = draw(&frame);
        frame.offset_px = fraction;
        assert!(
            draw(&frame).pixels == on_the_grid.pixels,
            "offset {fraction}"
        );
    }
}

#[test]
fn faint_text_is_drawn_at_its_alpha() {
    let ink = rgb(239, 111, 111);
    let half = Rgba { a: 128, ..ink };
    let mut opaque = frame();
    opaque.rows[1].cells[2] = text('M', ink);
    let mut faint = opaque.clone();
    faint.rows[1].cells[2].fg = half;
    let (before, after) = (draw(&opaque), draw(&faint));

    let blended = blend(half, BACKGROUND);
    let mut inked = 0;
    for (x, y, pixel) in before.cell(1, 2) {
        if pixel == ink {
            inked += 1;
            let faint = after.in_cell(1, 2, x, y);
            assert!(within_one(faint, blended), "({x}, {y}) is {faint:?}");
        }
    }
    assert!(inked > 0, "the glyph has pixels in its colour");
}

#[test]
fn a_cluster_sits_on_the_char_s_baseline() {
    let mut frame = frame();
    frame.rows[0].cells[0] = text('e', FOREGROUND);
    frame.rows[0].cells[1] = FrameCell {
        text: CellText::Cluster("e\u{301}".into()),
        ..blank()
    };
    let pixels = draw(&frame);
    let lowest = |col| {
        pixels
            .cell(0, col)
            .filter(|&(_, _, pixel)| pixel != BACKGROUND)
            .map(|(_, y, _)| y)
            .max()
            .expect("the glyph is drawn")
    };
    assert_eq!(lowest(1), lowest(0));
}

#[test]
fn bold_and_italic_draw_other_faces() {
    let styled = |bold, italic| {
        let mut frame = frame();
        frame.rows[0].cells[0] = FrameCell {
            style: CellStyle {
                bold,
                italic,
                ..CellStyle::default()
            },
            ..text('M', FOREGROUND)
        };
        let pixels = draw(&frame);
        pixels
            .cell(0, 0)
            .map(|(_, _, pixel)| pixel)
            .collect::<Vec<_>>()
    };
    let regular = styled(false, false);
    let bold = styled(true, false);
    let italic = styled(false, true);
    let inked = |pixels: &[Rgba]| pixels.iter().filter(|&&pixel| pixel != BACKGROUND).count();
    assert!(inked(&bold) > inked(&regular), "bold is heavier");
    assert_ne!(italic, regular, "italic is another face");
}

/// An underline's own colour (SGR 58's, as the Frame gives it).
const UNDERLINE_COLOR: Rgba = rgb(200, 100, 50);

/// A blank cell underlined in `style`, in [`UNDERLINE_COLOR`].
fn underlined(style: UnderlineStyle) -> FrameCell {
    FrameCell {
        style: CellStyle {
            underline: Some(Underline {
                style,
                color: UNDERLINE_COLOR,
            }),
            ..CellStyle::default()
        },
        ..blank()
    }
}

#[test]
fn decorations_draw_in_their_colour_on_whole_pixel_rows() {
    let mut frame = frame();
    frame.rows[0].cells[2] = underlined(UnderlineStyle::Single);
    frame.rows[0].cells[3] = underlined(UnderlineStyle::Double);
    frame.rows[0].cells[4] = FrameCell {
        style: CellStyle {
            strike: true,
            ..CellStyle::default()
        },
        ..blank()
    };
    let pixels = draw(&frame);
    let row_is =
        |col: u32, y: u32, color: Rgba| (0..CELL_W).all(|x| pixels.in_cell(0, col, x, y) == color);

    for (y, color) in [
        (24, BACKGROUND),
        (25, UNDERLINE_COLOR),
        (26, UNDERLINE_COLOR),
        (27, BACKGROUND),
    ] {
        assert!(row_is(2, y, color), "single underline, row {y}");
    }
    for (y, color) in [
        (22, BACKGROUND),
        (23, UNDERLINE_COLOR),
        (24, UNDERLINE_COLOR),
        (25, BACKGROUND),
        (26, BACKGROUND),
        (27, UNDERLINE_COLOR),
        (28, UNDERLINE_COLOR),
        (29, BACKGROUND),
    ] {
        assert!(row_is(3, y, color), "double underline, row {y}");
    }
    for (y, color) in [
        (12, BACKGROUND),
        (13, FOREGROUND),
        (14, FOREGROUND),
        (15, BACKGROUND),
    ] {
        assert!(row_is(4, y, color), "strike, row {y}");
    }
}

/// The top row of a curly underline's stroke, 2 px, in each pixel column of
/// a cell 16 px wide: the single underline's line is rows 25-26, and the wave
/// swings around a stroke below it — rows 25-30, never above the line, so
/// never into the glyphs' last row (24).
const CURLY_2X: [u32; 16] = [
    27, 28, 29, 29, 29, 29, 28, 27, 27, 26, 25, 25, 25, 25, 26, 27,
];

#[test]
fn a_curly_underline_is_one_wave_a_cell_down_then_up_in_its_colour() {
    let mut frame = frame();
    frame.rows[0].cells[2] = underlined(UnderlineStyle::Curly);
    frame.rows[0].cells[3] = underlined(UnderlineStyle::Curly);
    let pixels = draw(&frame);
    for col in [2, 3] {
        for (x, y, pixel) in pixels.cell(0, col) {
            let top = CURLY_2X[x as usize];
            let want = if (top..top + 2).contains(&y) {
                UNDERLINE_COLOR
            } else {
                BACKGROUND
            };
            assert_eq!(pixel, want, "cell {col} at ({x}, {y})");
        }
    }
    // Both edges of a cell at the wave's middle: one cell's wave meets the
    // next's.
    assert_eq!(pixels.in_cell(0, 2, CELL_W - 1, 27), UNDERLINE_COLOR);
    assert_eq!(pixels.in_cell(0, 3, 0, 27), UNDERLINE_COLOR);
}

#[test]
fn a_dotted_underline_is_two_on_two_off_along_the_row() {
    let mut frame = frame();
    frame.rows[0].cells[2] = underlined(UnderlineStyle::Dotted);
    frame.rows[0].cells[3] = underlined(UnderlineStyle::Dotted);
    let pixels = draw(&frame);
    for x in 0..2 * CELL_W {
        for y in 24..=27 {
            let want = if x % 4 < 2 && (25..=26).contains(&y) {
                UNDERLINE_COLOR
            } else {
                BACKGROUND
            };
            assert_eq!(pixels.at(2 * CELL_W + x, y), want, "pixel {x}, row {y}");
        }
    }
}

#[test]
fn a_dashed_underline_is_a_dash_a_gap_and_a_dash_s_start_in_each_cell() {
    let mut frame = frame();
    frame.rows[0].cells[2] = underlined(UnderlineStyle::Dashed);
    frame.rows[0].cells[3] = underlined(UnderlineStyle::Dashed);
    let pixels = draw(&frame);
    for col in [2, 3] {
        for x in 0..CELL_W {
            // 9 on, 4 off, 3 on.
            let on = !(9..13).contains(&x);
            for y in 24..=27 {
                let want = if on && (25..=26).contains(&y) {
                    UNDERLINE_COLOR
                } else {
                    BACKGROUND
                };
                assert_eq!(
                    pixels.in_cell(0, col, x, y),
                    want,
                    "cell {col} at ({x}, {y})"
                );
            }
        }
    }
}

#[test]
fn the_overline_is_the_cell_s_top_stroke_in_the_text_s_colour() {
    let ink = rgb(30, 220, 120);
    let mut frame = frame();
    frame.rows[1].cells[2] = FrameCell {
        fg: ink,
        style: CellStyle {
            overline: true,
            ..underlined(UnderlineStyle::Single).style
        },
        ..blank()
    };
    let pixels = draw(&frame);
    for x in 0..CELL_W {
        for (y, want) in [(0, ink), (1, ink), (2, BACKGROUND), (25, UNDERLINE_COLOR)] {
            assert_eq!(pixels.in_cell(1, 2, x, y), want, "({x}, {y})");
        }
        assert_eq!(
            pixels.in_cell(0, 2, x, CELL_H - 1),
            BACKGROUND,
            "the row above"
        );
    }
}

#[test]
fn at_1x_a_curly_underline_lies_on_rows_12_to_14() {
    // Cells of 8 × 16: the line is row 12, the stroke 1 px; the wave swings
    // around row 13 and never rises above the line.
    const CURLY_1X: [u32; 8] = [13, 14, 14, 13, 13, 12, 12, 13];
    let mut frame = frame();
    frame.rows[0].cells[0] = underlined(UnderlineStyle::Curly);
    frame.rows[0].cells[1] = underlined(UnderlineStyle::Curly);
    let pixels = draw_at(&frame, 1.0, TEXT);
    for x in 0..16 {
        for y in 0..16 {
            let want = if y == CURLY_1X[x as usize % 8] {
                UNDERLINE_COLOR
            } else {
                BACKGROUND
            };
            assert_eq!(pixels.at(x, y), want, "({x}, {y})");
        }
    }
}

#[test]
fn a_curly_underline_stays_in_a_cell_too_short_for_its_wave() {
    // 9 px text on an 11 px line at 1×: cells 5 × 11, the line row 9, the
    // wave's middle row 10 — its trough would be row 11, the next row's top.
    let text = TextSize {
        size: 9.0,
        line_height: 11.0,
    };
    let mut frame = frame();
    frame.rows[0].cells[..2].fill(underlined(UnderlineStyle::Curly));
    let pixels = draw_at(&frame, 1.0, text);
    assert_eq!(pixels.size.width, 5 * COLS as u32, "cells 5 px wide");
    for x in 0..10 {
        let inked = (0..22)
            .filter(|&y| pixels.at(x, y) == UNDERLINE_COLOR)
            .collect::<Vec<_>>();
        assert_eq!(inked.len(), 1, "one stroke in column {x}: rows {inked:?}");
        assert!(
            (9..11).contains(&inked[0]),
            "column {x} at row {}: between the line and the cell's bottom",
            inked[0]
        );
    }
}

#[test]
fn at_1x_a_dotted_underline_is_one_on_one_off_on_over_cells() {
    // 12 px text: cells 7 px wide, so every other cell starts on a gap —
    // the dots run on along the row, not anew from each cell's edge.
    let text = TextSize {
        size: 12.0,
        line_height: 16.0,
    };
    let mut frame = frame();
    frame.rows[0].cells[..3].fill(underlined(UnderlineStyle::Dotted));
    let pixels = draw_at(&frame, 1.0, text);
    assert_eq!(pixels.size.width, 7 * COLS as u32, "cells 7 px wide");
    for x in 0..21 {
        let want = if x % 2 == 0 {
            UNDERLINE_COLOR
        } else {
            BACKGROUND
        };
        assert_eq!(pixels.at(x, 12), want, "pixel {x}");
        assert_eq!(pixels.at(x, 11), BACKGROUND, "above, pixel {x}");
        assert_eq!(pixels.at(x, 13), BACKGROUND, "below, pixel {x}");
    }
}

#[test]
fn block_elements_fill_their_fraction() {
    let ink = rgb(30, 220, 120);
    let mut frame = frame();
    frame.rows[2].cells[0] = text('▀', ink);
    frame.rows[2].cells[2] = text('▐', ink);
    let pixels = draw(&frame);
    for (x, y, pixel) in pixels.cell(2, 0) {
        let want = if y < CELL_H / 2 { ink } else { BACKGROUND };
        assert_eq!(pixel, want, "▀ at ({x}, {y})");
    }
    for (x, y, pixel) in pixels.cell(2, 2) {
        let want = if x >= CELL_W / 2 { ink } else { BACKGROUND };
        assert_eq!(pixel, want, "▐ at ({x}, {y})");
    }
}

#[test]
fn a_glyph_packed_into_a_later_layer_draws_as_in_the_first() {
    let mut frame = frame();
    frame.rows[1].cells[3] = text('M', FOREGROUND);
    let frame = Arc::new(frame);
    let mut painter = painter();
    let mut pane = painter.pane(SCALE, TEXT);
    let target = Target::new(&painter, SIZE);

    empty_atlas(&mut painter);
    painter.draw(&mut pane, &target.view, &frame);
    assert_eq!(pane.drawn.glyphs[0].layer, 0);
    let in_the_first = target.read(&painter);

    empty_atlas(&mut painter);
    assert!(matches!(
        painter.atlas.get_or_insert(filler(60_000), whole_layer),
        Ok(Some(_))
    ));
    painter.draw(&mut pane, &target.view, &frame);
    assert_eq!(pane.drawn.glyphs[0].layer, 1, "layer 0 is full");
    assert!(target.read(&painter) == in_the_first);
    empty_atlas(&mut painter);
}

#[test]
fn a_glyph_the_full_atlas_has_no_room_for_is_missing_until_the_tick_ends() {
    let mut frame = frame();
    frame.rows[0].cells[0] = text('M', FOREGROUND);
    let whole = draw(&frame);
    let frame = Arc::new(frame);
    let mut painter = painter();
    let mut pane = painter.pane(SCALE, TEXT);
    let target = Target::new(&painter, SIZE);

    empty_atlas(&mut painter);
    fill_atlas(&mut painter);
    painter.draw(&mut pane, &target.view, &frame);
    assert!(pane.shows().is_none(), "a glyph left out: no Frame shows");
    let shown = Pixels {
        size: SIZE,
        pixels: target.read(&painter),
    };
    assert!(shown.cell_is(0, 0, BACKGROUND));

    painter.end_tick();
    painter.draw(&mut pane, &target.view, &frame);
    assert!(
        pane.shows().is_some_and(|shown| Arc::ptr_eq(shown, &frame)),
        "drawn again after the tick, it shows its Frame"
    );
    assert!(
        target.read(&painter) == whole.pixels,
        "drawn again, it is whole"
    );
}
