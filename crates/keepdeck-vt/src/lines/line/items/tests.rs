use std::ops::Range;

use super::super::super::numbers::put_varint;
use super::super::exceptions::{ExceptionError, CLUSTER, EMPTY_RUN, GAP, UNIT};
use super::super::{encode, Encoded, Sink};
use super::{check_layout, Item, ItemError, Items, LayoutError};
use crate::width::CLUSTER_CAP;
use crate::{Cell, Row};

fn number(value: u64) -> Vec<u8> {
    let mut bytes = Vec::new();
    put_varint(&mut bytes, value);
    bytes
}

fn layout(parts: &[(u64, u8, u64, Option<u64>)]) -> Vec<u8> {
    let mut bytes = Vec::new();
    for &(delta, kind, value, style) in parts {
        bytes.extend(number(delta));
        bytes.push(kind);
        bytes.extend(number(value));
        if let Some(style) = style {
            bytes.extend(number(style));
        }
    }
    bytes
}

type Seen = (u32, u32, bool, bool, Range<usize>, Option<(u32, u32)>);

fn seen(item: &Item) -> Seen {
    (
        item.at,
        item.columns,
        item.unit,
        item.empty,
        item.text.clone(),
        item.gap,
    )
}

fn collect_end(text: &str, layout: &[u8], cells: u32, end: u32) -> Result<Vec<Item>, ItemError> {
    let mut items = Items::new(text, layout, cells, end);
    let mut found = Vec::new();
    loop {
        match items.try_next() {
            Ok(Some(item)) => found.push(item),
            Ok(None) => return Ok(found),
            Err(error) => return Err(error),
        }
    }
}

fn collect(text: &str, layout: &[u8], cells: u32) -> Result<Vec<Item>, ItemError> {
    collect_end(text, layout, cells, cells)
}

fn ok(text: &str, layout: &[u8], cells: u32) -> Vec<Seen> {
    collect(text, layout, cells)
        .expect("valid items")
        .iter()
        .map(seen)
        .collect()
}

fn error_end(text: &str, layout: &[u8], cells: u32, end: u32) -> ItemError {
    let mut items = Items::new(text, layout, cells, end);
    loop {
        match items.try_next() {
            Ok(Some(_)) => {}
            Ok(None) => panic!("expected an item error"),
            Err(error) => return error,
        }
    }
}

fn error(text: &str, layout: &[u8], cells: u32) -> ItemError {
    error_end(text, layout, cells, cells)
}

fn encoded(rows: &[Row]) -> (String, Vec<u8>, u32) {
    let mut text = Vec::new();
    let mut runs = Vec::new();
    let mut layout = Vec::new();
    let header = encode(
        rows,
        Sink {
            text: &mut text,
            runs: &mut runs,
            layout: &mut layout,
        },
        Some(&mut |_| 0),
    );
    (
        String::from_utf8(text).expect("encoded text is UTF-8"),
        layout,
        header.shape().cells(),
    )
}

fn cell(ch: char) -> Cell {
    Cell::default().holding(std::iter::once(ch))
}

fn cluster_cell(points: usize) -> Cell {
    let mut cell = cell('a');
    for _ in 1..points {
        cell.join('b');
    }
    cell
}

#[test]
fn lost_item_is_an_empty_item_at_its_cell() {
    let lost = Item::lost(3);
    assert_eq!(seen(&lost), (3, 1, false, true, 0..0, None));
}

