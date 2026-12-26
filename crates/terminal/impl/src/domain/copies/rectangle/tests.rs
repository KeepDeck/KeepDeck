//! What a rectangle takes of a line's rows, on what keepdeck-vt read from real
//! bytes.

use keepdeck_vt::{LineNo, Toward};

use super::*;
use crate::domain::screen_for_tests::screen;

/// Wide characters, one of them over a row's end, a mark on its base, a gap
/// longer than a narrow row, and spaces before the last character.
const LINE: &str = "abcd\u{754c}e\x1b[7C\u{754c}\u{754c}e\u{301}f  g";

/// Every rectangle over all the rows of [`LINE`], line 0 of `screen`, in a
/// view `width` wide: the parts one walk takes of the rows are those each
/// cell looked for from the line's start gives.
fn walks_as_each_cell_alone(screen: &mut VtEmulator, width: usize) {
    let line = LineNo(0);
    let first = RowId { line, sub: 0 };
    let shown = screen.view_for_step(width).display_rows(first, 100).rows;
    let rows: Vec<_> = shown
        .iter()
        .filter(|row| row.id.line == line)
        .map(|row| {
            let start = RowStart {
                id: row.id,
                start: row.start,
            };
            (start, row.end)
        })
        .collect();
    drop(shown);
    assert!(rows.len() > 1, "{width} wide: it takes several rows");
    let (upper, lower) = (rows[0].0, rows[rows.len() - 1].0);
    let corner = |row: RowStart, col| {
        let col = row.start + col;
        Corner::of(TextPoint { line, col }, row, width)
    };
    let mut read = false;
    screen.scan(line, Toward::Newer, |number, text| {
        assert_eq!(number, line);
        read = true;
        for from in 0..=width as u32 {
            for to in from..=width as u32 {
                let area = Area::between(corner(upper, from), corner(lower, to));
                let mut parts = parts_of(text);
                for &(row, end) in &rows {
                    let cells = area.cells(row, end).expect("a row between the corners");
                    let alone = text.byte_at(cells.start)..text.byte_at(cells.end);
                    let part = parts.next(cells.clone());
                    assert_eq!(part, &text.text()[alone], "{width} wide, {cells:?}");
                }
            }
        }
        ControlFlow::Break(())
    });
    assert!(read, "the line is held");
}

#[test]
fn one_walk_takes_of_every_row_what_each_cell_alone_gives() {
    let past = format!("{LINE}\r\n1\r\n2\r\n3");
    // On the screen, whose rows stand as they are; then in the history, laid
    // out at each view's width, as it arrived in several rows and in one.
    walks_as_each_cell_alone(&mut screen(5, 8, LINE.as_bytes()), 5);
    for cols in [5, 40] {
        let mut history = screen(cols, 2, past.as_bytes());
        assert!(history.view().live() > LineNo(0), "the line left the screen");
        for width in 1..=7 {
            walks_as_each_cell_alone(&mut history, width);
        }
    }
}
