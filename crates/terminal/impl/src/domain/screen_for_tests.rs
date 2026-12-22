//! A VT screen fed real bytes, for the tests of the rules that read one.

use std::sync::Arc;

use keepdeck_lifecycle_api::SessionId;
use keepdeck_vt::{Palette, RenderView, Setup, VtEmulator};

use super::display::{Drawn, FrameSource};
use super::frame::area::{row_holding, Area, Corner};
use super::frame::shown::{self, Outcome, Painted};
use super::frame::{prepare, Bar, Built, CursorLook, Overlay, Shape, Viewport};
use super::metrics::CellMetrics;
use super::theme::{Rgba, TerminalTheme};
use super::under::Moment;
use super::views::Metrics;

/// A screen `cols` × `rows` keeping 1000 rows of history.
pub fn emulator(cols: usize, rows: usize) -> VtEmulator {
    VtEmulator::new(Setup {
        cols,
        rows,
        scrollback: 1000,
        palette: Palette {
            foreground: [255; 3],
            background: [0; 3],
            cursor: [255; 3],
            ansi: [[128; 3]; 16],
        },
        new_line_mode: false,
        cursor_blink: false,
    })
}

/// Gives the emulator every byte, however many it takes a call.
pub fn feed(em: &mut VtEmulator, mut bytes: &[u8]) {
    while !bytes.is_empty() {
        let taken = em.process(bytes).unwrap_or(bytes.len());
        bytes = &bytes[taken..];
    }
}

/// A screen `cols` × `rows` that read `bytes`.
pub fn screen(cols: usize, rows: usize, bytes: &[u8]) -> VtEmulator {
    let mut em = emulator(cols, rows);
    feed(&mut em, bytes);
    em
}

/// 8 × 10 px cells at 2×: a cell 4 points wide, a row 5 tall.
pub const METRICS: Metrics = Metrics {
    cell: CellMetrics {
        width: 8,
        height: 10,
    },
    scale: 2.0,
};

/// The frame a view `rows` rows tall shows of `screen` through `viewport`, its
/// rows found and read as the app does it: all of them are to be there. A
/// rectangle of `overlay` is laid when both its corners are on them.
pub fn build_frame(
    screen: &RenderView<'_>,
    viewport: Viewport,
    rows: usize,
    theme: &TerminalTheme,
    overlay: &Overlay<'_>,
) -> Built {
    let mut range = match shown::start(screen, viewport, rows) {
        Outcome::Ready(range) => range,
        missed => panic!("{viewport:?} in {rows} rows: {missed:?}"),
    };
    let whole = range
        .read(screen, &Painted::default())
        .expect("every row of the view");
    let mut laid = overlay.highlights.iter();
    let rect = laid.find(|highlight| highlight.shape == Shape::Rect);
    let area = rect.and_then(|rect| {
        let corner = |point| {
            let row = row_holding(&whole.rows, point)?;
            Some(Corner::of(point, row, screen.width()))
        };
        Some(Area::between(corner(rect.start)?, corner(rect.end)?))
    });
    let placement = whole.placement;
    prepare(screen, placement, rows, &whole.rows, theme, overlay, area).finish(&[], theme)
}

/// The frame a view `cols` × `rows` draws of `em` through `viewport`.
pub fn drawn(
    em: &mut VtEmulator,
    cols: u16,
    rows: u16,
    viewport: Viewport,
    metrics: Metrics,
) -> Drawn {
    let grey = Rgba {
        r: 128,
        g: 128,
        b: 128,
        a: 255,
    };
    let theme = TerminalTheme {
        foreground: grey,
        background: grey,
        cursor: grey,
        selection: grey,
        found: grey,
        found_current: grey,
        scrollbar: grey,
        ansi: [grey; 16],
    };
    let overlay = Overlay {
        found: None,
        highlights: &[],
        cursor: CursorLook::Focused { on: true },
        preedit: None,
        bar: Bar::default(),
    };
    let view = em.view_for_step(usize::from(cols));
    let built = build_frame(&view, viewport, usize::from(rows), &theme, &overlay);
    Drawn {
        frame: Arc::new(built.frame),
        source: FrameSource {
            session: SessionId(1),
            revision: 0,
            buffer: 0,
            cols,
            rows,
            metrics: Some(metrics),
        },
    }
}

/// The screen as it was when `drawn` was made of it.
pub fn moment(drawn: &Drawn) -> Moment {
    Moment {
        buffer: drawn.source.buffer,
        revision: drawn.source.revision,
    }
}