#[test]
fn item_walk_respects_the_cell_boundary() {
    let text = "  ab中W";
    let mixed = layout(&[
        (0, EMPTY_RUN, 2, None),
        (2, CLUSTER, 2, None),
        (1, UNIT, 2, None),
        (2, UNIT, 3, None),
    ]);
    let cells = 8;
    let full = collect_end(text, &mixed, cells, cells).expect("the mixed line");
    assert_eq!(
        full.iter().map(seen).collect::<Vec<_>>(),
        [
            (0, 1, false, true, 0..1, None),
            (1, 1, false, true, 1..2, None),
            (2, 1, false, false, 2..4, None),
            (3, 2, true, false, 4..7, None),
            (5, 3, true, false, 7..8, None),
        ]
    );
    for end in 0..=cells {
        let split = full
            .iter()
            .any(|item| item.at < end && end < item.at + item.columns);
        if split {
            assert_eq!(
                error_end(text, &mixed, cells, end),
                ItemError::Split,
                "end {end}"
            );
        } else {
            let got: Vec<Seen> = collect_end(text, &mixed, cells, end)
                .unwrap_or_else(|error| panic!("end {end}: {error:?}"))
                .iter()
                .map(seen)
                .collect();
            let want: Vec<Seen> = full.iter().filter(|item| item.at < end).map(seen).collect();
            assert_eq!(got, want, "end {end}");
        }
    }
    assert!(collect_end(text, &mixed, cells, 0)
        .expect("end 0")
        .is_empty());
    assert_eq!(
        error_end(text, &mixed, cells, cells + 1),
        ItemError::PastCells
    );
    assert_eq!(error_end("a", &[], 0, 0), ItemError::Leftover);
    assert!(collect_end("", &[], 0, 0)
        .expect("empty at end 0")
        .is_empty());
    let run = layout(&[(0, EMPTY_RUN, 2, None)]);
    assert_eq!(
        collect_end(" x", &run, 2, 1)
            .expect("boundary inside the empty run")
            .iter()
            .map(seen)
            .collect::<Vec<_>>(),
        [(0, 1, false, true, 0..1, None)]
    );
}

#[test]
fn live_encoder_items_cover_empty_multibyte_spaces_and_cluster_cap() {
    let (text, layout, cells) = encoded(&[]);
    assert_eq!(text, "");
    assert!(layout.is_empty());
    assert_eq!(cells, 0);
    assert_eq!(ok(&text, &layout, cells), []);

    let row = Row::of(
        vec![Cell::default(), Cell::default(), cell('é'), cell('a')],
        false,
    );
    let (text, layout, cells) = encoded(&[row]);
    assert_eq!(text, "  éa");
    assert_eq!(layout, [0, EMPTY_RUN, 2]);
    assert_eq!(cells, 4);
    assert_eq!(
        ok(&text, &layout, cells),
        [
            (0, 1, false, true, 0..1, None),
            (1, 1, false, true, 1..2, None),
            (2, 1, false, false, 2..4, None),
            (3, 1, false, false, 4..5, None),
        ]
    );

    let row = Row::of(vec![cell('é')], false);
    let (text, layout, cells) = encoded(&[row]);
    assert_eq!(text, "é");
    assert!(layout.is_empty());
    assert_eq!(cells, 1);
    assert_eq!(
        ok(&text, &layout, cells),
        [(0, 1, false, false, 0..2, None)]
    );

    let row = Row::of(vec![cluster_cell(CLUSTER_CAP)], false);
    let (text, layout, cells) = encoded(&[row]);
    assert_eq!(text.len(), CLUSTER_CAP);
    assert_eq!(
        layout,
        [0, CLUSTER, u8::try_from(CLUSTER_CAP).expect("cap fits u8")]
    );
    assert_eq!(cells, 1);
    assert_eq!(
        ok(&text, &layout, cells),
        [(0, 1, false, false, 0..CLUSTER_CAP, None)]
    );
}

#[test]
fn valid_tag_combinations_parse_at_one_position() {
    assert_eq!(ok("a", &[], 1), [(0, 1, false, false, 0..1, None)]);
    assert_eq!(
        ok("ab", &layout(&[(0, CLUSTER, 2, None)]), 1),
        [(0, 1, false, false, 0..2, None)]
    );
    assert_eq!(
        ok("  ", &layout(&[(0, EMPTY_RUN, 2, None)]), 2),
        [
            (0, 1, false, true, 0..1, None),
            (1, 1, false, true, 1..2, None),
        ]
    );
    assert_eq!(
        ok("a", &layout(&[(0, UNIT, 3, None)]), 3),
        [(0, 3, true, false, 0..1, None)]
    );
    assert_eq!(
        ok("a", &layout(&[(0, GAP, 2, Some(7)), (0, UNIT, 3, None)]), 3),
        [(0, 3, true, false, 0..1, Some((2, 7)))]
    );
    assert_eq!(
        ok(
            "ab",
            &layout(&[(0, UNIT, 3, None), (0, CLUSTER, 2, None)]),
            3
        ),
        [(0, 3, true, false, 0..2, None)]
    );
    assert_eq!(
        ok(
            "ab",
            &layout(&[
                (0, GAP, 2, Some(7)),
                (0, UNIT, 3, None),
                (0, CLUSTER, 2, None),
            ]),
            3
        ),
        [(0, 3, true, false, 0..2, Some((2, 7)))]
    );
}

