//! A VT screen fed real bytes, for the tests of the rules that read one.

use std::sync::Arc;

use keepdeck_lifecycle_api::SessionId;
use keepdeck_vt::{Palette, RenderView, Setup, VtEmulator};

use super::display::{Drawn, FrameSource};
use super::frame::area::Area;
use super::frame::shown::{self, Outcome, Painted, RowSource};
use super::frame::{prepare, Bar, Built, CursorLook, Highlight, Overlay, Shape, Viewport};
use super::layout::{Listed, Measure, ViewId};
use super::metrics::CellMetrics;
use super::selection::Unit;
use super::terminal::Grid;
use super::theme::{Rgba, TerminalTheme};
use super::under::Moment;
use super::views::{self, Effect, Event, Metrics, Views, BLINK};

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
/// rows found and read, and a rectangle of `overlay` laid over them, as the app
/// does it: all it reads is to be there.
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
    let area = area(screen, rows, &whole.rows, overlay.highlights);
    let placement = whole.placement;
    prepare(screen, placement, rows, &whole.rows, theme, overlay, area).finish(&[], theme)
}

/// What the rectangle among `highlights` covers in a view `rows` rows tall, one
/// at least, that shows `shown` of `screen`, as the views tell it.
fn area(
    screen: &RenderView<'_>,
    rows: usize,
    shown: &[RowSource<'_>],
    highlights: &[Highlight],
) -> Option<Area> {
    let none = Views::new(Grid { cols: 1, rows: 1 }, BLINK);
    let measured = views::update(&none, Event::Metrics(METRICS)).state;
    let listed = Listed {
        view: ViewId(1),
        measure: Measure::Rect {
            width: screen.width() as f64 * f64::from(METRICS.cell.width) / METRICS.scale,
            height: rows.max(1) as f64 * f64::from(METRICS.cell.height) / METRICS.scale,
        },
        input: true,
    };
    let laid = views::update(&measured.expect("a cell"), Event::Laid(vec![listed]));
    let mut views = laid.state.expect("a view");
    let mut effects = laid.effects.into_iter();
    let draw = effects.find_map(|effect| match effect {
        Effect::Draw(draw) => Some(draw),
        _ => None,
    });
    let draw = draw.expect("the view's draw");
    let rect = highlights
        .iter()
        .find(|highlight| highlight.shape == Shape::Rect)?;
    let corners = [rect.start, rect.end].map(Unit::at);
    // Its wipes tell one screen from another, and here there is only one.
    let stamp = views.stamp(screen, 0);
    views
        .area_between(draw.view, corners, screen, &stamp, shown)
        .expect("the lines of its corners")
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
            cut_from: (usize::from(cols) < em.view().cols()).then(|| em.view().live()),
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
