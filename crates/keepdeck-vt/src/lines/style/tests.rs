use std::sync::Arc;

use super::{check_style, parse_style, put_style, style_cell, StyleError};
use crate::lines::block::{Builder, Input};
use crate::lines::numbers::NumberError;
use crate::lines::tests::printed;
use crate::{Cell, CellFlags, TermColor, UnderlineStyle};

fn encoded(cell: &Cell) -> Vec<u8> {
    let mut bytes = Vec::new();
    put_style(&mut bytes, cell);
    bytes
}

fn round_trip(cell: &Cell) {
    let bytes = encoded(cell);
    assert_eq!(check_style(&bytes), Ok(()));
    let parsed = parse_style(&bytes).expect("a valid style");
    assert_eq!(parsed.fg, cell.fg());
    assert_eq!(parsed.bg, cell.bg());
    assert_eq!(parsed.flags, cell.flags());
    assert_eq!(parsed.underline, cell.underline_color());
    assert_eq!(parsed.link, cell.hyperlink());
    let read = style_cell(&bytes);
    assert_eq!(read, *cell);
}

#[test]
fn the_encoder_and_parser_share_color_flag_underline_and_link_rules() {
    let mut all_flags = CellFlags::default();
    for flag in [
        CellFlags::BOLD,
        CellFlags::FAINT,
        CellFlags::ITALIC,
        CellFlags::INVERSE,
        CellFlags::STRIKE,
        CellFlags::BLINK,
        CellFlags::HIDDEN,
        CellFlags::OVERLINE,
        CellFlags::PROTECTED,
    ] {
        all_flags.set(flag, true);
    }
    let cells = [
        Cell::new(
            Cell::EMPTY,
            TermColor::Default,
            TermColor::Default,
            CellFlags::default(),
            None,
            None,
        ),
        Cell::new(
            Cell::EMPTY,
            TermColor::Indexed(7),
            TermColor::Rgb { r: 1, g: 2, b: 3 },
            all_flags.with_underline_style(UnderlineStyle::Curly),
            Some(TermColor::Indexed(9)),
            Some(Arc::from("https://example.com/a?b=1")),
        ),
        Cell::new(
            Cell::EMPTY,
            TermColor::Rgb { r: 4, g: 5, b: 6 },
            TermColor::Indexed(200),
            CellFlags::default().with_underline_style(UnderlineStyle::Dotted),
            Some(TermColor::Rgb { r: 7, g: 8, b: 9 }),
            None,
        ),
        Cell::new(
            Cell::EMPTY,
            TermColor::Default,
            TermColor::Default,
            CellFlags::default(),
            None,
            Some(Arc::from("")),
        ),
        Cell::new(
            Cell::EMPTY,
            TermColor::Default,
            TermColor::Default,
            CellFlags::default(),
            None,
            Some(Arc::from("é/例")),
        ),
    ];
    for cell in &cells {
        round_trip(cell);
    }
    for style in [
        UnderlineStyle::None,
        UnderlineStyle::Single,
        UnderlineStyle::Double,
        UnderlineStyle::Curly,
        UnderlineStyle::Dotted,
        UnderlineStyle::Dashed,
    ] {
        let flags = CellFlags::default().with_underline_style(style);
        round_trip(&Cell::new(
            Cell::EMPTY,
            TermColor::Default,
            TermColor::Default,
            flags,
            None,
            None,
        ));
    }
}

#[test]
fn an_empty_palette_passes_from_a_real_block() {
    let mut builder = Builder::default();
    builder.push(Input::Rows(&printed(b"", 20, 40), None));
    let raw = builder.close();
    assert_eq!(
        crate::lines::check_sections(&raw, 1, |_| Some(crate::lines::LineShape {
            cells: 0,
            has_unit: false,
            width: 20,
        })),
        Ok(())
    );
}

#[test]
fn style_parsing_rejects_each_invalid_field_on_a_valid_base() {
    let base = encoded(&Cell::default());
    assert_eq!(base, [0, 0, 0, 0, 0, 0]);

    for tag in [3, 4, 0xff] {
        let mut fg = base.clone();
        fg[0] = tag;
        assert_eq!(check_style(&fg), Err(StyleError::Color));
        let mut bg = base.clone();
        bg[1] = tag;
        assert_eq!(check_style(&bg), Err(StyleError::Color));
    }
    let mut underline = base.clone();
    underline[4] = 2;
    assert_eq!(check_style(&underline), Err(StyleError::Underline));

    let mut underlined = base[..4].to_vec();
    underlined.extend_from_slice(&[1, 3, 0]);
    assert_eq!(check_style(&underlined), Err(StyleError::Color));

    for bits in [
        CellFlags::WIDE,
        CellFlags::SPACER,
        6 << 3,
        7 << 3,
        1 << 14,
        1 << 15,
    ] {
        let mut flags = base.clone();
        flags[2..4].copy_from_slice(&bits.to_le_bytes());
        assert_eq!(
            check_style(&flags),
            Err(StyleError::Flags),
            "flags {bits:#x}"
        );
    }
}

#[test]
fn style_parsing_rejects_short_links_extra_data_and_truncation() {
    let base = encoded(&Cell::default());
    let mut prefix = base[..5].to_vec();
    assert_eq!(check_style(&[]), Err(StyleError::Short));
    for len in 0..5 {
        assert_eq!(
            check_style(&base[..len]),
            Err(StyleError::Short),
            "cut {len}"
        );
    }
    assert_eq!(
        check_style(&base[..5]),
        Err(StyleError::LinkNumber(NumberError::Truncated))
    );

    prefix.push(0x80);
    assert_eq!(
        check_style(&prefix),
        Err(StyleError::LinkNumber(NumberError::Truncated))
    );
    prefix.pop();

    let mut overflow = prefix.clone();
    overflow.extend_from_slice(&[0xff; 9]);
    overflow.push(0x02);
    assert_eq!(
        check_style(&overflow),
        Err(StyleError::LinkNumber(NumberError::Overflow))
    );
    let mut continued = prefix.clone();
    continued.extend_from_slice(&[0xff; 9]);
    continued.push(0x80);
    assert_eq!(
        check_style(&continued),
        Err(StyleError::LinkNumber(NumberError::Overflow))
    );

    let mut too_long = prefix.clone();
    too_long.extend_from_slice(&[3, b'a']);
    assert_eq!(check_style(&too_long), Err(StyleError::LinkTooLong));
    let mut huge = prefix.clone();
    huge.extend_from_slice(&[0xff; 9]);
    huge.push(0x01);
    assert_eq!(check_style(&huge), Err(StyleError::LinkTooLong));

    let mut invalid_utf8 = prefix.clone();
    invalid_utf8.extend_from_slice(&[2, 0xff]);
    assert_eq!(check_style(&invalid_utf8), Err(StyleError::LinkUtf8));

    let mut extra = base.clone();
    extra.push(0);
    assert_eq!(check_style(&extra), Err(StyleError::Extra));
    let mut extra_after_link = prefix.clone();
    extra_after_link.extend_from_slice(&[2, b'a', 0]);
    assert_eq!(check_style(&extra_after_link), Err(StyleError::Extra));

    let mut empty_link = prefix;
    empty_link.push(1);
    assert_eq!(check_style(&empty_link), Ok(()));
    let parsed = parse_style(&empty_link).expect("link code 1");
    assert_eq!(parsed.link, Some(""));
    assert_eq!(style_cell(&empty_link).hyperlink(), Some(""));
}
