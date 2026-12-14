use keepdeck_lifecycle_api::{PaneId, TeamId};
use keepdeck_terminal_api::{cells_in, CellFacts, CellMetrics, Fit, Grid, StageArea};

use super::{
    first_size, grids_at_reference, stage_of, FirstSize, Missing, Reference3, StageMeasure,
    TileAsk, TileRefusal,
};
use crate::domain::chrome::{Chrome, Padding, Reference};
use crate::domain::frame::{frame, FrameAsk, StageView};
use crate::domain::machine::{Member, Row, State, Store};
use crate::domain::shape::tests::{leaf, split};
use crate::domain::shape::{Axis, Shape};

/// The page's chrome, as its cascade holds it.
pub(crate) const CHROME: Chrome = Chrome {
    gap: 6.0,
    padding: Padding {
        top: 0.0,
        right: 6.0,
        bottom: 6.0,
        left: 6.0,
    },
    header: 28.0,
    border: 1.0,
    tray_row: 30.0,
    dock: 341.0,
    strip: 58.0,
    bar: 30.0,
};

/// A cell of 16 × 32 physical px at 2×: 8 × 16 CSS px, overlay scrollbars.
pub(crate) const CELL: CellFacts = CellFacts {
    cell: CellMetrics {
        width: 16,
        height: 32,
    },
    scale: 2.0,
    track: 0.0,
};

/// The stage's area as measured.
const AREA: StageArea = StageArea {
    width: 1000.0,
    height: 600.0,
};

/// The window settled now: its third settle.
const N: u32 = 3;

fn panes(ids: &[u64]) -> Vec<PaneId> {
    ids.iter().copied().map(PaneId).collect()
}

fn view(hidden: &[u64], maximized: Option<u64>) -> StageView {
    StageView {
        hidden: panes(hidden),
        maximized: maximized.map(PaneId),
    }
}

/// The stage measured at [`AREA`] in the view of the settled window `n`,
/// no dock's column beside it.
fn measured(n: Option<u32>) -> StageMeasure {
    StageMeasure {
        area: AREA,
        n,
        dock: false,
    }
}

/// The ask for `pane`'s tile in the team of `members` shown in `view`, the
/// stage measured in the view of the window settled now, in a workspace with
/// no dock's column.
fn ask(pane: u64, members: &[u64], view: StageView) -> TileAsk {
    TileAsk {
        team: TeamId("team-1".into()),
        pane: PaneId(pane),
        members: panes(members),
        view,
        stage: Some(measured(Some(N))),
        dock: false,
    }
}

/// The arrangement holding `cell` and `chrome`, if any, the teams' shapes
/// `read` or not, and no team arranged.
fn holding(cell: Option<CellFacts>, read: bool, chrome: Option<Chrome>) -> State {
    State {
        cell,
        chrome,
        store: if read {
            Store::Read { writable: true }
        } else {
            Store::Unread
        },
        ..State::new(AT.reference)
    }
}

/// The arrangement holding every fact a first size waits for: [`CELL`],
/// the teams' shapes and [`CHROME`].
fn facts() -> State {
    holding(Some(CELL), true, Some(CHROME))
}

/// The first size of `ask` with every fact in: the window settled the
/// [`N`]th time, and [`facts`].
fn sized(ask: &TileAsk) -> Result<FirstSize, TileRefusal> {
    first_size(ask, Some(N), &facts())
}

/// The grid `ask` is ready with, every fact in.
fn ready(ask: &TileAsk) -> Grid {
    match sized(ask) {
        Ok(FirstSize::Ready { grid }) => grid,
        other => panic!("not ready: {other:?}"),
    }
}

/// The count of `pane`'s hole in the frame of the team of `members` shown
/// in `view`, at `area`: what its view counts once the page lays it out.
fn counted(pane: u64, members: &[u64], view: StageView, area: StageArea) -> Fit {
    let laid = frame(
        &CHROME,
        &FrameAsk {
            team: TeamId("team-1".into()),
            members: panes(members),
            view,
            was: None,
        },
        &Shape::Even,
    );
    let tile = laid
        .tiles
        .iter()
        .find(|tile| tile.pane == PaneId(pane))
        .expect("the pane is on a tile");
    cells_in(&tile.hole, &area, &CELL)
}

fn not_yet(missing: Missing) -> Result<FirstSize, TileRefusal> {
    Ok(FirstSize::NotYet { missing })
}

