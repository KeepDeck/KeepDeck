#![cfg(target_os = "macos")]

use keepdeck_vt::LineNo;

use super::*;
use crate::domain::frame::{CellStyle, CellText, CellWidth, Frame, FrameCell, FrameRow};
use crate::domain::theme::Rgba;
use crate::infrastructure::paint::tests::{painter, Target};

const TEXT: TextSize = TextSize {
    size: 13.0,
    line_height: 16.0,
};

#[test]
fn a_pane_s_cell_is_measured_from_the_face_on_its_line_and_again_at_a_new_scale() {
    let painter = painter();
    let mut pane = painter.pane(
        PixelSize {
            width: 160,
            height: 128,
        },
        2.0,
        TEXT,
    );
    let cell = |pane: &Pane| (pane.cell.metrics, pane.cell.baseline, pane.cell.stroke);
    let two = (
        CellMetrics {
            width: 16,
            height: 32,
        },
        25.0,
        2.0,
    );
    assert_eq!(cell(&pane), two);

    painter.resize(
        &mut pane,
        PixelSize {
            width: 80,
            height: 64,
        },
        1.0,
    );
    assert_eq!(
        pane.size,
        PixelSize {
            width: 80,
            height: 64
        }
    );
    assert_eq!(
        cell(&pane),
        (
            CellMetrics {
                width: 8,
                height: 16
            },
            13.0,
            1.0
        )
    );

    painter.resize(
        &mut pane,
        PixelSize {
            width: 160,
            height: 128,
        },
        2.0,
    );
    assert_eq!(cell(&pane), two);
}

#[test]
fn drawing_again_keeps_the_pane_s_buffers() {
    let mut painter = painter();
    let size = PixelSize {
        width: 160,
        height: 128,
    };
    let mut pane = painter.pane(size, 2.0, TEXT);
    let target = Target::new(&painter, size);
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

    painter.draw(&mut pane, &target.view, &frame);
    let rects = pane.rects.buffer().cloned().expect("the rects' buffer");
    let glyphs = pane.glyphs.buffer().cloned().expect("the glyphs' buffer");
    for _ in 0..9 {
        painter.draw(&mut pane, &target.view, &frame);
        assert_eq!(pane.rects.buffer(), Some(&rects));
        assert_eq!(pane.glyphs.buffer(), Some(&glyphs));
    }
}