#[test]
fn rejects_unordered_duplicate_and_unitless_gap_tags() {
    let cluster = layout(&[(0, CLUSTER, 2, None)]);
    assert_eq!(ok("ab", &cluster, 1), [(0, 1, false, false, 0..2, None)]);
    for bad in [
        layout(&[(0, CLUSTER, 2, None), (0, CLUSTER, 2, None)]),
        layout(&[(0, CLUSTER, 2, None), (0, UNIT, 1, None)]),
        layout(&[(0, CLUSTER, 2, None), (0, GAP, 1, Some(0))]),
    ] {
        assert_eq!(error("ab", &bad, 1), ItemError::Order);
    }

    let gap_unit = layout(&[(0, GAP, 2, Some(7)), (0, UNIT, 2, None)]);
    assert_eq!(
        ok("a", &gap_unit, 2),
        [(0, 2, true, false, 0..1, Some((2, 7)))]
    );
    for bad in [
        layout(&[(0, GAP, 2, Some(7))]),
        layout(&[(0, GAP, 2, Some(7)), (0, CLUSTER, 2, None)]),
        layout(&[
            (0, GAP, 2, Some(7)),
            (0, GAP, 1, Some(0)),
            (0, UNIT, 2, None),
        ]),
        layout(&[
            (0, GAP, 2, Some(7)),
            (0, UNIT, 2, None),
            (0, GAP, 1, Some(0)),
        ]),
    ] {
        assert_eq!(error("a", &bad, 2), ItemError::Order);
    }

    let unit = layout(&[(0, UNIT, 2, None)]);
    assert_eq!(ok("a", &unit, 2), [(0, 2, true, false, 0..1, None)]);
    for bad in [
        layout(&[(0, UNIT, 2, None), (0, UNIT, 2, None)]),
        layout(&[(0, UNIT, 2, None), (0, GAP, 1, Some(0))]),
        layout(&[
            (0, UNIT, 2, None),
            (0, CLUSTER, 2, None),
            (0, UNIT, 1, None),
        ]),
    ] {
        assert_eq!(error("a", &bad, 2), ItemError::Order);
    }

    let run = layout(&[(0, EMPTY_RUN, 1, None)]);
    assert_eq!(ok(" ", &run, 1), [(0, 1, false, true, 0..1, None)]);
    for bad in [
        layout(&[(0, EMPTY_RUN, 1, None), (0, EMPTY_RUN, 1, None)]),
        layout(&[(0, EMPTY_RUN, 1, None), (0, CLUSTER, 1, None)]),
        layout(&[(0, EMPTY_RUN, 1, None), (0, UNIT, 1, None)]),
    ] {
        assert_eq!(error(" ", &bad, 1), ItemError::Order);
    }
}

#[test]
fn rejects_exceptions_inside_unit_and_empty_run() {
    let unit = layout(&[(0, UNIT, 3, None)]);
    assert_eq!(ok("a", &unit, 3), [(0, 3, true, false, 0..1, None)]);
    let inside_unit = layout(&[(0, UNIT, 3, None), (1, CLUSTER, 2, None)]);
    assert_eq!(error("ab", &inside_unit, 3), ItemError::Inside);

    let run = layout(&[(0, EMPTY_RUN, 2, None)]);
    assert_eq!(
        ok("  ", &run, 2),
        [
            (0, 1, false, true, 0..1, None),
            (1, 1, false, true, 1..2, None),
        ]
    );
    let inside_run = layout(&[(0, EMPTY_RUN, 2, None), (1, CLUSTER, 2, None)]);
    assert_eq!(error("  ", &inside_run, 2), ItemError::Inside);
}

