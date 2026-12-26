//! The selection's rules, on what keepdeck-vt read from real bytes.

use std::ops::ControlFlow;

use keepdeck_vt::{LineNo, Toward, VtEmulator};

use super::*;
use crate::domain::copies::gathering::{self, Taken};
use crate::domain::screen_for_tests::screen;

fn point(line: u64, col: u32) -> TextPoint {
    TextPoint {
        line: LineNo(line),
        col,
    }
}

fn unit(line: u64, start: u32, end: u32) -> Unit {
    Unit {
        start: point(line, start),
        end: point(line, end),
    }
}

/// The word at `cell` of line `line`, on a row of it spanning `row`, in a
/// view `cols` wide: its cells and whether it is blank.
fn word(
    em: &mut VtEmulator,
    line: u64,
    cell: u32,
    row: (u32, u32),
    cols: u32,
) -> Option<(u32, u32, bool)> {
    let mut found = None;
    em.scan(LineNo(line), Toward::Newer, |at, text| {
        found = word_at(text, at, cell, unit(line, row.0, row.1), cols);
        ControlFlow::Break(())
    });
    found.map(|word| (word.unit.start.col, word.unit.end.col, word.blank))
}

const WHOLE: (u32, u32) = (0, LINE_END);

#[test]
fn a_word_runs_to_the_separators_either_side() {
    let mut em = screen(40, 2, b"foo(bar) baz  qux");
    assert_eq!(word(&mut em, 0, 0, WHOLE, 40), Some((0, 3, false)));
    assert_eq!(word(&mut em, 0, 5, WHOLE, 40), Some((4, 7, false)));
    assert_eq!(word(&mut em, 0, 10, WHOLE, 40), Some((9, 12, false)));
    // A separator under the pointer is taken, and the words either side.
    assert_eq!(word(&mut em, 0, 3, WHOLE, 40), Some((0, 7, false)));
}

#[test]
fn a_space_spreads_over_spaces_and_past_the_text_to_its_row_s_end() {
    let mut em = screen(40, 2, b"foo(bar) baz  qux");
    assert_eq!(word(&mut em, 0, 13, WHOLE, 40), Some((12, 14, true)));
    // Past the text: the empty cells to the row's end.
    assert_eq!(word(&mut em, 0, 30, WHOLE, 40), Some((17, LINE_END, true)));
    // Past the view's last column: nothing.
    assert_eq!(word(&mut em, 0, 40, WHOLE, 40), None);
}

#[test]
fn every_separator_and_an_empty_cell_end_a_word() {
    for sep in [" ", "(", ")", "[", "]", "{", "}", "'", ",", "\"", "`"] {
        let mut em = screen(40, 2, format!("ab{sep}cd").as_bytes());
        assert_eq!(
            word(&mut em, 0, 0, WHOLE, 40),
            Some((0, 2, false)),
            "{sep:?}"
        );
        assert_eq!(
            word(&mut em, 0, 4, WHOLE, 40),
            Some((3, 5, false)),
            "{sep:?}"
        );
    }
    // Three empty cells the cursor moved over.
    let mut em = screen(40, 2, b"ab\x1b[3Ccd");
    assert_eq!(word(&mut em, 0, 0, WHOLE, 40), Some((0, 2, false)));
    assert_eq!(word(&mut em, 0, 3, WHOLE, 40), Some((2, 5, true)));
    // Others are a word's.
    let mut em = screen(40, 2, b"a.b/c-d:e");
    assert_eq!(word(&mut em, 0, 0, WHOLE, 40), Some((0, 9, false)));
}

#[test]
fn a_word_follows_the_line_across_its_rows_and_a_space_stays_on_its_row() {
    // 4 wide: `abcdefgh` takes the rows `abcd` and `efgh`.
    let mut em = screen(4, 3, b"abcdefgh ij");
    assert_eq!(word(&mut em, 0, 5, (4, 8), 4), Some((0, 8, false)));
    // `abc` and three spaces: row 0 `abc `, row 1 `  de`.
    let mut em = screen(4, 3, b"abc   de");
    assert_eq!(word(&mut em, 0, 3, (0, 4), 4), Some((3, 4, true)));
    assert_eq!(word(&mut em, 0, 4, (4, LINE_END), 4), Some((4, 6, true)));
}

#[test]
fn a_wide_character_is_one_cluster_of_two_cells() {
    let mut em = screen(40, 2, "ab 日本語 cd".as_bytes());
    // Its tail cell is its head's.
    assert_eq!(word(&mut em, 0, 4, WHOLE, 40), Some((3, 9, false)));
}

// ---- the model ----

#[test]
fn a_run_spans_from_the_first_start_to_the_last_end_either_way() {
    let words = Selection::new(unit(2, 4, 8), Kind::Words, false);
    assert!(!Selection::new(Unit::at(point(2, 4)), Kind::Cells, false).has());
    assert!(words.has());
    // Down: from the first word's start to the second's end.
    assert_eq!(words.to(unit(3, 1, 5)).range(), (point(2, 4), point(3, 5)));
    // Up: from the second's start to the first's end.
    assert_eq!(words.to(unit(1, 1, 5)).range(), (point(1, 1), point(2, 8)));
    let cells = Selection::new(Unit::at(point(2, 4)), Kind::Cells, false);
    assert_eq!(
        cells.to(Unit::at(point(1, 9))).range(),
        (point(1, 9), point(2, 4))
    );
}

