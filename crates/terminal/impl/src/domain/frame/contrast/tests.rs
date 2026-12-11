//! Text kept readable on what it is drawn on: what reads stays, what is too
//! close moves the least way to the pole farther from it.

use super::*;

const fn rgb(r: u8, g: u8, b: u8) -> Rgba {
    Rgba { r, g, b, a: 255 }
}

/// A light cursor and a dark one, as a theme draws them.
const LIGHT: Rgba = rgb(236, 236, 239);
const DARK: Rgba = rgb(18, 18, 20);

/// Whether `moved` is `from` moved toward `pole` the least way that reads
/// on `ground`: on that way, reading there, and not a hundredth before.
fn moved_the_least_way(from: Rgba, pole: Rgba, moved: Rgba, ground: Rgba) -> bool {
    let Some(hundredths) = (1..=100).find(|&h| mix(from, pole, h, 100) == moved) else {
        return false;
    };
    reads(moved, ground) && !reads(mix(from, pole, hundredths - 1, 100), ground)
}

#[test]
fn a_colour_that_reads_stays_itself() {
    assert_eq!(readable(DARK, LIGHT), DARK, "dark on a light cursor");
    assert_eq!(
        readable(rgb(212, 212, 216), DARK),
        rgb(212, 212, 216),
        "light on a dark cursor"
    );
    // The lightest grey that reads on white, by WCAG: 4.54 to 1.
    assert_eq!(readable(rgb(118, 118, 118), WHITE), rgb(118, 118, 118));
}

#[test]
fn a_colour_too_close_to_a_light_cursor_darkens_until_it_reads() {
    for (text, ground) in [
        (rgb(212, 212, 216), LIGHT),
        // The darkest grey that does not read on white: 4.48 to 1.
        (rgb(119, 119, 119), WHITE),
    ] {
        let moved = readable(text, ground);
        assert!(
            moved_the_least_way(text, BLACK, moved, ground),
            "{text:?} on {ground:?} became {moved:?}"
        );
    }
}

#[test]
fn a_colour_too_close_to_a_dark_cursor_lightens_until_it_reads() {
    // Mid grey stands farther from black than from white on its own; on
    // the dark cursor it must lighten all the same.
    for text in [rgb(40, 40, 44), DARK, rgb(120, 120, 120)] {
        let moved = readable(text, DARK);
        assert!(
            moved_the_least_way(text, WHITE, moved, DARK),
            "{text:?} became {moved:?}"
        );
    }
}

#[test]
fn a_faint_colour_reads_as_it_shows_on_the_cursor() {
    // Half see-through black shows mid grey on white: too close.
    let faint = Rgba { a: 128, ..BLACK };
    let shown = mix(WHITE, BLACK, 128, 255);
    let moved = readable(faint, WHITE);
    assert!(moved_the_least_way(shown, BLACK, moved, WHITE), "{moved:?}");
    // Barely see-through, it reads, and is drawn as it was.
    let dim = Rgba { a: 200, ..BLACK };
    assert_eq!(readable(dim, WHITE), dim);
}