#[test]
fn rejects_nonpositive_gap_unit_and_empty_run() {
    let unit = layout(&[(0, UNIT, 2, None)]);
    assert!(collect("a", &unit, 2).is_ok());
    assert_eq!(
        error("a", &layout(&[(0, UNIT, 0, None)]), 2),
        ItemError::Zero
    );

    let gap_unit = layout(&[(0, GAP, 1, Some(0)), (0, UNIT, 2, None)]);
    assert!(collect("a", &gap_unit, 2).is_ok());
    assert_eq!(
        error("a", &layout(&[(0, GAP, 0, Some(0)), (0, UNIT, 2, None)]), 2),
        ItemError::Zero
    );

    let run = layout(&[(0, EMPTY_RUN, 2, None)]);
    assert!(collect("  ", &run, 2).is_ok());
    assert_eq!(
        error("  ", &layout(&[(0, EMPTY_RUN, 0, None)]), 2),
        ItemError::Zero
    );
}

#[test]
fn rejects_cluster_counts_outside_two_to_cap() {
    let cluster = layout(&[(0, CLUSTER, 2, None)]);
    assert!(collect("ab", &cluster, 1).is_ok());
    let cap = "a".repeat(CLUSTER_CAP);
    let cap_layout = layout(&[(0, CLUSTER, CLUSTER_CAP as u64, None)]);
    assert!(collect(&cap, &cap_layout, 1).is_ok());

    for (value, text) in [
        (0, "".to_owned()),
        (1, "a".to_owned()),
        (CLUSTER_CAP as u64 + 1, "a".repeat(CLUSTER_CAP + 1)),
    ] {
        let bad = layout(&[(0, CLUSTER, value, None)]);
        assert_eq!(error(&text, &bad, 1), ItemError::Cluster);
    }
}

#[test]
fn rejects_inexact_empty_run_spaces_lazily() {
    let run = layout(&[(0, EMPTY_RUN, 2, None)]);
    let mut items = Items::new("  ", &run, 2, 2);
    assert_eq!(
        seen(&items.try_next().expect("first").expect("first item")),
        (0, 1, false, true, 0..1, None)
    );
    assert_eq!(
        seen(&items.try_next().expect("second").expect("second item")),
        (1, 1, false, true, 1..2, None)
    );
    assert!(items.try_next().expect("end").is_none());

    let mut items = Items::new(" x", &run, 2, 2);
    assert_eq!(
        seen(&items.try_next().expect("first").expect("first item")),
        (0, 1, false, true, 0..1, None)
    );
    assert_eq!(items.try_next().err(), Some(ItemError::Spaces));

    for bad in ["a ", " ", "é "] {
        assert_eq!(error(bad, &run, 2), ItemError::Spaces, "{bad:?}");
    }
}

#[test]
fn rejects_missing_text_clusters_and_leftovers() {
    assert!(collect("a", &[], 1).is_ok());
    assert_eq!(error("", &[], 1), ItemError::Text);

    let cluster = layout(&[(0, CLUSTER, 2, None)]);
    assert!(collect("ab", &cluster, 1).is_ok());
    assert!(collect("é中", &cluster, 1).is_ok());
    assert_eq!(error("a", &cluster, 1), ItemError::Text);
    assert_eq!(error("é", &cluster, 1), ItemError::Text);
    let cluster_three = layout(&[(0, CLUSTER, 3, None)]);
    assert!(collect("abc", &cluster_three, 1).is_ok());
    assert_eq!(error("ab", &cluster_three, 1), ItemError::Text);

    let multibyte = "é中";
    assert_eq!(
        ok(multibyte, &[], 2),
        [
            (0, 1, false, false, 0..2, None),
            (1, 1, false, false, 2..5, None),
        ]
    );

    assert_eq!(ok("", &[], 0), []);
    assert_eq!(error("a", &[], 0), ItemError::Leftover);
    assert_eq!(
        error("", &layout(&[(0, EMPTY_RUN, 1, None)]), 0),
        ItemError::Leftover
    );

    assert!(collect("a", &[], 1).is_ok());
    assert_eq!(error("ab", &[], 1), ItemError::Leftover);

    let extra_layout = layout(&[(1, EMPTY_RUN, 1, None)]);
    assert_eq!(error("a", &extra_layout, 1), ItemError::Leftover);
}

