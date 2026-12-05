//! The rules that turn keepdeck-vt's screen into a Frame, each as xterm.js
//! draws it today: which rows are shown, every cell's text, width, colours and
//! style, the cursor, and the highlights laid over.

use std::iter;

use keepdeck_vt::{xterm_256, Cell, CursorStyle, LineNo, RenderView, TermColor};

use super::{
    CellStyle, CellText, CellWidth, CursorShape, Frame, FrameCell, FrameCursor, FrameRow,
    FrameSpan, Highlight, HighlightKind, Underline, UnderlineStyle, Viewport,
};
use crate::domain::theme::{Rgba, TerminalTheme};

/// The Frame `screen` shows through `viewport`, in `theme`'s colours, with
/// `highlights` laid over. Its rows are numbered as keepdeck-vt numbers the
/// screen's (`screen.first` the first's).
pub fn build(
    screen: RenderView<'_>,
    viewport: Viewport,
    theme: &TerminalTheme,
    highlights: &[Highlight],
) -> Frame {
    let shown = Shown::of(&screen, viewport);
    let cursor = cursor(&screen, &shown, theme);
    let block = cursor.filter(|cursor| cursor.shape == CursorShape::Block);
    let rows: Vec<FrameRow> = screen.rows[shown.start..shown.end]
        .iter()
        .enumerate()
        .map(|(index, row)| FrameRow {
            line: LineNo(screen.first.0 + (shown.start + index) as u64),
            cells: row
                .cells
                .iter()
                .enumerate()
                .map(|(col, cell)| {
                    let under_block = block.is_some_and(|cursor| covers(&cursor, index, col));
                    frame_cell(cell, theme, under_block)
                })
                .collect(),
        })
        .collect();
    let highlights = spans(highlights, &rows, theme);
    Frame {
        rows,
        offset_px: shown.offset_px,
        cursor,
        highlights,
        background: theme.background,
    }
}

/// The screen's rows a Frame shows, `rows[start..end]`, and how far the first
/// is drawn above the pane's top edge.
struct Shown {
    start: usize,
    end: usize,
    offset_px: f32,
}

impl Shown {
    /// `Bottom` shows the screen. `At` shows as many rows from `top`, clamped
    /// to the lines held, and one more when it is drawn a part of a row up and
    /// a row is held below; with none below there is nothing to offset by.
    fn of(screen: &RenderView<'_>, viewport: Viewport) -> Shown {
        let held = screen.rows.len();
        let bottom = screen.visible_start();
        match viewport {
            Viewport::Bottom => Shown {
                start: bottom,
                end: held,
                offset_px: 0.0,
            },
            Viewport::At { top, offset_px } => {
                let start = usize::try_from(top.0.saturating_sub(screen.first.0))
                    .map_or(bottom, |from_first| from_first.min(bottom));
                let end = start + (held - bottom);
                if offset_px > 0.0 && offset_px.is_finite() && end < held {
                    Shown {
                        start,
                        end: end + 1,
                        offset_px,
                    }
                } else {
                    Shown {
                        start,
                        end,
                        offset_px: 0.0,
                    }
                }
            }
        }
    }
}

/// The cursor, when the program shows it (DECTCEM) and its line is shown: on
/// the last column while a wrap is pending, two columns wide on a wide
/// character, in the theme's cursor colour.
fn cursor(screen: &RenderView<'_>, shown: &Shown, theme: &TerminalTheme) -> Option<FrameCursor> {
    let at = screen.visible_start() + screen.cursor.row;
    if !screen.cursor.visible || at < shown.start || at >= shown.end {
        return None;
    }
    let cells = &screen.rows[at].cells;
    let last = cells.len().checked_sub(1)?;
    let col = screen.cursor.col.min(last);
    let columns = if cells[col].flags.wide_char() && col < last {
        2
    } else {
        1
    };
    Some(FrameCursor {
        row: to_u16(at - shown.start),
        col: to_u16(col),
        columns,
        shape: shape(screen.cursor.style),
        color: theme.cursor,
    })
}

/// DECSCUSR's shape; a blinking style draws as its steady one.
fn shape(style: CursorStyle) -> CursorShape {
    match style {
        CursorStyle::BlockSteady | CursorStyle::BlockBlink => CursorShape::Block,
        CursorStyle::UnderlineSteady | CursorStyle::UnderlineBlink => CursorShape::Underline,
        CursorStyle::BeamSteady | CursorStyle::BeamBlink => CursorShape::Beam,
    }
}

/// Whether `cursor` stands on column `col` of frame row `row`.
fn covers(cursor: &FrameCursor, row: usize, col: usize) -> bool {
    let first = usize::from(cursor.col);
    usize::from(cursor.row) == row && col >= first && col < first + usize::from(cursor.columns)
}

