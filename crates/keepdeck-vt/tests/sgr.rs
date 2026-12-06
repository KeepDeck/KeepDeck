//! SGR (`charAttributes`, `_extractColor`, `_processUnderline`) and what a
//! cell takes from the pen.

use keepdeck_vt::{Cell, TermColor, UnderlineStyle};

use crate::support::{cell, screen};

/// The first cell after `sgr` and an `x`.
fn styled(sgr: &str) -> Cell {
    cell(&screen(10, 2, 0, format!("\x1b[{sgr}mx").as_bytes()), 0, 0)
}

fn rgb(r: u8, g: u8, b: u8) -> TermColor {
    TermColor::Rgb { r, g, b }
}

#[test]
fn sgr_colours_propagate_to_cells() {
    let x = styled("31;102");
    assert_eq!(x.fg(), TermColor::Indexed(1));
    assert_eq!(x.bg(), TermColor::Indexed(10));
    let x = styled("31;39;49");
    assert_eq!((x.fg(), x.bg()), (TermColor::Default, TermColor::Default));
}

#[test]
fn semicolon_truecolor_sets_rgb() {
    assert_eq!(styled("38;2;1;2;3").fg(), rgb(1, 2, 3));
    assert_eq!(styled("48;5;200").bg(), TermColor::Indexed(200));
}

#[test]
fn colon_truecolor_with_empty_colorspace_sets_rgb() {
    assert_eq!(styled("38:2::1:2:3").fg(), rgb(1, 2, 3));
}

#[test]
fn colon_truecolor_with_colorspace_sets_rgb() {
    assert_eq!(styled("38:2:0:1:2:3").fg(), rgb(1, 2, 3));
}

#[test]
fn colon_truecolor_without_colorspace_is_xterms() {
    assert_eq!(styled("38:2:1:2:3").fg(), rgb(2, 3, 0));
}

#[test]
fn truncated_extended_colour_defaults_to_zero() {
    assert_eq!(styled("38;5").fg(), TermColor::Indexed(0));
    assert_eq!(styled("38;2;1").fg(), rgb(1, 0, 0));
}

#[test]
fn sgr_21_is_double_underline() {
    let x = styled("1;21");
    assert_eq!(x.flags().underline_style(), UnderlineStyle::Double);
    assert!(x.flags().bold(), "21 no longer clears bold");
}

#[test]
fn sgr_4_subparams_select_style() {
    for (code, style) in [
        ("4", UnderlineStyle::Single),
        ("4:0", UnderlineStyle::None),
        ("4:1", UnderlineStyle::Single),
        ("4:2", UnderlineStyle::Double),
        ("4:3", UnderlineStyle::Curly),
        ("4:4", UnderlineStyle::Dotted),
        ("4:5", UnderlineStyle::Dashed),
        ("4;24", UnderlineStyle::None),
    ] {
        assert_eq!(styled(code).flags().underline_style(), style, "{code}");
    }
}

#[test]
fn sgr_4_out_of_range_style_is_single() {
    assert_eq!(
        styled("4:6").flags().underline_style(),
        UnderlineStyle::Single
    );
    assert_eq!(
        styled("4:").flags().underline_style(),
        UnderlineStyle::Single
    );
}

#[test]
fn sgr_58_sets_underline_colour_and_59_resets() {
    assert_eq!(
        styled("4;58;5;9").underline_color(),
        Some(TermColor::Indexed(9))
    );
    assert_eq!(
        styled("4;58:2::1:2:3").underline_color(),
        Some(rgb(1, 2, 3))
    );
    assert_eq!(styled("4;58;5;9;59").underline_color(), None);
}

#[test]
fn sgr_53_and_55_toggle_overline() {
    assert!(styled("53").flags().overline());
    assert!(!styled("53;55").flags().overline());
}

#[test]
fn sgr_6_is_ignored() {
    let x = styled("6");
    assert!(!x.flags().blink());
    assert_eq!(x.flags(), styled("").flags());
}

#[test]
fn sgr_22_clears_bold_and_faint() {
    let x = styled("1;2;22");
    assert!(!x.flags().bold() && !x.flags().faint());
}

#[test]
fn sgr_0_resets_underline_colour() {
    let x = styled("4;58;5;9;0;4");
    assert_eq!(x.underline_color(), None);
    assert_eq!(x.flags().underline_style(), UnderlineStyle::Single);
}

#[test]
fn sgr_0_keeps_hyperlink() {
    let em = screen(10, 2, 0, b"\x1b]8;;https://x.test\x07\x1b[1;0mx");
    assert_eq!(cell(&em, 0, 0).hyperlink(), Some("https://x.test"));
}

#[test]
fn every_flag_reaches_the_cell() {
    let x = styled("1;3;5;7;8;9");
    let flags = x.flags();
    assert!(flags.bold() && flags.italic() && flags.blink());
    assert!(flags.inverse() && flags.hidden() && flags.strike());
}
