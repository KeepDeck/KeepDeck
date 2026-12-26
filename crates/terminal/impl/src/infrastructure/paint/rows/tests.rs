//! The row cache on the GPU, with the shared painter: a pane drawing Frame
//! after Frame draws what a fresh pane draws of each, from the rows it kept
//! where they did not change. A kept row is seen by a sentinel colour written
//! into the glyphs of the rows a pane keeps: a row drawn again from the cache
//! carries it, a row made anew does not.

use std::ops::Range;
use std::sync::Arc;

use keepdeck_vt::{LineNo, RowId};

use crate::domain::frame::{
    CellStyle, CellText, CellWidth, CursorShape, Frame, FrameBar, FrameCell, FrameCursor, FrameRow,
    FrameSpan, RowPrint, SpanLook, Underline, UnderlineStyle,
};
use crate::domain::theme::Rgba;
use crate::infrastructure::paint::atlas::tests::TICKS_TO_FORGET;
use crate::infrastructure::paint::tests::{
    drawing_tick, empty_atlas, fill_atlas, painter, Target, TEXT,
};
use crate::infrastructure::paint::{Painter, Pane, PixelSize};

const SCALE: f32 = 2.0;
const COLS: usize = 40;
const ROWS: u64 = 12;
/// A colour no Frame here has.
const SENTINEL: [f32; 4] = [0.123, 0.456, 0.789, 1.0];
const BACKGROUND: Rgba = rgb(18, 18, 20);
const INK: Rgba = rgb(212, 212, 216);
const TINT: Rgba = rgb(40, 60, 120);

const fn rgb(r: u8, g: u8, b: u8) -> Rgba {
    Rgba { r, g, b, a: 255 }
}

/// Line `line`: `text` from its first column, blanks after.
fn row(line: u64, text: &str) -> FrameRow {
    let blank = FrameCell {
        text: CellText::Blank,
        width: CellWidth::Single,
        fg: INK,
        bg: BACKGROUND,
        style: CellStyle::default(),
    };
    let mut cells = vec![blank; COLS];
    for (cell, ch) in cells.iter_mut().zip(text.chars()) {
        if ch != ' ' {
            cell.text = CellText::Char(ch);
        }
    }
    FrameRow {
        id: RowId {
            line: LineNo(line),
            sub: 0,
        },
        start: 0,
        end: None,
        continues: false,
        print: RowPrint::default(),
        own_widths: None,
        cells,
    }
}

