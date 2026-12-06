//! What the screen tests share: an emulator to feed and readers of its
//! screen.

use keepdeck_vt::{Cell, Palette, Setup, VtEmulator};

/// The palette the tests give: computed sentinels, each colour its own, so a
/// colour read back names the slot it came from.
pub const PALETTE: Palette = Palette {
    foreground: [1, 2, 3],
    background: [4, 5, 6],
    cursor: [7, 8, 9],
    ansi: ansi(),
};

/// ANSI colour `i` is `[16 + i, 32 + i, 48 + i]`.
const fn ansi() -> [[u8; 3]; 16] {
    let mut ansi = [[0; 3]; 16];
    let mut i = 0;
    while i < 16 {
        let n = i as u8;
        ansi[i] = [16 + n, 32 + n, 48 + n];
        i += 1;
    }
    ansi
}

/// An emulator of `cols` × `rows` with `scrollback` lines of history, LNM
/// off (a line feed keeps the column) unless a test turns it on.
pub fn emulator(cols: usize, rows: usize, scrollback: usize) -> VtEmulator {
    VtEmulator::new(Setup {
        cols,
        rows,
        scrollback,
        palette: PALETTE,
        new_line_mode: false,
        cursor_blink: true,
    })
}

/// An emulator fed `bytes`.
pub fn screen(cols: usize, rows: usize, scrollback: usize, bytes: &[u8]) -> VtEmulator {
    let mut em = emulator(cols, rows, scrollback);
    feed(&mut em, bytes);
    em
}

/// Feeds `bytes` whole, calling again after each synchronized update that
/// closes.
pub fn feed(em: &mut VtEmulator, mut bytes: &[u8]) {
    while !bytes.is_empty() {
        let taken = em.process(bytes);
        assert!(taken > 0, "process reads at least one byte");
        bytes = &bytes[taken..];
    }
}

/// A cell as text: its cluster, or a space when it is empty.
pub fn cell_text(cell: &Cell) -> String {
    std::iter::once(cell.base())
        .chain(cell.joined().iter().copied())
        .collect()
}

/// Screen row `row` as text: each cell's cluster, spacers skipped, trailing
/// spaces cut.
pub fn row_text(em: &VtEmulator, row: usize) -> String {
    let view = em.view();
    held_text(em, view.visible_start() + row)
}

/// Held row `index` as text.
pub fn held_text(em: &VtEmulator, index: usize) -> String {
    let view = em.view();
    let text: String = view
        .row(index)
        .cells()
        .iter()
        .filter(|cell| !cell.flags().wide_char_spacer())
        .map(cell_text)
        .collect();
    text.trim_end().to_string()
}

/// Every screen row as text.
pub fn screen_text(em: &VtEmulator) -> Vec<String> {
    (0..em.view().visible_rows())
        .map(|row| row_text(em, row))
        .collect()
}

/// Every held row as text, history first.
pub fn held_texts(em: &VtEmulator) -> Vec<String> {
    (0..em.view().held()).map(|i| held_text(em, i)).collect()
}

/// Screen cell `(row, col)`.
pub fn cell(em: &VtEmulator, row: usize, col: usize) -> Cell {
    let view = em.view();
    view.row(view.visible_start() + row).cells()[col].clone()
}

/// Whether screen row `row` continues the one above.
pub fn wrapped(em: &VtEmulator, row: usize) -> bool {
    let view = em.view();
    view.row(view.visible_start() + row).wrapped()
}

/// The cursor as `(row, col)`.
pub fn cursor(em: &VtEmulator) -> (usize, usize) {
    let cursor = em.view().cursor();
    (cursor.row, cursor.col)
}

/// The rows of a conformance table, `tests/conformance/*.json`.
pub fn fixture_rows(json: &str) -> Vec<serde_json::Value> {
    fixture_part(json, "rows")
        .as_array()
        .expect("a table has rows")
        .clone()
}

/// The header of a conformance table: what it was generated from.
pub fn fixture_header(json: &str) -> serde_json::Value {
    fixture_part(json, "header")
}

fn fixture_part(json: &str, part: &str) -> serde_json::Value {
    let mut fixture: serde_json::Value = serde_json::from_str(json).expect("the fixture is JSON");
    fixture[part].take()
}

/// A fixture's bytes, written as lowercase hex.
pub fn unhex(text: &str) -> Vec<u8> {
    assert!(text.len().is_multiple_of(2), "whole bytes: {text}");
    (0..text.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&text[at..at + 2], 16).expect("hex"))
        .collect()
}

/// A fixture field read as text.
pub fn text(value: &serde_json::Value) -> &str {
    value.as_str().unwrap_or_else(|| panic!("text: {value}"))
}

/// A fixture field read as a whole number.
pub fn number(value: &serde_json::Value) -> usize {
    let n = value
        .as_u64()
        .unwrap_or_else(|| panic!("a number: {value}"));
    usize::try_from(n).expect("fits")
}

/// A fixture field read as a flag.
pub fn flag(value: &serde_json::Value) -> bool {
    value.as_bool().unwrap_or_else(|| panic!("a flag: {value}"))
}

/// A fixture's bytes: hex, or `null` for none.
pub fn bytes(value: &serde_json::Value) -> Option<Vec<u8>> {
    (!value.is_null()).then(|| unhex(text(value)))
}
