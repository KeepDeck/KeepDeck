use super::super::line::{check_layout, check_runs, Encoded, Palette};
use super::super::numbers::read_u32;
use super::super::style::check_style;
use super::super::LineShape;
use super::{Sections, ENDS_LINE_LEN};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SectionError {
    Length,
    Lines,
    Palette,
    Ends,
    Text,
    Style,
    Line(usize),
}

pub(crate) fn check_sections(
    body: &[u8],
    lines: usize,
    shapes: impl Fn(usize) -> Option<LineShape>,
) -> Result<(), SectionError> {
    let sections = Sections::of(body).ok_or(SectionError::Length)?;
    if sections.lines == 0 || sections.lines != lines {
        return Err(SectionError::Lines);
    }
    check_palette(&sections)?;
    walk_lines(&sections, |index, line, styles| {
        let shape = shapes(index).ok_or(SectionError::Line(index))?;
        check_runs(line.runs, shape.cells, styles).map_err(|_| SectionError::Line(index))?;
        check_layout(line, shape, styles).map_err(|_| SectionError::Line(index))
    })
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
    let palette = Palette {
        offsets: sections.offsets,
        bytes: sections.palette,
    };
    for id in 0..sections.styles {
        let id = u32::try_from(id).map_err(|_| SectionError::Palette)?;
        let style = palette.style(id).ok_or(SectionError::Palette)?;
        check_style(style).map_err(|_| SectionError::Style)?;
    }
    Ok(())
}

fn walk_lines<'a>(
    sections: &Sections<'a>,
    mut visit: impl FnMut(usize, Encoded<'a>, usize) -> Result<(), SectionError>,
) -> Result<(), SectionError> {
    let ends = sections.ends;
    let text_all = sections.text;
    let runs_all = sections.runs;
    let layout_all = sections.layout;
    let mut text_at = 0;
    let mut runs_at = 0;
    let mut layout_at = 0;
    for (index, ends) in ends.as_chunks::<ENDS_LINE_LEN>().0.iter().enumerate() {
        let ends = ends.as_slice();
        let text_end = read_u32(ends, 0).map_err(|_| SectionError::Ends)?;
        let runs_end = read_u32(ends, 4).map_err(|_| SectionError::Ends)?;
        let layout_end = read_u32(ends, 8).map_err(|_| SectionError::Ends)?;
        let text_end = usize::try_from(text_end).map_err(|_| SectionError::Ends)?;
        let runs_end = usize::try_from(runs_end).map_err(|_| SectionError::Ends)?;
        let layout_end = usize::try_from(layout_end).map_err(|_| SectionError::Ends)?;
        if text_end < text_at
            || text_end > text_all.len()
            || runs_end < runs_at
            || runs_end > runs_all.len()
            || layout_end < layout_at
            || layout_end > layout_all.len()
        {
            return Err(SectionError::Ends);
        }
        let text_bytes = text_all.get(text_at..text_end).ok_or(SectionError::Ends)?;
        let text = std::str::from_utf8(text_bytes).map_err(|_| SectionError::Text)?;
        let runs = runs_all.get(runs_at..runs_end).ok_or(SectionError::Ends)?;
        let layout = layout_all
            .get(layout_at..layout_end)
            .ok_or(SectionError::Ends)?;
        visit(index, Encoded { text, runs, layout }, sections.styles)?;
        text_at = text_end;
        runs_at = runs_end;
        layout_at = layout_end;
    }
    if (text_at, runs_at, layout_at) != (text_all.len(), runs_all.len(), layout_all.len()) {
        return Err(SectionError::Ends);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