/// `lines` as agent text: each its number and words, every third with a
/// tinted first cell, every other with a bold word, every fifth underlined.
fn screen(lines: Range<u64>) -> Frame {
    Frame {
        rows: lines
            .map(|line| {
                let mut row = row(line, &format!("{line:04} alpha beta gamma delta"));
                if line % 3 == 0 {
                    row.cells[0].bg = TINT;
                }
                if line % 2 == 0 {
                    row.cells[5].style.bold = true;
                }
                if line % 5 == 0 {
                    row.cells[11].style.underline = Some(Underline {
                        style: UnderlineStyle::Single,
                        color: INK,
                    });
                }
                row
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

/// A target as big as the screen.
fn target(painter: &Painter) -> Target {
    Target::new(
        painter,
        PixelSize {
            width: COLS as u32 * 16,
            height: ROWS as u32 * 32,
        },
    )
}

/// A new pane that drew `frame`.
fn fresh(painter: &mut Painter, frame: &Arc<Frame>) -> Pane {
    let mut pane = painter.pane(SCALE, TEXT);
    let target = target(painter);
    painter.draw(&mut pane, &target.view, frame);
    pane
}

/// Whether two panes drew the same instances, byte for byte.
fn same_instances(a: &Pane, b: &Pane) -> bool {
    let bytes = |pane: &Pane| {
        (
            bytemuck::cast_slice::<_, u8>(&pane.drawn.rects).to_vec(),
            pane.drawn.under,
            bytemuck::cast_slice::<_, u8>(&pane.drawn.glyphs).to_vec(),
        )
    };
    bytes(a) == bytes(b)
}

/// The sentinel in every glyph of the rows `pane` keeps.
fn mark(pane: &mut Pane) {
    for row in &mut pane.rows.rows {
        for glyph in &mut row.glyphs {
            glyph.color = SENTINEL;
        }
    }
}

/// Which of the rows `pane` keeps carry the sentinel.
fn marked(pane: &Pane) -> Vec<bool> {
    pane.rows
        .rows
        .iter()
        .map(|row| row.glyphs.iter().any(|glyph| glyph.color == SENTINEL))
        .collect()
}

#[test]
fn reused_rows_draw_what_a_fresh_pane_draws() {
    let mut painter = painter();
    let mut pane = painter.pane(SCALE, TEXT);
    let target = target(&painter);

    let base = screen(0..ROWS);
    let mut text = base.clone();
    text.rows[3] = row(3, "0003 alpha beta GAMMA delta");
    let mut bold = text.clone();
    bold.rows[5].cells[2].style.bold = true;
    let mut tinted = bold.clone();
    tinted.rows[6].cells[4].bg = TINT;
    let mut scrolled = tinted.clone();
    scrolled.rows.drain(..3);
    scrolled.rows.extend(screen(ROWS..ROWS + 3).rows);
    let mut cursor = scrolled.clone();
    cursor.cursor = Some(FrameCursor {
        row: 2,
        col: 3,
        columns: 1,
        shape: CursorShape::Block,
        color: INK,
    });
    cursor.rows[2].cells[3].fg = BACKGROUND;
    cursor.rows[2].cells[3].bg = INK;
    cursor.highlights = vec![FrameSpan {
        row: 4,
        start_col: 2,
        end_col: 9,
        color: Rgba { a: 82, ..TINT },
        look: SpanLook::Tint,
    }];
    let mut offset = cursor.clone();
    offset.offset_px = 5.0;
    offset.rows.extend(screen(ROWS + 3..ROWS + 4).rows);
    let mut theme = offset.clone();
    theme.background = rgb(250, 240, 230);
    for cell in theme.rows.iter_mut().flat_map(|row| &mut row.cells) {
        if cell.bg == BACKGROUND {
            cell.bg = theme.background;
        }
    }

    let frames = [base, text, bold, tinted, scrolled, cursor, offset, theme];
    for (at, frame) in frames.into_iter().enumerate() {
        let frame = Arc::new(frame);
        painter.draw(&mut pane, &target.view, &frame);
        let new = fresh(&mut painter, &frame);
        assert!(same_instances(&pane, &new), "frame {at}");
        assert!(pane.shows().is_some(), "frame {at} drawn whole");
    }
    let last = Arc::clone(pane.shows().expect("the last Frame"));
    let kept = target.read(&painter);
    let mut new = painter.pane(SCALE, TEXT);
    let anew = self::target(&painter);
    painter.draw(&mut new, &anew.view, &last);
    assert!(kept == anew.read(&painter), "the same pixels");
}

#[test]
fn an_unchanged_row_keeps_its_instances_and_a_changed_one_is_made() {
    let mut painter = painter();
    let mut pane = painter.pane(SCALE, TEXT);
    let target = target(&painter);
    let a = Arc::new(screen(0..ROWS));
    painter.draw(&mut pane, &target.view, &a);
    mark(&mut pane);

    let mut b = screen(0..ROWS);
    b.rows[7] = row(7, "0007 changed");
    painter.draw(&mut pane, &target.view, &Arc::new(b));
    let expected: Vec<bool> = (0..ROWS).map(|row| row != 7).collect();
    assert_eq!(marked(&pane), expected);
}

#[test]
fn a_row_that_scrolled_is_kept_at_its_new_index() {
    let mut painter = painter();
    let mut pane = painter.pane(SCALE, TEXT);
    let target = target(&painter);
    painter.draw(&mut pane, &target.view, &Arc::new(screen(100..100 + ROWS)));
    mark(&mut pane);

    let b = Arc::new(screen(103..103 + ROWS));
    painter.draw(&mut pane, &target.view, &b);
    let expected: Vec<bool> = (0..ROWS).map(|row| row < ROWS - 3).collect();
    assert_eq!(marked(&pane), expected, "lines 103.. kept, 3 new made");
    let new = fresh(&mut painter, &b);
    let placed = |pane: &Pane| -> Vec<[[f32; 2]; 4]> {
        pane.drawn
            .glyphs
            .iter()
            .map(|glyph| [glyph.pos, glyph.size, glyph.uv_min, glyph.uv_max])
            .collect()
    };
    assert_eq!(
        placed(&pane),
        placed(&new),
        "each glyph where a fresh pane has it"
    );
    assert!(
        bytemuck::cast_slice::<_, u8>(&pane.drawn.rects)
            == bytemuck::cast_slice::<_, u8>(&new.drawn.rects),
        "each rect where a fresh pane has it"
    );
}

#[test]
fn a_new_cell_background_or_atlas_generation_makes_every_row() {
    let mut painter = painter();
    let target = target(&painter);
    let a = Arc::new(screen(0..ROWS));
    let none = vec![false; ROWS as usize];

    let mut pane = painter.pane(SCALE, TEXT);
    painter.draw(&mut pane, &target.view, &a);
    mark(&mut pane);
    painter.rescale(&mut pane, 1.0);
    painter.draw(&mut pane, &target.view, &a);
    assert_eq!(marked(&pane), none, "a new cell");

    let mut pane = painter.pane(SCALE, TEXT);
    painter.draw(&mut pane, &target.view, &a);
    mark(&mut pane);
    let mut other = (*a).clone();
    other.background = rgb(250, 240, 230);
    painter.draw(&mut pane, &target.view, &Arc::new(other));
    assert_eq!(marked(&pane), none, "a new background, the cells equal");

    // Every glyph forgotten and its layer cleared; then drawn again by
    // another pane, so each is in the atlas once more, elsewhere: only the
    // generation says the kept instances point at cleared pixels.
    empty_atlas(&mut painter);
    let mut pane = painter.pane(SCALE, TEXT);
    painter.draw(&mut pane, &target.view, &a);
    mark(&mut pane);
    let generation = painter.atlas.generation();
    for _ in 0..TICKS_TO_FORGET {
        drawing_tick(&mut painter);
    }
    assert_ne!(painter.atlas.generation(), generation, "a layer cleared");
    fresh(&mut painter, &a);
    assert!(
        pane.rows.rows[0].keys.len() > 1 && painter.atlas.touch(&pane.rows.rows[0].keys),
        "the glyphs are in the atlas again"
    );
    painter.draw(&mut pane, &target.view, &a);
    assert_eq!(marked(&pane), none, "a new atlas generation");
}

#[test]
fn the_glyphs_of_kept_rows_stay_in_the_atlas() {
    let mut painter = painter();
    let mut pane = painter.pane(SCALE, TEXT);
    let target = target(&painter);
    empty_atlas(&mut painter);
    let mut frame = screen(0..ROWS);
    frame.rows[0] = row(0, "Ж");
    painter.draw(&mut pane, &target.view, &Arc::new(frame.clone()));
    let kept = pane.rows.rows[0].keys.clone();
    assert_eq!(kept.len(), 1, "row 0 draws one glyph");
    let generation = painter.atlas.generation();

    let last = ROWS as usize - 1;
    for draw in 0..TICKS_TO_FORGET + 2 {
        frame.rows[last] = row(ROWS - 1, &format!("{draw}"));
        painter.draw(&mut pane, &target.view, &Arc::new(frame.clone()));
        painter.end_tick();
    }
    assert!(painter.atlas.touch(&kept), "Ж is still in the atlas");
    assert_eq!(painter.atlas.generation(), generation, "no layer cleared");
    let new = fresh(&mut painter, &Arc::new(frame));
    assert!(same_instances(&pane, &new));
}

#[test]
fn a_row_whose_glyph_was_forgotten_is_made_anew() {
    let mut painter = painter();
    let mut pane = painter.pane(SCALE, TEXT);
    let target = target(&painter);
    empty_atlas(&mut painter);
    let mut frame = screen(0..ROWS);
    frame.rows[0] = row(0, "Ж");
    painter.draw(&mut pane, &target.view, &Arc::new(frame.clone()));
    let kept = pane.rows.rows[0].keys.clone();
    mark(&mut pane);
    let generation = painter.atlas.generation();

    // Another pane draws other text while this one idles: Ж is forgotten,
    // and its layer, holding the other pane's glyphs, is not cleared.
    let other = Arc::new(screen(500..500 + ROWS));
    let mut busy = painter.pane(SCALE, TEXT);
    for _ in 0..TICKS_TO_FORGET + 1 {
        painter.draw(&mut busy, &target.view, &other);
        painter.end_tick();
    }
    assert!(!painter.atlas.touch(&kept), "Ж is forgotten");
    assert_eq!(painter.atlas.generation(), generation, "no layer cleared");

    let last = ROWS as usize - 1;
    frame.rows[last] = row(ROWS - 1, "changed");
    painter.draw(&mut pane, &target.view, &Arc::new(frame));
    assert!(!marked(&pane)[0], "row 0 is made anew");
    assert!(painter.atlas.touch(&kept), "Ж is in the atlas again");
}

#[test]
fn a_row_with_a_glyph_left_out_is_never_kept() {
    let mut painter = painter();
    let mut pane = painter.pane(SCALE, TEXT);
    let target = target(&painter);
    empty_atlas(&mut painter);
    // `a` in the atlas, then no room for anything else.
    fresh(
        &mut painter,
        &Arc::new(Frame {
            rows: vec![row(0, "a")],
            ..screen(0..0)
        }),
    );
    fill_atlas(&mut painter);
    let mut frame = screen(0..ROWS);
    frame.rows[0] = row(0, "aЖ");
    let frame = Arc::new(frame);

    painter.draw(&mut pane, &target.view, &frame);
    assert!(pane.shows().is_none(), "Ж is left out");
    mark(&mut pane);
    assert!(marked(&pane)[0], "row 0 draws `a`");
    painter.draw(&mut pane, &target.view, &frame);
    assert!(
        !marked(&pane)[0],
        "a row with a glyph left out is made anew"
    );

    painter.end_tick();
    painter.draw(&mut pane, &target.view, &frame);
    assert!(pane.shows().is_some(), "drawn whole after the tick");
    let new = fresh(&mut painter, &frame);
    assert_eq!(pane.rows.rows[0].glyphs.len(), 2);
    assert!(same_instances(&pane, &new));
}