/// One cell as it is drawn. Hidden text keeps only its background; a block
/// cursor paints its cell in the cursor's colours; an underline is drawn in
/// the cell's foreground.
fn frame_cell(cell: &Cell, theme: &TerminalTheme, under_block_cursor: bool) -> FrameCell {
    let flags = cell.flags;
    let hidden = flags.hidden();
    let width = if flags.wide_char_spacer() {
        CellWidth::WideTail
    } else if flags.wide_char() {
        CellWidth::Wide
    } else {
        CellWidth::Single
    };
    let text = if hidden || width == CellWidth::WideTail {
        CellText::Blank
    } else {
        text(cell)
    };
    let (fg, bg) = if under_block_cursor {
        (theme.cursor_text, theme.cursor)
    } else {
        colours(cell, theme)
    };
    let underline = if hidden {
        None
    } else if flags.double_underline() {
        Some(UnderlineStyle::Double)
    } else if flags.underline() {
        Some(UnderlineStyle::Single)
    } else {
        None
    };
    FrameCell {
        text,
        width,
        fg,
        bg,
        style: CellStyle {
            bold: flags.bold(),
            italic: flags.italic(),
            strike: flags.strike() && !hidden,
            underline: underline.map(|style| Underline { style, color: fg }),
        },
    }
}

/// A character and its combining marks are one cluster; a space with none is
/// nothing to draw.
fn text(cell: &Cell) -> CellText {
    let marks = cell
        .extra
        .as_deref()
        .map_or(&[][..], |extra| extra.zerowidth.as_slice());
    if !marks.is_empty() {
        CellText::Cluster(iter::once(cell.c).chain(marks.iter().copied()).collect())
    } else if cell.c == ' ' {
        CellText::Blank
    } else {
        CellText::Char(cell.c)
    }
}

/// A cell's foreground and background, in xterm.js's order: inverse swaps the
/// two codes, each keeping its own default; bold then makes the foreground
/// bright when it is one of the eight base colours (`drawBoldTextInBrightColors`),
/// never the background; faint halves the foreground's alpha, rounding up
/// (xterm.js's dim opacity of 0.5).
fn colours(cell: &Cell, theme: &TerminalTheme) -> (Rgba, Rgba) {
    let flags = cell.flags;
    let ((fg, fg_default), (bg, bg_default)) = if flags.inverse() {
        ((cell.bg, theme.background), (cell.fg, theme.foreground))
    } else {
        ((cell.fg, theme.foreground), (cell.bg, theme.background))
    };
    let fg = match fg {
        TermColor::Indexed(index) if flags.bold() && index < 8 => {
            theme.ansi[usize::from(index) + 8]
        }
        color => resolve(color, fg_default, theme),
    };
    let bg = resolve(bg, bg_default, theme);
    let fg = if flags.faint() {
        Rgba {
            a: fg.a.div_ceil(2),
            ..fg
        }
    } else {
        fg
    };
    (fg, bg)
}

/// A colour code in the theme: `Default` is `default`, the sixteen base
/// indexes are the theme's, the rest of the 256 the xterm standard's, and a
/// 24-bit colour itself.
fn resolve(color: TermColor, default: Rgba, theme: &TerminalTheme) -> Rgba {
    let [r, g, b] = match color {
        TermColor::Default => return default,
        TermColor::Indexed(index) => match xterm_256(index) {
            Some(rgb) => rgb,
            None => return theme.ansi[usize::from(index)],
        },
        TermColor::Rgb { r, g, b } => [r, g, b],
    };
    Rgba { r, g, b, a: 255 }
}

/// Each highlight, start and end put in reading order, as one span per frame
/// row it covers, clipped to the row's columns, in the theme's colour for its
/// kind and in the order given; an empty one draws nothing.
fn spans(highlights: &[Highlight], rows: &[FrameRow], theme: &TerminalTheme) -> Vec<FrameSpan> {
    highlights
        .iter()
        .flat_map(|highlight| {
            let start = highlight.start.min(highlight.end);
            let end = highlight.start.max(highlight.end);
            let color = match highlight.kind {
                HighlightKind::Selection => theme.selection,
            };
            rows.iter().enumerate().filter_map(move |(index, row)| {
                if row.line < start.line || row.line > end.line {
                    return None;
                }
                let cols = to_u16(row.cells.len());
                let start_col = if row.line == start.line {
                    start.col.min(cols)
                } else {
                    0
                };
                let end_col = if row.line == end.line {
                    end.col.min(cols)
                } else {
                    cols
                };
                (start_col < end_col).then_some(FrameSpan {
                    row: to_u16(index),
                    start_col,
                    end_col,
                    color,
                })
            })
        })
        .collect()
}

/// A frame row or column as the Frame counts it.
fn to_u16(n: usize) -> u16 {
    u16::try_from(n).unwrap_or(u16::MAX)
}
