use super::{Setup, VtEmulator};
use crate::{CellFlags, Palette};

fn emulator(bytes: &[u8]) -> VtEmulator {
    let mut em = VtEmulator::new(Setup {
        cols: 10,
        rows: 3,
        scrollback: 5,
        palette: Palette {
            foreground: [0; 3],
            background: [0; 3],
            cursor: [0; 3],
            ansi: [[0; 3]; 16],
        },
        new_line_mode: false,
        cursor_blink: true,
    });
    assert_eq!(em.process(bytes), None, "every byte read");
    em
}

#[test]
fn join_state_survives_process_calls_and_resets_after_a_csi() {
    let mut em = emulator(b"e");
    assert_eq!(em.state.join, 1);
    let _ = em.process(b"\x1b[m");
    assert_eq!(em.state.join, 0);
}

#[test]
fn decstr_resets_the_saved_cursor_to_the_screen_top() {
    let em = emulator(b"1\r\n2\r\n3\r\n4\x1b[2;3H\x1b7\x1b[!p");
    let saved = em.state.buffers.active().saved;
    assert_eq!((saved.x, saved.row), (0, 0));
}

#[test]
fn ris_keeps_the_cursor_blink() {
    let em = emulator(b"\x1b[?12l\x1bc");
    assert!(!em.state.cursor.blink);
}

#[test]
fn decscusr_sets_blink_by_parity() {
    assert!(emulator(b"\x1b[3 q").state.cursor.blink);
    assert!(!emulator(b"\x1b[4 q").state.cursor.blink);
}

#[test]
fn the_views_cursor_carries_the_blink_the_program_asks_for() {
    let blinks = |bytes: &[u8]| emulator(bytes).view().cursor().blink;
    assert!(blinks(b""), "the setup's, until the program asks");
    assert!(!blinks(b"\x1b[2 q"), "a steady block");
    assert!(blinks(b"\x1b[2 q\x1b[?12h"));
    assert!(!blinks(b"\x1b[?12l"));
}

/// SGR 5/25: a flag only the crate reads.
#[test]
fn sgr_sets_blink() {
    let em = emulator(b"\x1b[5ma\x1b[25mb\x1b[5;0mc");
    let flags = |col: usize| em.view().row(em.view().visible_start()).cells()[col].flags();
    assert!(flags(0).contains(CellFlags::BLINK));
    assert!(!flags(1).contains(CellFlags::BLINK));
    assert_eq!(flags(2), CellFlags::default(), "SGR 0 clears it");
}
