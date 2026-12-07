//! What the screen tests share: an emulator to feed and readers of its
//! screen.

use std::ops::ControlFlow;

use keepdeck_vt::{Cell, LineNo, Palette, Setup, Toward, VtEmulator};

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
/// opens or closes.
pub fn feed(em: &mut VtEmulator, mut bytes: &[u8]) {
    while !bytes.is_empty() {
        let taken = em.process(bytes).unwrap_or(bytes.len());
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

/// Every held line's number and text, oldest first, trailing spaces cut.
pub fn held_lines(em: &mut VtEmulator) -> Vec<(u64, String)> {
    let mut lines = Vec::new();
    em.scan(LineNo(0), Toward::Newer, |line, text| {
        lines.push((line.0, text.text().trim_end().to_string()));
        ControlFlow::Continue(())
    });
    lines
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

pub use crate::keys_rows::{bytes, fixture_rows, flag, text, unhex};

/// The header of a conformance table: what it was generated from.
pub fn fixture_header(json: &str) -> serde_json::Value {
    crate::keys_rows::fixture_part(json, "header")
}

/// A fixture field read as a whole number.
pub fn number(value: &serde_json::Value) -> usize {
    let n = value
        .as_u64()
        .unwrap_or_else(|| panic!("a number: {value}"));
    usize::try_from(n).expect("fits")
}
