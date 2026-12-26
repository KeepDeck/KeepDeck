use super::*;

/// A view of so many rows, and so many held above its bottom.
const ROWS: u16 = 24;
const BOTTOM: u64 = 100_000;

/// The row at the view's top with the thumb at `down`, grabbed so.
fn row(down: f64, grabbed: Option<(f64, u64)>) -> u64 {
    match land(down, BOTTOM + u64::from(ROWS), ROWS, grabbed) {
        Landing::Row(row) => row,
        Landing::Follow => BOTTOM,
    }
}

#[test]
fn a_point_of_a_drag_moves_the_view_little_from_the_row_it_was_grabbed_at() {
    // Halfway down 600 points, over a row the estimate put too high.
    let at = |points: f64| row(0.5 + points / 600.0, Some((0.5, 55_000)));
    assert_eq!([at(-1.0), at(0.0), at(1.0)], [54_817, 55_000, 55_150]);
    assert_eq!([at(-300.0), at(300.0)], [0, BOTTOM]);
    assert_eq!(row(0.5 + 1.0 / 600.0, None), 50_167, "with no row known");
}

#[test]
fn a_drag_down_never_goes_back_wherever_the_thumb_was_grabbed() {
    for share in [0.0, 0.3, 0.5, 1.0] {
        // The oldest row, for one that left; one below the bottom's too.
        for top in [0, 55_000, BOTTOM, 2 * BOTTOM] {
            // The ends of the track take no count.
            let rows: Vec<u64> = (1..1_000)
                .map(|step| row(f64::from(step) / 1_000.0, Some((share, top))))
                .collect();
            let case = format!("row {top} at {share}");
            assert!(rows.is_sorted(), "{case}");
            assert!(rows.iter().all(|&row| row <= BOTTOM), "{case}");
            assert_eq!(row(share, Some((share, top))), top.min(BOTTOM), "{case}");
        }
    }
}
