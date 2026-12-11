use crate::{Palette, Setup, VtEmulator};

const ALT: &str = "\x1b[?1049h";

fn emulator(cols: usize, rows: usize, scrollback: usize, bytes: &str) -> VtEmulator {
    let mut em = VtEmulator::new(Setup {
        cols,
        rows,
        scrollback,
        palette: Palette {
            foreground: [0; 3],
            background: [0; 3],
            cursor: [0; 3],
            ansi: [[0; 3]; 16],
        },
        new_line_mode: false,
        cursor_blink: true,
    });
    assert_eq!(em.process(bytes.as_bytes()), None, "every byte read");
    em
}

/// The arrows sent, one letter each (`ESC [ A` is `A`); `None` for none.
fn arrows(sent: Option<Vec<u8>>) -> Option<String> {
    let sent = sent?;
    assert!(!sent.is_empty(), "no bytes is None");
    let letters = sent.chunks(3).map(|press| match press {
        [0x1B, b'[', letter] => char::from(*letter),
        _ => panic!("not an arrow press: {press:?}"),
    });
    Some(letters.collect())
}

fn at(col: usize, row: usize) -> String {
    format!("\x1b[{};{}H", row + 1, col + 1)
}

fn moves(em: &VtEmulator, col: usize, row: usize) -> Option<String> {
    arrows(em.move_to_cell(col, row))
}

#[test]
fn main_same_row_counts_columns() {
    let em = emulator(20, 10, 1000, &at(10, 5));
    assert_eq!(moves(&em, 3, 5), Some("D".repeat(7)));
    assert_eq!(moves(&em, 12, 5), Some("CC".to_string()));
    assert_eq!(moves(&em, 10, 5), None);
}

#[test]
fn main_other_row_counts_through_row_ends() {
    let em = emulator(20, 10, 1000, &at(10, 5));
    // 20 - 3, one whole row, the wrap, and x - 1 (xterm's count).
    assert_eq!(moves(&em, 3, 2), Some("D".repeat(67)));
    assert_eq!(moves(&em, 3, 7), Some("C".repeat(33)));
}

#[test]
fn alt_same_row_to_the_left_sends_nothing() {
    let em = emulator(20, 10, 1000, &format!("{ALT}{}", at(10, 5)));
    assert_eq!(moves(&em, 3, 5), None);
    assert_eq!(moves(&em, 12, 5), Some("CC".to_string()));
}

#[test]
fn alt_down_then_left_sends_only_rows() {
    let em = emulator(20, 10, 1000, &format!("{ALT}{}", at(10, 5)));
    assert_eq!(moves(&em, 3, 7), Some("BB".to_string()));
}

#[test]
fn alt_up_counts_cells_of_the_target_row() {
    let em = emulator(20, 10, 1000, &format!("{ALT}{}", at(2, 5)));
    assert_eq!(moves(&em, 8, 4), Some(format!("A{}", "C".repeat(6))));
}

#[test]
fn wrapped_rows_are_not_counted_as_rows() {
    // One line over rows 0–2, the cursor at its end; rows 3 and 4 below.
    let em = emulator(10, 5, 0, &format!("{ALT}{}", "a".repeat(25)));
    let sent = moves(&em, 0, 4).expect("arrows");
    assert_eq!(
        sent.matches('B').count(),
        2,
        "two lines down, not four rows: {sent}"
    );
}

#[test]
fn decckm_uses_ss3() {
    let em = emulator(20, 10, 1000, &format!("{ALT}\x1b[?1h{}", at(10, 5)));
    assert_eq!(em.move_to_cell(12, 5), Some(b"\x1bOC\x1bOC".to_vec()));
    assert_eq!(em.move_to_cell(10, 4), Some(b"\x1bOA".to_vec()));
}

#[test]
fn zero_scrollback_main_walks_like_alt() {
    let em = emulator(20, 10, 0, &at(10, 5));
    assert_eq!(moves(&em, 3, 7), Some("BB".to_string()));
    assert_eq!(moves(&em, 3, 5), None);
}

#[test]
fn a_walk_that_never_ends_sends_nothing() {
    // A line over rows 0 and 1, the cursor on row 1: a click above it, to
    // the right, walks forward to a cell behind it. xterm loops for ever.
    let em = emulator(10, 5, 0, &format!("{ALT}{}", "a".repeat(15)));
    assert_eq!(moves(&em, 7, 0), None);
}

#[test]
fn a_line_whose_head_scrolled_off_starts_at_the_first_row() {
    // The screen scrolled inside a wrapped line: its head left, and row 0,
    // where its rest stands, starts a line of its own. The walk starts
    // there, at the cursor's column, and reads no row above the screen.
    let em = emulator(10, 4, 0, &format!("{ALT}{}\r\nb", "a".repeat(35)));
    let view = em.view();
    assert!(!view.row(view.visible_start()).wrapped());
    // One line up, then row 0 from column 1 (9 cells) and row 1 (5 cells)
    // forward.
    assert_eq!(moves(&em, 5, 1), Some(format!("A{}", "C".repeat(14))));
}

#[test]
fn target_is_clamped_to_the_screen() {
    let em = emulator(20, 10, 1000, &at(10, 5));
    assert_eq!(moves(&em, 50, 5), moves(&em, 19, 5));
    assert_eq!(moves(&em, 3, 99), moves(&em, 3, 9));
}

#[test]
fn wide_character_counts_one_unit() {
    let em = emulator(10, 5, 0, &format!("{ALT}{}漢漢x{}", at(0, 2), at(0, 3)));
    // 漢 漢 x and a blank: four units over six columns.
    assert_eq!(moves(&em, 6, 2), Some(format!("A{}", "C".repeat(4))));
}

#[test]
fn astral_character_counts_two_units() {
    let em = emulator(
        10,
        5,
        0,
        &format!("{ALT}{}\u{1D400}\u{1D400}x{}", at(0, 2), at(0, 3)),
    );
    assert_eq!(moves(&em, 4, 2), Some(format!("A{}", "C".repeat(6))));
}

#[test]
fn cluster_counts_each_code_point() {
    let em = emulator(10, 5, 0, &format!("{ALT}{}e\u{301}x{}", at(0, 2), at(0, 3)));
    assert_eq!(moves(&em, 3, 2), Some(format!("A{}", "C".repeat(4))));
}

#[test]
fn move_to_cell_changes_nothing() {
    let mut em = emulator(10, 5, 0, &format!("{ALT}abc\x1b[6n{}", at(5, 3)));
    let _ = em.take_changes();
    let replies = em.take_responses();
    assert!(!replies.is_empty());
    let cursor = em.view().cursor();
    assert!(em.move_to_cell(0, 0).is_some());
    assert_eq!(em.view().cursor(), cursor);
    assert!(em.take_responses().is_empty());
    let changes = em.take_changes();
    assert!(!changes.all && changes.lines.is_empty());
}
