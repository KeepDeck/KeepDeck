//! A VT screen fed real bytes, for the tests of the rules that read one.

use keepdeck_vt::{Palette, Setup, VtEmulator};

/// A screen `cols` × `rows` keeping 1000 rows of history.
pub fn emulator(cols: usize, rows: usize) -> VtEmulator {
    VtEmulator::new(Setup {
        cols,
        rows,
        scrollback: 1000,
        palette: Palette {
            foreground: [255; 3],
            background: [0; 3],
            cursor: [255; 3],
            ansi: [[128; 3]; 16],
        },
        new_line_mode: false,
        cursor_blink: false,
    })
}

/// Gives the emulator every byte, however many it takes a call.
pub fn feed(em: &mut VtEmulator, mut bytes: &[u8]) {
    while !bytes.is_empty() {
        let taken = em.process(bytes).unwrap_or(bytes.len());
        bytes = &bytes[taken..];
    }
}

/// A screen `cols` × `rows` that read `bytes`.
pub fn screen(cols: usize, rows: usize, bytes: &[u8]) -> VtEmulator {
    let mut em = emulator(cols, rows);
    feed(&mut em, bytes);
    em
}
