//! Option+click, against xterm 5.5's `moveToCellSequence` run on real
//! buffers.

use crate::support::{bytes, emulator, feed, fixture_rows, number, text, unhex};

#[test]
fn move_to_cell_matches_xterm() {
    let rows = fixture_rows(include_str!("conformance/move_to_cell.json"));
    assert!(rows.len() > 4_000, "the table was read");
    for row in rows {
        let mut em = emulator(
            number(&row["cols"]),
            number(&row["rows"]),
            number(&row["scrollback"]),
        );
        feed(&mut em, &unhex(text(&row["setup"])));
        let target = &row["target"];
        let sent = em.move_to_cell(number(&target[0]), number(&target[1]));
        // An entry's `keepdeck` is KeepDeck's own answer (the header says
        // where and why); a walk xterm never ends sends nothing here.
        let expected = if let Some(own) = row.get("keepdeck") {
            bytes(own)
        } else if row["xtermLoops"].as_bool() == Some(true) {
            None
        } else {
            bytes(&row["bytes"])
        };
        assert_eq!(sent, expected, "{row}");
    }
}
