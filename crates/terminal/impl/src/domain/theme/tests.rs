use super::{Rgba, TerminalTheme};

fn colour(n: u8) -> Rgba {
    Rgba {
        r: n,
        g: n + 1,
        b: n + 2,
        a: 100,
    }
}

#[test]
fn palette_takes_theme_colours() {
    let theme = TerminalTheme {
        foreground: colour(10),
        background: colour(20),
        cursor: colour(30),
        cursor_text: colour(40),
        selection: colour(50),
        ansi: std::array::from_fn(|i| colour(100 + i as u8 * 3)),
    };
    let palette = theme.palette();
    assert_eq!(palette.foreground, [10, 11, 12]);
    assert_eq!(palette.background, [20, 21, 22]);
    assert_eq!(palette.cursor, [30, 31, 32]);
    assert_eq!(palette.ansi[0], [100, 101, 102]);
    assert_eq!(palette.ansi[15], [145, 146, 147]);
}
