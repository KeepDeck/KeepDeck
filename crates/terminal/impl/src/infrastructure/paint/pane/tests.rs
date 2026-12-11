#![cfg(target_os = "macos")]

use super::*;
use crate::domain::frame::{CellText, FrameBar};
use crate::domain::theme::Rgba;
use crate::infrastructure::paint::tests::{painter, screen, Target, TEXT};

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
    let mut frame = screen(10, 1, CellText::Char('x'));
    for cell in &mut frame.rows[0].cells {
        cell.bg = Rgba {
            r: 60,
            g: 60,
            b: 60,
            a: 255,
        };
    }
    let frame = Arc::new(frame);

    painter.draw(&mut pane, &target.view, &frame);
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
        painter.draw(&mut pane, &target.view, &frame);
        assert_eq!(pane.rect_instances.buffer(), Some(&rects));
        assert_eq!(pane.glyph_instances.buffer(), Some(&glyphs));
    }
}

#[test]
fn a_pane_s_drawable_is_its_grid() {
    let painter = painter();
    let pane = painter.pane(2.0, TEXT);
    let CellMetrics { width, height } = pane.cell.metrics;
    let grid = |rows: u64, offset_px: f32| Frame {
        offset_px,
        ..screen(80, rows, CellText::Blank)
    };

    let whole = PixelSize {
        width: 80 * width,
        height: 24 * height,
    };
    assert_eq!(pane.size_for(&grid(24, 0.0)), whole);
    assert_eq!(
        pane.size_for(&grid(25, 3.0)),
        whole,
        "the row a sub-row offset adds is not the grid's"
    );
    assert_eq!(
        pane.size_for(&grid(0, 0.0)),
        PixelSize {
            width: 0,
            height: 0
        }
    );
    // The scrollbar's track beside the grid is the drawable's too.
    let tracked = Frame {
        bar: FrameBar {
            track_px: 30,
            thumb: None,
        },
        ..grid(24, 0.0)
    };
    assert_eq!(
        pane.size_for(&tracked),
        PixelSize {
            width: whole.width + 30,
            ..whole
        }
    );
}

#[test]
fn a_pane_shows_what_it_last_drew_whole_at_its_cell() {
    let mut painter = painter();
    let mut pane = painter.pane(2.0, TEXT);
    let target = Target::new(
        &painter,
        PixelSize {
            width: 160,
            height: 64,
        },
    );
    assert!(pane.shows().is_none(), "nothing drawn yet");

    let frame = Arc::new(screen(10, 2, CellText::Char('x')));
    painter.draw(&mut pane, &target.view, &frame);
    assert!(
        pane.shows().is_some_and(|shown| Arc::ptr_eq(shown, &frame)),
        "the Frame drawn"
    );
    let other = Arc::new(screen(10, 2, CellText::Char('y')));
    painter.draw(&mut pane, &target.view, &other);
    assert!(
        pane.shows().is_some_and(|shown| Arc::ptr_eq(shown, &other)),
        "the Frame drawn last"
    );

    painter.rescale(&mut pane, 1.0);
    assert!(
        pane.shows().is_none(),
        "drawn at another scale: the pane shows no Frame of its new cell"
    );
}