#[test]
fn rejects_cell_bounds_and_arithmetic_overflow() {
    let unit = layout(&[(0, UNIT, 2, None)]);
    assert!(collect("a", &unit, 2).is_ok());
    assert_eq!(
        error("a", &layout(&[(0, UNIT, 3, None)]), 2),
        ItemError::PastCells
    );

    let run = layout(&[(0, EMPTY_RUN, 2, None)]);
    assert!(collect("  ", &run, 2).is_ok());
    assert_eq!(
        error("  ", &layout(&[(0, EMPTY_RUN, 3, None)]), 2),
        ItemError::PastCells
    );

    let after_text = layout(&[(1, UNIT, 2, None)]);
    assert!(collect("ab", &after_text, 3).is_ok());
    assert_eq!(
        error("ab", &layout(&[(1, UNIT, u64::from(u32::MAX), None)]), 3),
        ItemError::Overflow
    );

    let after_empty_text = layout(&[(1, EMPTY_RUN, 2, None)]);
    assert!(collect("a  ", &after_empty_text, 3).is_ok());
    assert_eq!(
        error(
            "a  ",
            &layout(&[(1, EMPTY_RUN, u64::from(u32::MAX), None)]),
            3
        ),
        ItemError::Overflow
    );
}

#[test]
fn lookahead_errors_are_not_lost_and_trailing_bytes_are_rejected() {
    let good = layout(&[(0, CLUSTER, 2, None)]);
    assert_eq!(ok("ab", &good, 1), [(0, 1, false, false, 0..2, None)]);
    let mut truncated = good.clone();
    truncated.push(0);
    assert_eq!(
        error("ab", &truncated, 1),
        ItemError::Layout(ExceptionError::Truncated)
    );

    let good_tail = layout(&[(1, EMPTY_RUN, 1, None)]);
    assert!(collect("a ", &good_tail, 2).is_ok());
    let mut truncated_tail = good_tail.clone();
    truncated_tail.pop();
    assert_eq!(
        error("a ", &truncated_tail, 2),
        ItemError::Layout(ExceptionError::Truncated)
    );

    let good_unit = layout(&[(0, UNIT, 1, None)]);
    assert!(collect("a", &good_unit, 1).is_ok());
    let narrowed = layout(&[(u64::from(u32::MAX) + 1, EMPTY_RUN, 1, None)]);
    assert_eq!(
        error("a", &narrowed, 1),
        ItemError::Layout(ExceptionError::Narrowing)
    );
    let mut overflow = vec![0xff; 9];
    overflow.push(0x02);
    assert_eq!(
        error("a", &overflow, 1),
        ItemError::Layout(ExceptionError::Overflow)
    );

    let last = "é";
    assert_eq!(ok(last, &[], 1), [(0, 1, false, false, 0..2, None)]);
}

#[test]
fn layout_width_is_checked_after_item_text_validation() {
    let shape = crate::lines::LineShape {
        cells: 65,
        has_unit: true,
        width: 2,
    };
    assert_eq!(
        check_layout(
            Encoded {
                text: "",
                runs: &[],
                layout: &[0, 2, 65],
            },
            shape,
            0
        ),
        Err(LayoutError::Items(ItemError::Text))
    );
    assert_eq!(
        check_layout(
            Encoded {
                text: "中",
                runs: &[],
                layout: &[0, 2, 65],
            },
            shape,
            0
        ),
        Err(LayoutError::UnitWidth)
    );
    assert_eq!(
        check_layout(
            Encoded {
                text: "中",
                runs: &[],
                layout: &[0, 2, 2],
            },
            crate::lines::LineShape {
                cells: 2,
                has_unit: true,
                width: 2,
            },
            0
        ),
        Ok(())
    );
}
