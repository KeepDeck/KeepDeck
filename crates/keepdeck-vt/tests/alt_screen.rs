//! The alternate screen (`BufferSet`): its own rows and cursor, filled on
//! entry, cleared on leaving, never in the history.

use keepdeck_vt::LineNo;

use crate::support::{cursor, emulator, feed, row_text, screen, screen_text};

#[test]
fn alt_screen_swap_preserves_main() {
    let em = screen(6, 2, 0, b"main\x1b[?1049halt\x1b[?1049l");
    assert_eq!(row_text(&em, 0), "main");
    assert!(!em.modes().alt_screen);
}

#[test]
fn alt_screen_output_never_reaches_history() {
    let mut em = screen(4, 3, 10, b"a\r\nb\r\nc\r\nd");
    let (held, first) = (em.view().held(), em.view().first());
    feed(&mut em, b"\x1b[?1049h");
    for _ in 0..500 {
        feed(&mut em, b"x\r\n");
    }
    assert_eq!(
        em.view().held(),
        3,
        "the alternate screen holds its rows alone"
    );
    feed(&mut em, b"\x1b[?1049l");
    assert_eq!((em.view().held(), em.view().first()), (held, first));
}

#[test]
fn entering_alt_copies_cursor_and_clears_alt() {
    let mut em = screen(6, 3, 0, b"abc\r\nde");
    feed(&mut em, b"\x1b[?47h");
    assert_eq!(cursor(&em), (1, 2));
    assert_eq!(screen_text(&em), ["", "", ""]);
}

#[test]
fn leaving_alt_copies_cursor_back_and_clears_alt() {
    let mut em = screen(6, 3, 0, b"\x1b[?47hxyz\x1b[3;4H\x1b[?47l");
    assert_eq!(cursor(&em), (2, 3));
    feed(&mut em, b"\x1b[?47h");
    assert_eq!(screen_text(&em), ["", "", ""]);
}

#[test]
fn leaving_alt_resets_its_region_and_tabs() {
    let mut em = screen(10, 3, 0, b"\x1b[?47h\x1b[2;3r\x1b[3g\x1b[?47l\x1b[?47h");
    feed(&mut em, b"\tx");
    assert_eq!(cursor(&em), (0, 9), "the stop at 8 is back");
    feed(&mut em, b"\x1b[3;1H\n");
    assert_eq!(screen_text(&em), ["", "", ""], "the full screen scrolled");
}

#[test]
fn mode_1049_saves_and_restores_main_cursor() {
    let em = screen(6, 3, 0, b"\x1b[2;3H\x1b[?1049h\x1b[H\x1b[?1049l");
    assert_eq!(cursor(&em), (1, 2));
}

#[test]
fn nested_1049_set_saves_on_alt() {
    let em = screen(
        6,
        3,
        0,
        b"\x1b[2;2H\x1b[?1049h\x1b[3;3H\x1b[?1049h\x1b[H\x1b[?1049l",
    );
    assert_eq!(cursor(&em), (1, 1), "main's own save is restored");
}

#[test]
fn mode_47_and_1047_do_not_save_cursor() {
    for mode in ["47", "1047"] {
        let em = screen(
            6,
            3,
            0,
            format!("\x1b[2;2H\x1b[?{mode}h\x1b[3;4H\x1b[?{mode}l").as_bytes(),
        );
        assert_eq!(cursor(&em), (2, 3), "?{mode}");
    }
}

#[test]
fn entering_alt_twice_keeps_alt_content() {
    let em = screen(6, 3, 0, b"\x1b[?47hx\x1b[?47h");
    assert_eq!(row_text(&em, 0), "x");
}

#[test]
fn alt_line_numbers_sit_on_main_screen_lines() {
    let mut em = emulator(4, 2, 5);
    feed(&mut em, b"1\r\n2\r\n3\r\n4");
    assert_eq!(em.view().first(), LineNo(0));
    feed(&mut em, b"\x1b[?1049h");
    assert_eq!(em.view().first(), LineNo(2));
}
