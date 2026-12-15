use proptest::prelude::*;

use super::{cells_in, cells_of, hole_for, Fit};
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
fn a_hole_a_float_s_noise_short_of_whole_cells_holds_them() {
    // 160 × 64 CSS px at 2× is 20 × 4 cells; a share of a weight laid at an
    // area lands them a float or a few short.
    assert_eq!(
        cells_of(
            159.999_999_999_999_94,
            63.999_999_999_999_986,
            &facts(2.0, 0.0)
        ),
        whole(20, 4)
    );
    assert_eq!(
        cells_of(174.999_999_999_999_97, 480.0, &facts(2.0, 15.0)),
        whole(20, 30)
    );
    // A millionth of a cell short is no noise: a cell fewer.
    assert_eq!(
        cells_of(160.0 - 8e-6, 64.0 - 16e-6, &facts(2.0, 0.0)),
        whole(19, 3)
    );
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
fn a_hole_s_form_at_an_area_is_its_share_of_the_area_plus_its_pixels() {
    let form = HoleForm {
        width_of: 0.25,
        width_px: -7.5,
        height_of: 0.5,
        height_px: 3.25,
    };
    let area = StageArea {
        width: 1200.0,
        height: 800.0,
    };
    assert_eq!(form.at(&area), (292.5, 403.25));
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

#[test]
fn the_hole_for_a_grid_is_its_cells_over_the_scale_and_the_track_beside_its_width() {
    // 40 columns of 16 physical px at 2× are 320 CSS px, 8 rows of 32 are 128.
    let grid = Grid { cols: 40, rows: 8 };
    assert_eq!(hole_for(grid, &facts(2.0, 0.0)), (320.0, 128.0));
    // The track stands beside the width only.
    assert_eq!(hole_for(grid, &facts(2.0, 15.0)), (335.0, 128.0));
    let (width, height) = hole_for(grid, &facts(2.0, 15.0));
    assert_eq!(cells_of(width, height, &facts(2.0, 15.0)), whole(40, 8));
    assert_eq!(
        cells_of(width - 0.01, height - 0.01, &facts(2.0, 15.0)),
        whole(39, 7)
    );
}

#[test]
fn the_hole_for_a_grid_holds_it_with_a_float_s_noise_to_spare() {
    // 7 cells of 17 at 1.5×: 7 · 17 / 1.5 is a float short of 7 cells, or
    // past them — the count holds them either way, and a few floats short.
    let facts = CellFacts {
        cell: CellMetrics {
            width: 17,
            height: 17,
        },
        scale: 1.5,
        track: 0.3,
    };
    let short = |mut at: f64| {
        for _ in 0..16 {
            at = at.next_down();
        }
        at
    };
    // A millionth of a cell, in CSS px.
    let millionth = 1e-6 * 17.0 / 1.5;
    for n in 1..=400 {
        let grid = Grid { cols: n, rows: n };
        let (width, height) = hole_for(grid, &facts);
        assert_eq!(cells_of(width, height, &facts).grid, grid, "{n}");
        assert_eq!(
            cells_of(short(width), short(height), &facts).grid,
            grid,
            "{n}"
        );
        let below = cells_of(width - millionth, height - millionth, &facts);
        assert!(
            below.grid.cols < n && below.grid.rows < n || !below.whole,
            "{n}: {below:?}"
        );
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    /// Whatever the display's cell, scale and track, the hole for a grid
    /// holds that grid whole, and a hole a hundredth of a px smaller either
    /// way holds fewer cells that way.
    #[test]
    fn the_hole_for_a_grid_holds_it_and_a_smaller_one_holds_fewer(
        cols in 2u16..=1000,
        rows in 2u16..=500,
        cell_width in 1u32..=64,
        cell_height in 1u32..=128,
        scale in prop::sample::select(vec![1.0, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0]),
        track in 0.0f64..=20.0,
    ) {
        let facts = CellFacts {
            cell: CellMetrics { width: cell_width, height: cell_height },
            scale,
            track,
        };
        let grid = Grid { cols, rows };
        let (width, height) = hole_for(grid, &facts);
        prop_assert_eq!(cells_of(width, height, &facts), Fit { grid, whole: true });
        prop_assert!(cells_of(width - 0.01, height, &facts).grid.cols < cols);
        prop_assert!(cells_of(width, height - 0.01, &facts).grid.rows < rows);
    }
}
