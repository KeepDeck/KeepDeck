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
        found: colour(60),
        found_current: colour(70),
        scrollbar: colour(80),
        ansi: std::array::from_fn(|i| colour(100 + i as u8 * 3)),
    };
    let palette = theme.palette();
    assert_eq!(palette.foreground, [10, 11, 12]);
    assert_eq!(palette.background, [20, 21, 22]);
    assert_eq!(palette.cursor, [30, 31, 32]);
    assert_eq!(palette.ansi[0], [100, 101, 102]);
    assert_eq!(palette.ansi[15], [145, 146, 147]);
}

#[test]
fn a_theme_reads_as_the_page_writes_it() {
    let rgba = |n: u8| format!(r#"{{"r":{n},"g":{},"b":{},"a":100}}"#, n + 1, n + 2);
    let ansi: Vec<String> = (0..16).map(|i| rgba(100 + i * 3)).collect();
    let wire = format!(
        r#"{{"foreground":{},"background":{},"cursor":{},"cursorText":{},"selection":{},"found":{},"foundCurrent":{},"scrollbar":{},"ansi":[{}]}}"#,
        rgba(10),
        rgba(20),
        rgba(30),
        rgba(40),
        rgba(50),
        rgba(60),
        rgba(70),
        rgba(80),
        ansi.join(",")
    );
    let theme: TerminalTheme = serde_json::from_str(&wire).expect("the page's theme reads");
    assert_eq!(
        theme,
        TerminalTheme {
            foreground: colour(10),
            background: colour(20),
            cursor: colour(30),
            cursor_text: colour(40),
            selection: colour(50),
            found: colour(60),
            found_current: colour(70),
            scrollbar: colour(80),
            ansi: std::array::from_fn(|i| colour(100 + i as u8 * 3)),
        }
    );
}
