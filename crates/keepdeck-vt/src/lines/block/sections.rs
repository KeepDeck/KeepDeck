use super::super::numbers::read_u32;
use super::super::style::check_style;
use super::{Sections, ENDS_LINE_LEN};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SectionError {
    Length,
    Lines,
    Palette,
    Ends,
    Text,
    Style,
}

pub(crate) fn check_sections(body: &[u8], lines: usize) -> Result<(), SectionError> {
    let sections = Sections::of(body).ok_or(SectionError::Length)?;
    if sections.lines == 0 || sections.lines != lines {
        return Err(SectionError::Lines);
    }
    check_palette(&sections)?;
    check_lines(&sections)
}

fn check_palette(sections: &Sections<'_>) -> Result<(), SectionError> {
    if sections.styles == 0 {
        if sections.palette.is_empty() && sections.offsets.is_empty() {
            return Ok(());
        }
        return Err(SectionError::Palette);
    }
    if sections.palette.is_empty() {
        return Err(SectionError::Palette);
    }
    let offsets = sections.offsets.as_chunks::<4>().0;
    let mut previous = None;
    for offset in offsets {
        let offset = read_u32(offset.as_slice(), 0).map_err(|_| SectionError::Palette)?;
        if previous.map_or(offset != 0, |previous| offset <= previous) {
            return Err(SectionError::Palette);
        }
        if usize::try_from(offset).map_err(|_| SectionError::Palette)? >= sections.palette.len() {
            return Err(SectionError::Palette);
        }
        previous = Some(offset);
    }
    if previous.is_none() {
        return Err(SectionError::Palette);
    }
    for (index, offset) in offsets.iter().enumerate() {
        let start = read_u32(offset.as_slice(), 0).map_err(|_| SectionError::Palette)?;
        let start = usize::try_from(start).map_err(|_| SectionError::Palette)?;
        let end = match offsets.get(index + 1) {
            Some(next) => {
                let next = read_u32(next.as_slice(), 0).map_err(|_| SectionError::Palette)?;
                usize::try_from(next).map_err(|_| SectionError::Palette)?
            }
            None => sections.palette.len(),
        };
        let style = sections
            .palette
            .get(start..end)
            .ok_or(SectionError::Palette)?;
        check_style(style).map_err(|_| SectionError::Style)?;
    }
    Ok(())
}

fn check_lines(sections: &Sections<'_>) -> Result<(), SectionError> {
    let mut text_at = 0;
    let mut runs_at = 0;
    let mut layout_at = 0;
    for ends in sections.ends.as_chunks::<ENDS_LINE_LEN>().0 {
        let ends = ends.as_slice();
        let text_end = read_u32(ends, 0).map_err(|_| SectionError::Ends)?;
        let runs_end = read_u32(ends, 4).map_err(|_| SectionError::Ends)?;
        let layout_end = read_u32(ends, 8).map_err(|_| SectionError::Ends)?;
        let text_end = usize::try_from(text_end).map_err(|_| SectionError::Ends)?;
        let runs_end = usize::try_from(runs_end).map_err(|_| SectionError::Ends)?;
        let layout_end = usize::try_from(layout_end).map_err(|_| SectionError::Ends)?;
        if text_end < text_at
            || text_end > sections.text.len()
            || runs_end < runs_at
            || runs_end > sections.runs.len()
            || layout_end < layout_at
            || layout_end > sections.layout.len()
        {
            return Err(SectionError::Ends);
        }
        let line = sections
            .text
            .get(text_at..text_end)
            .ok_or(SectionError::Ends)?;
        std::str::from_utf8(line).map_err(|_| SectionError::Text)?;
        text_at = text_end;
        runs_at = runs_end;
        layout_at = layout_end;
    }
    if (text_at, runs_at, layout_at)
        != (
            sections.text.len(),
            sections.runs.len(),
            sections.layout.len(),
        )
    {
        return Err(SectionError::Ends);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
