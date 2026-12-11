//! The Frames the tests draw, and the text size they draw at.

use keepdeck_terminal::domain::frame::{
    CellStyle, CellText, CellWidth, Frame, FrameBar, FrameCell, FrameRow,
};
use keepdeck_terminal::domain::metrics::TextSize;
use keepdeck_terminal::domain::theme::Rgba;
use keepdeck_vt::{LineNo, RowId};

/// The text size the tests draw at.
pub const TEXT: TextSize = TextSize {
    size: 13.0,
    line_height: 16.0,
};

/// The background of every [`screen`].
pub const BACKGROUND: Rgba = Rgba {
    r: 18,
    g: 18,
    b: 20,
    a: 255,
};

/// `columns` × `rows` cells of `ch`.
pub fn screen(columns: usize, rows: u64, ch: char) -> Frame {
    let background = BACKGROUND;
    let cell = FrameCell {
        text: CellText::Char(ch),
        width: CellWidth::Single,
        fg: Rgba {
            r: 212,
            g: 212,
            b: 216,
            a: 255,
        },
        bg: background,
        style: CellStyle::default(),
    };
    Frame {
        rows: (0..rows)
            .map(|line| FrameRow {
                id: RowId {
                    line: LineNo(line),
                    sub: 0,
                },
                cells: vec![cell.clone(); columns],
            })
            .collect(),
        offset_px: 0.0,
        cursor: None,
        highlights: Vec::new(),
        background,
        glide: None,
        bar: FrameBar::default(),
    }
}