#[test]
fn a_tile_s_first_size_is_the_count_of_its_hole_at_the_stage_s_area() {
    // Alone: 1000 − 6 − 6 − 2·1 = 986 px across, 123.25 cells of 8; 600 − 6
    // − 2·1 − 28 = 564 px down, 35.25 cells of 16.
    assert_eq!(
        ready(&ask(1, &[1], view(&[], None))),
        Grid {
            cols: 123,
            rows: 35
        }
    );
    // Two side by side: (1000 − 12 − 6) / 2 − 2 = 489 px, 61.125 cells.
    assert_eq!(
        ready(&ask(2, &[1, 2], view(&[], None))),
        Grid { cols: 61, rows: 35 }
    );
    // Every member of every team up to 16: its view's count, in the frame
    // the frame door lays.
    for n in 1..=16 {
        let members: Vec<u64> = (1..=n).collect();
        for &pane in &members {
            assert_eq!(
                ready(&ask(pane, &members, view(&[], None))),
                counted(pane, &members, view(&[], None), AREA).grid,
                "pane {pane} of {n}"
            );
        }
    }
}

#[test]
fn each_fact_missing_is_told_by_its_code_in_order() {
    let team = |stage| TileAsk {
        stage,
        ..ask(1, &[1, 2], view(&[], None))
    };
    let (now, before) = (Some(measured(Some(N))), Some(measured(Some(N - 1))));
    let (chrome, cell) = (Some(CHROME), Some(CELL));
    for (settled, stage, cell, read, chrome, told) in [
        // Nothing in: the window first.
        (None, None, None, false, None, Missing::Window),
        (None, now, cell, true, chrome, Missing::Window),
        // The window settled: the stage's measure.
        (Some(N), None, None, false, None, Missing::Area),
        (Some(N), None, cell, true, chrome, Missing::Area),
        // Measured in a window settled before: the window.
        (Some(N), before, None, false, None, Missing::Window),
        (Some(N), before, cell, true, chrome, Missing::Window),
        // Measured in this one: the cell.
        (Some(N), now, None, false, None, Missing::Cell),
        (Some(N), now, None, true, chrome, Missing::Cell),
        // The cell told: the shapes.
        (Some(N), now, cell, false, None, Missing::Shapes),
        (Some(N), now, cell, false, chrome, Missing::Shapes),
        // The shapes read: the chrome.
        (Some(N), now, cell, true, None, Missing::Chrome),
    ] {
        assert_eq!(
            first_size(&team(stage), settled, &holding(cell, read, chrome)),
            not_yet(told),
            "settled {settled:?}, stage {stage:?}, cell {}, read {read}, chrome {}",
            cell.is_some(),
            chrome.is_some()
        );
    }
    assert_eq!(
        first_size(&team(now), Some(N), &holding(cell, true, chrome)),
        Ok(FirstSize::Ready {
            grid: Grid { cols: 61, rows: 35 }
        }),
        "every fact in"
    );
}

#[test]
fn a_stage_measured_in_no_view_of_the_window_settled_now_waits_for_the_window() {
    for n in [Some(N - 1), Some(N + 1), Some(0), None] {
        let asked = TileAsk {
            stage: Some(measured(n)),
            ..ask(1, &[1, 2], view(&[], None))
        };
        assert_eq!(sized(&asked), not_yet(Missing::Window), "measured in {n:?}");
    }
}

#[test]
fn a_tile_shown_now_is_counted_in_the_view_now() {
    // A member hidden: the tray shows, and the two tiles share the box.
    let now = view(&[3], None);
    let grid = ready(&ask(1, &[1, 2, 3], now.clone()));
    assert_eq!(grid, counted(1, &[1, 2, 3], now, AREA).grid);
    assert_ne!(
        grid,
        counted(1, &[1, 2, 3], view(&[], None), AREA).grid,
        "not the view with the hidden one back"
    );
    // The one shown alone: on the whole box, above the tray.
    let alone = view(&[], Some(2));
    let grid = ready(&ask(2, &[1, 2, 3], alone.clone()));
    assert_eq!(grid, counted(2, &[1, 2, 3], alone, AREA).grid);
    assert_ne!(grid, counted(2, &[1, 2, 3], view(&[], None), AREA).grid);
}

#[test]
fn a_tile_behind_the_one_shown_alone_is_counted_in_the_view_without_it() {
    let grid = ready(&ask(1, &[1, 2, 3], view(&[], Some(2))));
    assert_eq!(grid, counted(1, &[1, 2, 3], view(&[], None), AREA).grid);
    // The ones hidden stay hidden, the tray's row with them.
    let grid = ready(&ask(1, &[1, 2, 3, 4], view(&[3], Some(2))));
    assert_eq!(grid, counted(1, &[1, 2, 3, 4], view(&[3], None), AREA).grid);
}

