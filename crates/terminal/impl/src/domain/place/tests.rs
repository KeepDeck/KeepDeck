use super::*;
use crate::domain::layout::{Ghost, ViewId};
use crate::domain::marker::MARKER;

const TOP_LEFT: Point = Point { x: 0.0, y: 0.0 };

fn css(x: f64, y: f64, width: f64, height: f64) -> CssRect {
    CssRect {
        x,
        y,
        width,
        height,
    }
}

fn hole(rect: CssRect) -> Placed {
    Placed {
        view: ViewId(1),
        rect,
        clip: None,
        blur: 0.0,
    }
}

#[test]
fn edges_snap_to_the_nearest_device_pixel() {
    let rects = rects(
        &hole(css(10.3, 0.0, 20.4, 10.0)),
        Placement::new(TOP_LEFT, 2.0),
    );
    // Left 10.3 → 10.5, right 30.7 → 30.5: the width is 20, where rounding
    // the width itself would give 20.5.
    assert_eq!(rects.container.x, 10.5);
    assert_eq!(rects.container.width, 20.0);
}

#[test]
fn adjacent_holes_share_an_edge() {
    let placement = Placement::new(TOP_LEFT, 2.0);
    let a = rects(&hole(css(0.0, 0.0, 100.3, 50.0)), placement).container;
    let b = rects(&hole(css(100.3, 0.0, 99.7, 50.0)), placement).container;
    assert_eq!(a.x + a.width, b.x, "no seam and no overlap");
}

#[test]
fn the_viewport_origin_offsets_every_rect() {
    let rects = rects(
        &hole(css(5.0, 40.0, 640.0, 400.0)),
        Placement::new(Point { x: 0.0, y: 28.0 }, 2.0),
    );
    assert_eq!(rects.container.x, 5.0);
    assert_eq!(rects.container.y, 68.0);
}

#[test]
fn the_origin_is_snapped_so_a_jitter_is_no_move() {
    let jittered = Placement::new(Point { x: 0.1, y: 28.1 }, 2.0);
    assert_eq!(jittered, Placement::new(Point { x: 0.0, y: 28.0 }, 2.0));
    assert_ne!(
        Placement::new(Point { x: 0.0, y: 28.0 }, 1.0),
        Placement::new(Point { x: 0.0, y: 28.0 }, 2.0),
        "a new scale is a new placement"
    );
}

#[test]
fn a_clip_crops_the_container_and_the_pane_stays_put() {
    let placed = Placed {
        view: ViewId(1),
        rect: css(0.0, 40.0, 640.0, 400.0),
        clip: Some(css(0.0, 50.0, 640.0, 300.0)),
        blur: 0.0,
    };
    let rects = rects(&placed, Placement::new(TOP_LEFT, 2.0));
    assert_eq!(
        rects.container,
        Rect {
            x: 0.0,
            y: 50.0,
            width: 640.0,
            height: 300.0
        }
    );
    assert_eq!(
        rects.metal,
        Rect {
            x: 0.0,
            y: -10.0,
            width: 640.0,
            height: 400.0
        }
    );
}

#[test]
fn no_clip_means_the_hole() {
    let rects = rects(
        &hole(css(12.0, 40.0, 640.0, 400.0)),
        Placement::new(TOP_LEFT, 2.0),
    );
    assert_eq!(
        rects.container,
        Rect {
            x: 12.0,
            y: 40.0,
            width: 640.0,
            height: 400.0
        }
    );
    assert_eq!(
        rects.metal,
        Rect {
            x: 0.0,
            y: 0.0,
            width: 640.0,
            height: 400.0
        }
    );
}

#[test]
fn the_marker_s_untranslated_corner_is_the_viewport_origin() {
    // Five marker widths of 3 points.
    assert_eq!(
        marker_origin(Point { x: 15.0, y: 28.0 }, 5, MARKER),
        Point { x: 0.0, y: 28.0 }
    );
}

#[test]
fn the_part_of_the_webview_under_the_title_bar_is_the_fallback_inset() {
    assert_eq!(
        fallback_origin(TOP_LEFT, 650.0, 622.0),
        Point { x: 0.0, y: 28.0 }
    );
    assert_eq!(fallback_origin(TOP_LEFT, 650.0, 650.0), TOP_LEFT);
    assert_eq!(
        fallback_origin(Point { x: 8.0, y: 4.0 }, 600.0, 650.0),
        Point { x: 8.0, y: 4.0 },
        "a webview below the title bar has no inset"
    );
}

#[test]
fn the_ghost_lands_on_device_pixels_as_a_hole_does() {
    let rect = css(10.3, 20.6, 80.2, 50.1);
    let placement = Placement::new(Point { x: 3.1, y: 28.0 }, 2.0);
    let ghost = Ghost {
        view: ViewId(1),
        rect,
        opacity: 0.5,
    };
    let at = ghost_rect(&ghost, placement);
    assert_eq!(at, rects(&hole(rect), placement).container);
    assert_eq!(
        at,
        Rect {
            x: 13.5,
            y: 48.5,
            width: 80.0,
            height: 50.0
        },
        "each edge on the 2x grid"
    );
}