#[test]
fn a_rectangle_is_its_two_points_and_may_select_between_any_two() {
    let rect = Selection::new(Unit::at(point(2, 6)), Kind::Cells, true);
    let to = rect.to(Unit::at(point(5, 2)));
    assert_eq!(to.range(), (point(2, 6), point(5, 2)));
    assert!(to.has());
    assert!(rect.to(Unit::at(point(5, 6))).has(), "rows may start apart");
    assert!(!rect.has(), "one point");
    assert_eq!(to.highlight().shape, Shape::Rect);
}

#[test]
fn a_point_is_in_a_selection_from_its_start_to_before_its_end() {
    let selection =
        Selection::new(Unit::at(point(1, 3)), Kind::Cells, false).to(Unit::at(point(2, 2)));
    assert!(selection.holds(point(1, 3)));
    assert!(selection.holds(point(1, 70)));
    assert!(selection.holds(point(2, 1)));
    assert!(!selection.holds(point(2, 2)));
    assert!(!selection.holds(point(1, 2)));
}

#[test]
fn eviction_moves_a_selection_onto_the_first_line_or_drops_it() {
    let selection =
        Selection::new(Unit::at(point(2, 3)), Kind::Cells, false).to(Unit::at(point(5, 1)));
    assert_eq!(selection.clamp(LineNo(2)), Some(selection));
    let moved = selection.clamp(LineNo(4)).expect("its end is held");
    assert_eq!(moved.range(), (point(4, 0), point(5, 1)));
    assert_eq!(
        selection.clamp(LineNo(5)).map(|s| s.range()),
        Some((point(5, 0), point(5, 1)))
    );
    assert_eq!(selection.clamp(LineNo(6)), None);
}

#[test]
fn all_is_the_first_line_s_start_to_the_last_s_end() {
    let all = Selection::all(LineNo(3), LineNo(9));
    assert_eq!(all.range(), (point(3, 0), point(9, LINE_END)));
}

// ---- copy ----

fn copied(em: &mut VtEmulator, selection: Selection, width: usize) -> Option<String> {
    let Taken {
        mut gathering,
        portions,
    } = gathering::selected(em, &selection, width);
    for portion in portions {
        let added = gathering.add(&portion, |_| None);
        if added.expect("nothing on disk").is_break() {
            break;
        }
    }
    gathering
        .done()
        .expect("read whole, within the limit")
        .map(|clip| clip.text)
}

fn run(from: TextPoint, to: TextPoint) -> Selection {
    Selection::new(Unit::at(from), Kind::Cells, false).to(Unit::at(to))
}

#[test]
fn a_run_copies_the_part_of_each_line_it_spans() {
    let mut em = screen(20, 3, b"hello world\r\nsecond line");
    assert_eq!(
        copied(&mut em, run(point(0, 6), point(1, 6)), 20).as_deref(),
        Some("world\nsecond")
    );
    // Backwards, the same.
    assert_eq!(
        copied(&mut em, run(point(1, 6), point(0, 6)), 20).as_deref(),
        Some("world\nsecond")
    );
    assert_eq!(copied(&mut em, run(point(0, 6), point(0, 6)), 20), None);
}

#[test]
fn a_wrapped_line_copies_as_one_line_and_each_line_is_trimmed() {
    let mut em = screen(4, 4, b"abcdefgh\r\nxy");
    assert_eq!(
        copied(&mut em, run(point(0, 2), point(1, 1)), 4).as_deref(),
        Some("cdefgh\nx")
    );
    let mut em = screen(20, 3, b"ab   \r\ncd\xc2\xa0e");
    assert_eq!(
        copied(&mut em, run(point(0, 0), point(1, LINE_END)), 20).as_deref(),
        Some("ab\ncd e"),
        "trimmed, a non-breaking space a space"
    );
}

#[test]
fn a_rectangle_copies_its_columns_of_each_row_at_the_view_s_width() {
    let mut em = screen(10, 4, b"abcdef\r\nghijkl\r\nmnopqr");
    let rect = Selection::new(Unit::at(point(0, 1)), Kind::Cells, true).to(Unit::at(point(2, 4)));
    assert_eq!(copied(&mut em, rect, 10).as_deref(), Some("bcd\nhij\nnop"));
    // 4 wide: line 0 takes two rows, `abcd` and `efgh`.
    let mut em = screen(4, 4, b"abcdefgh\r\nijkl");
    let rect = Selection::new(Unit::at(point(0, 1)), Kind::Cells, true).to(Unit::at(point(1, 3)));
    assert_eq!(copied(&mut em, rect, 4).as_deref(), Some("bc\nfg\njk"));
}

#[test]
fn all_copies_every_line() {
    let mut em = screen(10, 3, b"one\r\ntwo\r\nthree");
    assert_eq!(
        copied(&mut em, Selection::all(LineNo(0), LineNo(2)), 10).as_deref(),
        Some("one\ntwo\nthree")
    );
}
