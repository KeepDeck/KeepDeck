use std::sync::Arc;

use super::numbers::{put_varint, read_varint, NumberError};
use crate::{Cell, CellFlags, TermColor};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum StyleError {
    Short,
    Color,
    Flags,
    Underline,
    LinkNumber(NumberError),
    LinkTooLong,
    LinkUtf8,
    Extra,
}

struct ParsedStyle<'a> {
    fg: TermColor,
    bg: TermColor,
    flags: CellFlags,
    underline: Option<TermColor>,
    link: Option<&'a str>,
}

fn put_color(out: &mut Vec<u8>, color: TermColor) {
    match color {
        TermColor::Default => out.push(0),
        TermColor::Indexed(index) => out.extend_from_slice(&[1, index]),
        TermColor::Rgb { r, g, b } => out.extend_from_slice(&[2, r, g, b]),
    }
}

#[cfg(test)]
mod counters {
    use std::cell::Cell;

    thread_local! {
        static PUT_STYLES: Cell<usize> = const { Cell::new(0) };
    }

    pub(super) fn enter_put_style() {
        PUT_STYLES.with(|count| count.set(count.get() + 1));
    }

    pub(super) fn put_style_count() -> usize {
        PUT_STYLES.with(|count| count.get())
    }
}

pub(super) fn put_style(out: &mut Vec<u8>, cell: &Cell) {
    #[cfg(test)]
    counters::enter_put_style();
    put_color(out, cell.fg());
    put_color(out, cell.bg());
    out.extend_from_slice(&cell.flags().style_bits().to_le_bytes());
    match cell.underline_color() {
        None => out.push(0),
        Some(color) => {
            out.push(1);
            put_color(out, color);
        }
    }
    match cell.hyperlink() {
        None => put_varint(out, 0),
        Some(link) => {
            put_varint(out, link.len() as u64 + 1);
            out.extend_from_slice(link.as_bytes());
        }
    }
}

#[cfg(test)]
pub(super) fn put_style_count() -> usize {
    counters::put_style_count()
}

fn parse_color(bytes: &[u8], at: &mut usize) -> Result<TermColor, StyleError> {
    let tag = *bytes.get(*at).ok_or(StyleError::Short)?;
    *at = at.checked_add(1).ok_or(StyleError::Short)?;
    match tag {
        0 => Ok(TermColor::Default),
        1 => {
            let index = *bytes.get(*at).ok_or(StyleError::Short)?;
            *at = at.checked_add(1).ok_or(StyleError::Short)?;
            Ok(TermColor::Indexed(index))
        }
        2 => {
            let end = at.checked_add(3).ok_or(StyleError::Short)?;
            let rgb = bytes.get(*at..end).ok_or(StyleError::Short)?;
            *at = end;
            Ok(TermColor::Rgb {
                r: rgb[0],
                g: rgb[1],
                b: rgb[2],
            })
        }
        _ => Err(StyleError::Color),
    }
}

fn parse_style(bytes: &[u8]) -> Result<ParsedStyle<'_>, StyleError> {
    let mut at = 0;
    let fg = parse_color(bytes, &mut at)?;
    let bg = parse_color(bytes, &mut at)?;
    let end = at.checked_add(2).ok_or(StyleError::Short)?;
    let flag_bytes = bytes.get(at..end).ok_or(StyleError::Short)?;
    let flags = CellFlags::from_style_bits(u16::from_le_bytes([flag_bytes[0], flag_bytes[1]]))
        .ok_or(StyleError::Flags)?;
    at = end;
    let tag = *bytes.get(at).ok_or(StyleError::Short)?;
    at = at.checked_add(1).ok_or(StyleError::Short)?;
    let underline = match tag {
        0 => None,
        1 => Some(parse_color(bytes, &mut at)?),
        _ => return Err(StyleError::Underline),
    };
    let len = read_varint(bytes, &mut at).map_err(StyleError::LinkNumber)?;
    let link = if len == 0 {
        None
    } else {
        let payload = usize::try_from(len - 1).map_err(|_| StyleError::LinkTooLong)?;
        let end = at.checked_add(payload).ok_or(StyleError::LinkTooLong)?;
        let slice = bytes.get(at..end).ok_or(StyleError::LinkTooLong)?;
        let link = std::str::from_utf8(slice).map_err(|_| StyleError::LinkUtf8)?;
        at = end;
        Some(link)
    };
    if at != bytes.len() {
        return Err(StyleError::Extra);
    }
    Ok(ParsedStyle {
        fg,
        bg,
        flags,
        underline,
        link,
    })
}

pub(super) fn check_style(bytes: &[u8]) -> Result<(), StyleError> {
    parse_style(bytes).map(|_| ())
}

pub(super) fn style_cell(bytes: &[u8]) -> Cell {
    let style = parse_style(bytes).expect("a verified style is whole");
    let link: Option<Arc<str>> = style.link.map(Arc::from);
    Cell::new(
        Cell::EMPTY,
        style.fg,
        style.bg,
        style.flags,
        style.underline,
        link,
    )
}

#[cfg(test)]
mod tests;
