#![cfg(target_os = "macos")]

use keepdeck_vt::LineNo;

use super::*;
use crate::domain::frame::{CellStyle, CellText, CellWidth, FrameCell, FrameRow};
use crate::domain::theme::Rgba;
use crate::infrastructure::paint::tests::{painter, Target};
use crate::infrastructure::paint::Painted;

const TEXT: TextSize = TextSize {
    size: 13.0,
    line_height: 16.0,
};

#[test]
fn a_pane_s_cell_is_its_text_measured_at_its_scale_and_again_at_a_new_one() {
    // What a measure gives is `cell_metrics_come_from_sf_mono_on_a_16px_line`'s
    // to say; this is that a pane keeps the face's measure for its scale.
    let painter = painter();
    let measured = |scale| CellLayout::measure(&painter.face, TEXT, scale);
    assert_ne!(measured(1.0), measured(2.0));

    let mut pane = painter.pane(2.0, TEXT);
    assert_eq!(pane.cell, measured(2.0));
    painter.rescale(&mut pane, 1.0);
    assert_eq!(pane.cell, measured(1.0));
    painter.rescale(&mut pane, 2.0);
    assert_eq!(pane.cell, measured(2.0));
}

#[test]
fn drawing_again_keeps_the_pane_s_buffers() {
    let mut painter = painter();
    let mut pane = painter.pane(2.0, TEXT);
    let target = Target::new(
        &painter,
        PixelSize {
            width: 160,
            height: 128,
        },
    );
    let background = Rgba {
        r: 18,
        g: 18,
        b: 20,
        a: 255,
    };
    let lit = FrameCell {
        text: CellText::Char('x'),
        width: CellWidth::Single,
        fg: Rgba {
            r: 212,
            g: 212,
            b: 216,
            a: 255,
        },
        bg: Rgba {
            r: 60,
            g: 60,
            b: 60,
            a: 255,
        },
        style: CellStyle::default(),
    };
    let frame = Frame {
        rows: vec![FrameRow {
            line: LineNo(0),
            cells: vec![lit; 10],
        }],
        offset_px: 0.0,
        cursor: None,
        highlights: Vec::new(),
        background,
    };

    assert_eq!(
        painter.draw(&mut pane, &target.view, &frame),
        Painted::Whole
    );
    let rects = pane
        .rect_instances
        .buffer()
        .cloned()
        .expect("the rects' buffer");
    let glyphs = pane
        .glyph_instances
        .buffer()
        .cloned()
        .expect("the glyphs' buffer");
    for _ in 0..9 {
        assert_eq!(
            painter.draw(&mut pane, &target.view, &frame),
            Painted::Whole
        );
        assert_eq!(pane.rect_instances.buffer(), Some(&rects));
        assert_eq!(pane.glyph_instances.buffer(), Some(&glyphs));
    }
}

#[test]
fn a_pane_s_drawable_is_its_grid() {
    let painter = painter();
    let pane = painter.pane(2.0, TEXT);
    let CellMetrics { width, height } = pane.cell.metrics;
    let blank = FrameCell {
        text: CellText::Blank,
        width: CellWidth::Single,
        fg: Rgba {
            r: 212,
            g: 212,
            b: 216,
            a: 255,
        },
        bg: Rgba {
            r: 18,
            g: 18,
            b: 20,
            a: 255,
        },
        style: CellStyle::default(),
    };
    let grid = |rows: u64, offset_px: f32| Frame {
        rows: (0..rows)
            .map(|line| FrameRow {
                line: LineNo(line),
                cells: vec![blank.clone(); 80],
            })
            .collect(),
        offset_px,
        cursor: None,
        highlights: Vec::new(),
        background: blank.bg,
    };

    let screen = PixelSize {
        width: 80 * width,
        height: 24 * height,
    };
    assert_eq!(pane.size_for(&grid(24, 0.0)), screen);
    assert_eq!(
        pane.size_for(&grid(25, 3.0)),
        screen,
        "the row a sub-row offset adds is not the grid's"
    );
    assert_eq!(
        pane.size_for(&grid(0, 0.0)),
        PixelSize {
            width: 0,
            height: 0
        }
    );
}
