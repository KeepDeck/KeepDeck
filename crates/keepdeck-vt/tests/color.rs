//! The colours the screen shows: the palette's sixteen, then the xterm
//! standard's cube and grey ramp.

use keepdeck_vt::{Palette, Setup, VtEmulator};

#[test]
fn indexed_colours_are_the_palette_then_the_cube_and_the_grey_ramp() {
    let mut ansi = [[0; 3]; 16];
    ansi[1] = [1, 2, 3];
    ansi[15] = [4, 5, 6];
    let em = VtEmulator::new(Setup {
        cols: 4,
        rows: 2,
        scrollback: 0,
        palette: Palette {
            foreground: [7, 8, 9],
            background: [10, 11, 12],
            cursor: [13, 14, 15],
            ansi,
        },
        new_line_mode: false,
        cursor_blink: true,
    });
    let colors = em.view().colors();
    assert_eq!(colors.foreground(), [7, 8, 9]);
    assert_eq!(colors.background(), [10, 11, 12]);
    assert_eq!(colors.cursor(), [13, 14, 15]);
    assert_eq!(colors.indexed(1), [1, 2, 3]);
    assert_eq!(colors.indexed(15), [4, 5, 6]);
    assert_eq!(colors.indexed(16), [0, 0, 0]);
    assert_eq!(colors.indexed(21), [0, 0, 255]);
    assert_eq!(colors.indexed(196), [255, 0, 0]);
    assert_eq!(colors.indexed(231), [255, 255, 255]);
    assert_eq!(colors.indexed(232), [8, 8, 8]);
    assert_eq!(colors.indexed(255), [238, 238, 238]);
}
