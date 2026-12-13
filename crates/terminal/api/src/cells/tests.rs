use super::{cells_in, cells_of, Fit};
use crate::{CellFacts, CellMetrics, Grid, HoleForm, StageArea};

const CELL: CellMetrics = CellMetrics {
    width: 16,
    height: 32,
};

fn facts(scale: f64, track: f64) -> CellFacts {
    CellFacts {
        cell: CELL,
        scale,
        track,
    }
}

fn whole(cols: u16, rows: u16) -> Fit {
    Fit {
        grid: Grid { cols, rows },
        whole: true,
    }
}

fn not_whole(cols: u16, rows: u16) -> Fit {
    Fit {
        grid: Grid { cols, rows },
        whole: false,
    }
}

#[test]
fn a_hole_holds_the_cells_of_its_physical_pixels() {
    // 800 × 480 CSS px at 2× is 1600 × 960 physical px: 100 cells of 16, 30 of 32.
    assert_eq!(cells_of(800.0, 480.0, &facts(2.0, 0.0)), whole(100, 30));
    // The same hole at 1× holds half as many either way.
    assert_eq!(cells_of(800.0, 480.0, &facts(1.0, 0.0)), whole(50, 15));
}

#[test]
fn the_track_of_a_scrollbar_beside_the_grid_is_left_out() {
    // 15 CSS px of 800 left to the track: 785 at 2× is 1570 physical px, 98 cells.
    assert_eq!(cells_of(800.0, 480.0, &facts(2.0, 15.0)), whole(98, 30));
    assert_eq!(cells_of(23.0, 480.0, &facts(2.0, 15.0)), whole(1, 30));
    // 7.9 CSS px beside the track is less than a cell: no whole fit, the floor.
    assert_eq!(cells_of(22.9, 480.0, &facts(2.0, 15.0)), not_whole(1, 30));
}

#[test]
fn what_is_left_over_of_a_cell_is_dropped() {
    assert_eq!(cells_of(807.5, 495.9, &facts(2.0, 0.0)), whole(100, 30));
    assert_eq!(cells_of(799.9, 479.9, &facts(2.0, 0.0)), whole(99, 29));
}

#[test]
fn a_hole_too_small_for_one_cell_is_no_whole_fit_and_its_grid_stands_at_the_floor() {
    assert_eq!(cells_of(7.9, 480.0, &facts(2.0, 0.0)), not_whole(1, 30));
    assert_eq!(cells_of(800.0, 15.9, &facts(2.0, 0.0)), not_whole(100, 1));
    assert_eq!(cells_of(0.0, 0.0, &facts(2.0, 0.0)), not_whole(1, 1));
    assert_eq!(cells_of(8.0, 16.0, &facts(2.0, 0.0)), whole(1, 1));
}

#[test]
fn the_width_is_scaled_before_it_is_divided_by_the_cell() {
    // 7 cells of 17 at 1.5×: scaled first, the width is 119 physical px —
    // 7 cells exactly; divided first, it falls short of the seventh.
    let facts = CellFacts {
        cell: CellMetrics {
            width: 17,
            height: 32,
        },
        scale: 1.5,
        track: 0.0,
    };
    let width = 7.0 * 17.0 / 1.5;
    assert_eq!(cells_of(width, 480.0, &facts).grid.cols, 7);
}

#[test]
fn a_hole_s_form_is_counted_at_the_area() {
    let facts = facts(2.0, 15.0);
    // A third of the stage's width less the gaps, a half of its height less
    // the header: every field of the form and of the area counts.
    let forms = [
        HoleForm {
            width_of: 1.0 / 3.0,
            width_px: -13.0,
            height_of: 0.5,
            height_px: -40.5,
        },
        HoleForm {
            width_of: 1.0,
            width_px: -2.0,
            height_of: 1.0,
            height_px: -34.0,
        },
        HoleForm {
            width_of: 0.25,
            width_px: 7.25,
            height_of: 0.125,
            height_px: 3.5,
        },
    ];
    let areas = [
        StageArea {
            width: 1201.0,
            height: 777.5,
        },
        StageArea {
            width: 777.5,
            height: 1201.0,
        },
    ];
    for form in &forms {
        for area in &areas {
            let width = form.width_of * area.width + form.width_px;
            let height = form.height_of * area.height + form.height_px;
            assert_eq!(
                cells_in(form, area, &facts),
                cells_of(width, height, &facts),
                "{form:?} at {area:?}"
            );
        }
    }
    // (1201 / 3 − 13 − 15) · 2 / 16 = 46.5…; (777.5 / 2 − 40.5) · 2 / 32 = 21.7…
    assert_eq!(cells_in(&forms[0], &areas[0], &facts), whole(46, 21));
}

#[test]
fn a_count_past_what_a_grid_holds_stands_at_its_ceiling() {
    // 65 536 cells of 8 CSS px: one past the most a grid holds.
    let wide = 65_536.0 * 8.0;
    assert_eq!(cells_of(wide, 480.0, &facts(2.0, 0.0)), whole(u16::MAX, 30));
    assert_eq!(
        cells_of(800.0, wide * 2.0, &facts(2.0, 0.0)),
        whole(100, u16::MAX)
    );
    // A count with no end is not a whole fit, and stands at the ceiling.
    let no_width = CellFacts {
        cell: CellMetrics {
            width: 0,
            height: 32,
        },
        scale: 2.0,
        track: 0.0,
    };
    assert_eq!(cells_of(800.0, 480.0, &no_width), not_whole(u16::MAX, 30));
}

#[test]
fn not_a_number_and_a_negative_count_stand_at_the_floor() {
    assert_eq!(
        cells_of(f64::NAN, 480.0, &facts(2.0, 0.0)),
        not_whole(1, 30)
    );
    assert_eq!(
        cells_of(800.0, f64::NAN, &facts(2.0, 0.0)),
        not_whole(100, 1)
    );
    assert_eq!(
        cells_of(800.0, 480.0, &facts(f64::NAN, 0.0)),
        not_whole(1, 1)
    );
    // 10 CSS px beside a 15 px track: a count below none.
    assert_eq!(cells_of(10.0, 480.0, &facts(2.0, 15.0)), not_whole(1, 30));
}