#[test]
fn a_hidden_tile_is_counted_in_its_own_place_the_others_staying_hidden() {
    // Hidden alone: back on its tile, every member is, and no tray shows.
    let grid = ready(&ask(2, &[1, 2, 3], view(&[2], None)));
    assert_eq!(grid, counted(2, &[1, 2, 3], view(&[], None), AREA).grid);
    // Hidden and another shown alone: the same.
    let grid = ready(&ask(2, &[1, 2, 3], view(&[2], Some(1))));
    assert_eq!(grid, counted(2, &[1, 2, 3], view(&[], None), AREA).grid);
    // Hidden with another: only it comes back, the other stays hidden.
    let grid = ready(&ask(2, &[1, 2, 3, 4], view(&[2, 4], None)));
    assert_eq!(grid, counted(2, &[1, 2, 3, 4], view(&[4], None), AREA).grid);
    assert_ne!(
        grid,
        counted(2, &[1, 2, 3, 4], view(&[], None), AREA).grid,
        "not with the other back"
    );
    // The tray's row is in its hole: on the same tiles, without the tray,
    // it would be taller.
    assert_ne!(
        grid,
        counted(2, &[1, 2, 3], view(&[], None), AREA).grid,
        "the tray's row given up"
    );
}

#[test]
fn the_stage_stands_as_measured_to_the_bit_beside_the_same_column() {
    // A width the column's width added and taken away again does not give
    // back: 812.33 + 341 is past 1024, where an f64 holds fewer of its
    // fractional bits.
    let measure = |dock| StageMeasure {
        area: StageArea {
            width: 812.33,
            height: 455.7,
        },
        n: Some(N),
        dock,
    };
    for dock in [false, true] {
        let area = stage_of(&measure(dock), dock, &CHROME);
        assert_eq!(
            [area.width.to_bits(), area.height.to_bits()],
            [812.33_f64.to_bits(), 455.7_f64.to_bits()],
            "dock {dock}"
        );
    }
}

#[test]
fn the_stage_gains_the_dock_s_column_without_it_and_gives_it_up_with_it() {
    let measure = |dock| StageMeasure {
        area: StageArea {
            width: 812.33,
            height: 455.7,
        },
        n: Some(N),
        dock,
    };
    assert_eq!(
        stage_of(&measure(true), false, &CHROME),
        StageArea {
            width: 812.33 + 341.0,
            height: 455.7,
        },
        "measured beside the column, asked for a workspace without it"
    );
    assert_eq!(
        stage_of(&measure(false), true, &CHROME),
        StageArea {
            width: 812.33 - 341.0,
            height: 455.7,
        },
        "measured without the column, asked for a workspace with it"
    );
    // And the tile is counted at the area of its workspace.
    let asked = TileAsk {
        stage: Some(StageMeasure {
            dock: true,
            ..measured(Some(N))
        }),
        ..ask(1, &[1, 2], view(&[], None))
    };
    let wider = StageArea {
        width: AREA.width + CHROME.dock,
        ..AREA
    };
    assert_eq!(
        ready(&asked),
        counted(1, &[1, 2], view(&[], None), wider).grid
    );
    assert_ne!(ready(&asked), ready(&ask(1, &[1, 2], view(&[], None))));
}

#[test]
fn a_tile_with_no_whole_cell_starts_at_the_floor() {
    let tiny = StageArea {
        width: 20.0,
        height: 60.0,
    };
    let asked = TileAsk {
        stage: Some(StageMeasure {
            area: tiny,
            ..measured(Some(N))
        }),
        ..ask(1, &[1], view(&[], None))
    };
    // 20 − 12 − 2 = 6 px across: no column; 60 − 6 − 2 − 28 = 24 px down:
    // 1.5 rows.
    assert!(!counted(1, &[1], view(&[], None), tiny).whole);
    assert_eq!(
        sized(&asked),
        Ok(FirstSize::Ready {
            grid: Grid { cols: 1, rows: 1 }
        })
    );
}

#[test]
fn a_pane_of_no_member_is_refused_whatever_the_facts() {
    let stranger = ask(9, &[1, 2], view(&[], None));
    assert_eq!(sized(&stranger), Err(TileRefusal::NotAMember));
    assert_eq!(
        first_size(&stranger, None, &holding(None, false, None)),
        Err(TileRefusal::NotAMember)
    );
}

#[test]
fn a_tile_s_first_size_is_counted_in_its_team_s_shape_as_the_arrangement_reconciles_it() {
    // Lead 1 on the left at 3 to 2, 2 and 3 in a column; the fork 4 arrives
    // after 2, not yet stood.
    let column = |ids: &[u64]| split(Axis::Down, ids.iter().map(|&id| (1.0, leaf(id))).collect());
    let team = TeamId("team-1".into());
    let mut state = facts();
    state.rosters.insert(
        team.clone(),
        [(1, true), (2, false), (3, false)]
            .into_iter()
            .map(|(pane, lead)| Member {
                pane: PaneId(pane),
                lead,
            })
            .collect(),
    );
    state.rows.insert(
        team.clone(),
        Row {
            shape: Shape::Custom(split(
                Axis::Across,
                vec![(3.0, leaf(1)), (2.0, column(&[2, 3]))],
            )),
            undo: None,
        },
    );
    state
        .arrivals
        .insert(team.clone(), [(PaneId(4), PaneId(2))].into_iter().collect());
    let asked = ask(4, &[1, 2, 3, 4], view(&[], None));
    let stood = Shape::Custom(split(
        Axis::Across,
        vec![(3.0, leaf(1)), (2.0, column(&[2, 4, 3]))],
    ));
    let laid = frame(
        &CHROME,
        &FrameAsk {
            team,
            members: panes(&[1, 2, 3, 4]),
            view: view(&[], None),
            was: None,
        },
        &stood,
    );
    let hole = laid
        .tiles
        .iter()
        .find(|tile| tile.pane == PaneId(4))
        .expect("the fork is on a tile")
        .hole;
    let grid = cells_in(&hole, &AREA, &CELL).grid;
    assert_eq!(
        first_size(&asked, Some(N), &state),
        Ok(FirstSize::Ready { grid }),
        "its tile right after its source"
    );
    assert_ne!(grid, ready(&asked), "not the even grid's");
}

/// The reference the arrangement is judged in: the least window, 800 × 500,
/// with [`CHROME`] and [`CELL`].
pub(crate) const AT: Reference3 = Reference3 {
    reference: Reference {
        width: 800.0,
        height: 500.0,
    },
    chrome: CHROME,
    cell: CELL,
};

#[test]
fn the_reference_stage_is_the_window_less_the_strip_and_the_bar() {
    assert_eq!(
        AT.stage(),
        StageArea {
            width: 742.0,
            height: 470.0,
        }
    );
}

#[test]
fn a_tile_s_grid_at_the_reference_is_its_first_size_at_the_reference_stage() {
    for n in 1..=16 {
        let members: Vec<u64> = (1..=n).collect();
        let grids = grids_at_reference(&AT, &Shape::Even, &panes(&members));
        assert_eq!(grids.len(), members.len(), "every member, n = {n}");
        for &pane in &members {
            let asked = TileAsk {
                stage: Some(StageMeasure {
                    area: AT.stage(),
                    n: Some(N),
                    dock: false,
                }),
                ..ask(pane, &members, view(&[], None))
            };
            assert_eq!(
                Ok(FirstSize::Ready {
                    grid: grids[&PaneId(pane)]
                }),
                sized(&asked),
                "pane {pane} of {n}"
            );
        }
    }
}

#[test]
fn a_team_is_judged_at_the_reference_with_every_member_on_a_tile() {
    // At 800 × 500, five in the even grid: a row of three over a row of two.
    let grids = grids_at_reference(&AT, &Shape::Even, &panes(&[1, 2, 3, 4, 5]));
    assert_eq!(grids[&PaneId(1)], Grid { cols: 29, rows: 12 });
    assert_eq!(grids[&PaneId(5)], Grid { cols: 45, rows: 12 });
}

#[test]
fn an_arrangement_s_grids_at_the_reference_are_its_tiles_counted_there() {
    // Lead and others at 1440 × 900: the lead 102 × 52, four others 67 × 11.
    let wide = Reference3 {
        reference: Reference {
            width: 1440.0,
            height: 900.0,
        },
        ..AT
    };
    let others = (2..=5).map(|id| (1.0, leaf(id))).collect();
    let tree = split(
        Axis::Across,
        vec![(3.0, leaf(1)), (2.0, split(Axis::Down, others))],
    );
    let grids = grids_at_reference(&wide, &Shape::Custom(tree), &panes(&[1, 2, 3, 4, 5]));
    assert_eq!(
        grids[&PaneId(1)],
        Grid {
            cols: 102,
            rows: 52
        }
    );
    for id in 2..=5 {
        assert_eq!(grids[&PaneId(id)], Grid { cols: 67, rows: 11 }, "pane {id}");
    }
}
