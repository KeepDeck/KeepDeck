//! The views of one terminal: which of them show it, where each stands in
//! its history, and when each is drawn. One row per view.
//!
//! - **Shown or hidden.** The page's layout lists the views that show the
//!   terminal ([`Event::Laid`]); a view it no longer lists is hidden and
//!   keeps its place until a new page life forgets it or the terminal is
//!   freed. A view is drawn only while it is shown, so a terminal no view
//!   shows hands out no Frame — its program is still read and answered.
//! - **An open update.** While the terminal holds an update open
//!   ([`Event::Held`]) its screen is half built and its history may be set
//!   aside: no view is drawn, nor seated against it. What moves a view
//!   meanwhile is kept in its row, and the screen's change that shows the
//!   update ([`Event::Changed`]) draws every shown view as it stands then.
//! - **The size.** The terminal takes the size of the view listed first: a
//!   hidden view never sizes it, and it keeps one screen, of that size.
//!   Every view is drawn at its own size: the history laid out at its
//!   width, the screen cut to it.
//! - **The place.** A view follows the newest output, or is pinned to a row
//!   of the history and a part of a row below that row's top
//!   ([`Position`]). Output never moves a pinned view; the person's own
//!   keys and paste bring every view back to the bottom, the deck's text
//!   moves none. Where a view stands is settled against the history in the
//!   step that draws it ([`seat`]), with the content it shows: a row the
//!   history evicted gives way to the oldest one held, and a view whose row
//!   ED3 or RIS wiped goes back to the bottom — unless the program printed
//!   the row again, and then it stays on it.
//! - **The wheel.** A turn is counted in whole lines, the rest carried per
//!   view (xterm's `getLinesScrolled`) — a turn the screen does not read
//!   carries nothing — for the program's report or arrow keys; whether it
//!   goes to the program or scrolls the view — by the turn's points — is
//!   the terminal's screen's to say.
//! - **The glide.** After a gesture a pinned view whose last turn the
//!   screen scrolled glides on — one whose turn went to the program does
//!   not: its segment rides in the view's Frame, which whoever draws cuts
//!   on every display refresh; the machine hears only its start, its halt
//!   and its stop, and then adds the distance it went to the view's
//!   place. Each change of the screen also adds the distance gone by then
//!   and starts the glide anew from there at the speed it has then — the
//!   same glide, as its decay keeps no memory — so the view is seated
//!   against the history where it stands, the line it shows, not where it
//!   started gliding.
//!
//! - **The page keys.** Shift+PageUp and Shift+PageDown page a view by its
//!   rows less one, as xterm does: nothing goes to the program.
//! - **The focus.** The page says which view has the focus. The
//!   terminal's program hears whether any of its views has it — when that
//!   changes ([`Effect::Focused`]). The view with the focus draws the
//!   cursor in the program's shape, blinking every [`BLINK`] — shown anew
//!   when the focus comes, the person writes or composes — and every other
//!   view draws it hollow. Where the text input stands in the view with the
//!   focus — the cursor's cell, after the text an input method composes —
//!   is told when it changes ([`Effect::Caret`]), as the view is drawn;
//!   while the program hides its cursor or its line is not shown, where it
//!   was told last stands.
//! - **Composition.** An input method's text not committed yet is kept in
//!   its view's row and drawn at the cursor; the grid is untouched.
//!
//! Distances are points (the page's CSS px), and a view's place counts
//! down: positive toward newer output. A scroll or a glide speed arrives
//! with the scroll event's sign — positive toward older output — and is
//! turned here, in [`Event::Scrolled`] and [`Event::Glided`] alone. Time is
//! the events' own, on the system's uptime clock; the timers — the glide's
//! stop, the blink — are fired back as events.
//!
//! Room is left in a view's row for its selection, search and link under
//! the pointer, which come with their own events.

#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::time::Duration;

use keepdeck_fsm::{stay, to, Next, Owed};
use keepdeck_vt::{Mods, MouseAction, MouseButton, MouseEvent, RenderView, RowId};

use super::frame::{Caret, CursorLook, Viewport};
use super::gesture::CssPoint;
use super::keys::{Page, Writer};
use super::layout::ViewId;
use super::metrics::CellMetrics;
use super::scroll::{self, offset_at, stops_after, Segment, SCROLL_BOTTOM_EPSILON};
use super::terminal::Grid;

/// The cell of the display the views are shown on, and its scale: what
/// turns points into physical px and rows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Metrics {
    pub cell: CellMetrics,
    pub scale: f64,
}

impl Metrics {
    /// A row's height in points; none for a cell or a scale that measures
    /// nothing.
    pub fn row_pt(&self) -> Option<f64> {
        let row_pt = f64::from(self.cell.height) / self.scale;
        (row_pt > 0.0 && row_pt.is_finite()).then_some(row_pt)
    }
}

/// Where a view stands.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Position {
    /// At the bottom: the newest rows, whatever comes.
    Follow,
    /// Row `top` — a row at the view's width — at the view's top edge,
    /// `into` points of it above the edge (`0 ≤ into <` a row's height), as
    /// the history stood after `wipes` wipes of it.
    Pinned { top: RowId, into: f64, wipes: u64 },
}

/// A glide's or a blink's attempt: what its timer names.
pub use super::attempt::Attempt;

/// How long the cursor of the view with the focus stays shown, and then
/// hidden, as it blinks (xterm's blink interval).
pub const BLINK: Duration = Duration::from_millis(600);

/// One terminal's views.
#[derive(Clone, Debug, PartialEq)]
pub struct Views {
    rows: BTreeMap<ViewId, Row>,
    /// The shown views, in the layout's order; the other rows are hidden.
    listed: Vec<ViewId>,
    /// The terminal's size.
    size: Grid,
    metrics: Option<Metrics>,
    /// The terminal holds an update open: nothing is drawn but by its
    /// screen's change.
    held: bool,
    /// The view with the focus, if one of the terminal's has it.
    focused: Option<ViewId>,
    /// The focused view's cursor blink.
    blink: Blink,
    /// Where the text input stood in a view with the focus, as last told.
    caret: Option<(ViewId, Caret)>,
    /// The last attempt given.
    last: Attempt,
}

/// The cursor's blink: shown or not, and the attempt its timer names.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Blink {
    on: bool,
    attempt: Attempt,
}

/// One view of the terminal.
#[derive(Clone, Debug, PartialEq)]
struct Row {
    /// Its size in cells.
    grid: Grid,
    /// Where it stood when it was last drawn.
    position: Position,
    /// The points it has moved since, down: not seated yet.
    owed: f64,
    /// The part of a line its wheel turns carry, with the turns' sign.
    partial: f64,
    /// The screen said its last wheel turn scrolls it: a turn that went to
    /// the program, or did nothing, leaves no glide to follow it.
    scrolled: bool,
    glide: Option<Glide>,
    /// The text an input method composes in it and has not committed.
    preedit: Option<String>,
}

/// A view's glide: from where the view stands, at `segment`'s speed from
/// its time (points, positive down, `o0` 0).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Glide {
    segment: Segment,
    attempt: Attempt,
}

/// What reaches a terminal's views.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// The page's layout lists these views of the terminal, in its order,
    /// each at its size; every other view is hidden.
    Laid(Vec<(ViewId, Grid)>),
    /// The display's cell and scale.
    Metrics(Metrics),
    /// The terminal's screen changed at `at` — shown whole, an update held
    /// open included: what its views show is drawn anew, a gliding one
    /// from where its glide stands then.
    Changed { at: Duration },
    /// The terminal holds an update open, or holds none any more — the
    /// [`Event::Changed`] that shows it comes next.
    Held(bool),
    /// The gesture scrolls `view` by `by` points (positive toward older
    /// output), the pointer at `point` with `mods` held, at `at`: a turn
    /// for the screen to place.
    Wheel {
        view: ViewId,
        by: f64,
        point: CssPoint,
        mods: Mods,
        at: Duration,
    },
    /// The screen said the turn scrolls `view`: by `by` points, positive
    /// toward older output, at `at`.
    Scrolled { view: ViewId, by: f64, at: Duration },
    /// `view` glides on from `at` at `v` points a second, positive toward
    /// older output — if the screen scrolled it with its last turn.
    Glided { view: ViewId, v: f64, at: Duration },
    /// `view`'s glide stops at `at`.
    Halted { view: ViewId, at: Duration },
    /// A glide's timer: it has stopped by now.
    Stopped { view: ViewId, attempt: Attempt },
    /// Input went to the program.
    Wrote(Writer),
    /// A page key pressed in `view` at `at`: it moves `toward` older output
    /// or newer.
    Page {
        view: ViewId,
        toward: Page,
        at: Duration,
    },
    /// The text an input method composes in `view`; empty: none.
    Preedit { view: ViewId, text: String },
    /// `view` gained the focus, or lost it.
    Focus { view: ViewId, on: bool },
    /// The blink's timer.
    Blinked(Attempt),
    /// `view` was drawn standing at `position`, `used` points of what it
    /// owed seated, the text input at `caret` in it: the answer to its
    /// [`Effect::Draw`], before its next one.
    Seated {
        view: ViewId,
        position: Position,
        used: f64,
        caret: Option<Caret>,
    },
    /// A new page life: its views are its own.
    Forget,
    /// The terminal is freed.
    Free,
}

/// What the views ask, in order.
#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    /// The terminal takes this size; once it has, its screen changed.
    Size(Grid),
    /// Draw a view: seat it ([`seat`]), hand over its Frame, answer
    /// [`Event::Seated`].
    Draw(Draw),
    /// A wheel turn for the terminal's screen to place: `lines` whole lines
    /// at `event`, or a scroll of the view by `by` points ([`Event::Scrolled`]
    /// at `at`).
    Turn {
        view: ViewId,
        event: MouseEvent,
        lines: u32,
        by: f64,
        at: Duration,
    },
    /// The view is gone with its terminal: let it go.
    Release(ViewId),
    /// Whether any view of the terminal has the focus changed: its program
    /// hears it.
    Focused(bool),
    /// The text input of the view with the focus stands at `caret` now.
    Caret { view: ViewId, caret: Caret },
}

/// What drawing a view needs: where it stood, the points it has moved
/// since (down), its size in cells — its width the one its rows are laid
/// out at — the display's cell and scale, its glide, how it draws the
/// cursor and the text an input method composes in it.
#[derive(Clone, Debug, PartialEq)]
pub struct Draw {
    pub view: ViewId,
    pub position: Position,
    pub by: f64,
    pub cols: u16,
    pub rows: u16,
    pub metrics: Option<Metrics>,
    pub glide: Option<Segment>,
    pub cursor: CursorLook,
    pub preedit: Option<String>,
}

/// Where a drawn view stands, and the viewport its Frame is built through.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Seated {
    pub position: Position,
    pub viewport: Viewport,
}

/// A cell of the terminal's screen: its column and its row, 0-based.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GridPoint {
    pub col: usize,
    pub row: usize,
}

impl Views {
    /// The views of a terminal of `size`: none yet.
    pub fn new(size: Grid) -> Views {
        Views {
            rows: BTreeMap::new(),
            listed: Vec::new(),
            size,
            metrics: None,
            held: false,
            focused: None,
            blink: Blink {
                on: true,
                attempt: Attempt::default(),
            },
            caret: None,
            last: Attempt::default(),
        }
    }

    /// The draw `view` owes, as it stands.
    fn draw(&self, view: ViewId) -> Option<Effect> {
        let row = self.rows.get(&view)?;
        let cursor = if self.focused == Some(view) {
            CursorLook::Focused { on: self.blink.on }
        } else {
            CursorLook::Unfocused
        };
        Some(Effect::Draw(Draw {
            view,
            position: row.position,
            by: row.owed,
            cols: row.grid.cols,
            rows: row.grid.rows,
            metrics: self.metrics,
            glide: row.glide.map(|glide| glide.segment),
            cursor,
            preedit: row.preedit.clone(),
        }))
    }

    /// The blink started anew, shown: its timer counts from now.
    fn shown_anew(&mut self) {
        self.last = self.last.next();
        self.blink = Blink {
            on: true,
            attempt: self.last,
        };
    }

    fn shown(&self, view: ViewId) -> bool {
        self.listed.contains(&view)
    }

    /// `views` drawn, the shown ones of them, in order — none while the
    /// terminal holds an update open: its screen's change draws them.
    fn drawn(self, views: impl IntoIterator<Item = ViewId>) -> Next<Views, Effect> {
        if self.held {
            return to(self);
        }
        self.drawn_now(views)
    }

    /// `views` drawn, the shown ones of them, in order, whatever is held.
    fn drawn_now(self, views: impl IntoIterator<Item = ViewId>) -> Next<Views, Effect> {
        let draws: Vec<Effect> = views
            .into_iter()
            .filter(|&view| self.shown(view))
            .filter_map(|view| self.draw(view))
            .collect();
        draws.into_iter().fold(to(self), Next::run)
    }

    /// The views with `view`'s row changed by `change`, and `view` drawn —
    /// if it is shown; nothing for a view with no row.
    fn changed(&self, view: ViewId, change: impl FnOnce(&mut Row)) -> Next<Views, Effect> {
        let mut next = self.clone();
        let Some(row) = next.rows.get_mut(&view) else {
            return stay();
        };
        change(row);
        next.drawn([view])
    }
}

impl Row {
    /// A view newly listed at `grid`: at the bottom.
    fn new(grid: Grid) -> Row {
        Row {
            grid,
            position: Position::Follow,
            owed: 0.0,
            partial: 0.0,
            scrolled: false,
            glide: None,
            preedit: None,
        }
    }

    /// The glide, if any, ended at `at` (or where it stops, if sooner): the
    /// distance it went is owed.
    fn fold(&mut self, at: Duration) {
        if let Some(glide) = self.glide.take() {
            self.owed += offset_at(&glide.segment, at) - glide.segment.o0;
        }
    }

    /// The glide, if any, started anew at `at` (not before its start) from
    /// where it stands then, at the speed it has then: the distance it went
    /// is owed, and it goes on along the same curve to the same stop.
    fn rebase(&mut self, at: Duration) {
        if let Some(glide) = &mut self.glide {
            let segment = glide.segment;
            let at = at.max(segment.t0);
            self.owed += offset_at(&segment, at) - segment.o0;
            glide.segment = Segment {
                o0: 0.0,
                v0: scroll::decay(segment.v0, at - segment.t0),
                t0: at,
            };
        }
    }
}

/// What `event` does to a terminal's views, and the effects it asks for, in
/// order. Every effect comes from here; [`work`] owes only timers.
pub fn update(state: &Views, event: Event) -> Next<Views, Effect> {
    match event {
        Event::Laid(listed) => laid(state, &listed),
        Event::Metrics(metrics) if state.metrics == Some(metrics) => stay(),
        Event::Metrics(metrics) => {
            let next = Views {
                metrics: Some(metrics),
                ..state.clone()
            };
            let shown = next.listed.clone();
            next.drawn(shown)
        }
        Event::Changed { at } => {
            let mut next = state.clone();
            for row in next.rows.values_mut() {
                row.rebase(at);
            }
            let shown = next.listed.clone();
            next.drawn_now(shown)
        }
        Event::Held(held) if held == state.held => stay(),
        Event::Held(held) => to(Views {
            held,
            ..state.clone()
        }),
        Event::Wheel {
            view,
            by,
            point,
            mods,
            at,
        } => {
            let (Some(metrics), Some(row)) = (state.metrics, state.rows.get(&view)) else {
                return stay();
            };
            let Some(row_pt) = metrics.row_pt().filter(|_| state.shown(view)) else {
                return stay();
            };
            // A turn the screen does not read carries no part of a line.
            let (lines, partial) = if mods.reads_wheel() {
                scroll::lines(row.partial, by, row_pt)
            } else {
                (0, row.partial)
            };
            let mut next = state.clone();
            if let Some(row) = next.rows.get_mut(&view) {
                row.partial = partial;
                // Until the screen says this turn scrolls it.
                row.scrolled = false;
            }
            let cell = cell_at(point, metrics, state.size);
            let event = MouseEvent {
                col: cell.col,
                row: cell.row,
                x: css_px(point.x),
                y: css_px(point.y),
                button: MouseButton::Wheel,
                action: if by > 0.0 {
                    MouseAction::Up
                } else {
                    MouseAction::Down
                },
                mods,
            };
            to(next).run(Effect::Turn {
                view,
                event,
                lines,
                by,
                at,
            })
        }
        Event::Scrolled { view, by, at } => state.changed(view, |row| {
            row.fold(at);
            row.owed -= by;
            row.scrolled = true;
        }),
        Event::Glided { view, v, at } => {
            let glides = state
                .rows
                .get(&view)
                .is_some_and(|row| row.scrolled && matches!(row.position, Position::Pinned { .. }));
            if !glides {
                // The wheel went to the program, or the view is at the
                // bottom: nothing glides.
                return stay();
            }
            let attempt = state.last.next();
            let mut next = state.clone();
            next.last = attempt;
            next.changed(view, |row| {
                row.fold(at);
                let segment = Segment {
                    o0: 0.0,
                    v0: -v,
                    t0: at,
                };
                row.glide = Some(Glide { segment, attempt });
            })
        }
        Event::Halted { view, at } => match state.rows.get(&view) {
            Some(row) if row.glide.is_some() => state.changed(view, |row| row.fold(at)),
            _ => stay(),
        },
        Event::Stopped { view, attempt } => match state.rows.get(&view).and_then(|row| row.glide) {
            Some(glide) if glide.attempt == attempt => {
                let stop = glide.segment.stops_at();
                state.changed(view, |row| row.fold(stop))
            }
            // A late timer of a glide halted, replaced or dropped.
            _ => stay(),
        },
        Event::Wrote(Writer::Person) => {
            let mut next = state.clone();
            let mut moved = Vec::new();
            // The cursor shows while the person writes.
            if next.focused.is_some() {
                next.shown_anew();
                moved.extend(next.focused);
            }
            for (&view, row) in &mut next.rows {
                if row.position != Position::Follow || row.owed != 0.0 || row.glide.is_some() {
                    moved.push(view);
                }
                row.position = Position::Follow;
                row.owed = 0.0;
                row.glide = None;
            }
            let order: Vec<ViewId> = next
                .listed
                .iter()
                .copied()
                .filter(|view| moved.contains(view))
                .collect();
            next.drawn(order)
        }
        // The deck's text moves no view.
        Event::Wrote(Writer::Deck) => stay(),
        Event::Page { view, toward, at } => {
            let (Some(row_pt), Some(row)) = (
                state.metrics.and_then(|metrics| metrics.row_pt()),
                state.rows.get(&view),
            ) else {
                return stay();
            };
            // Positive toward older output.
            let by = f64::from(row.grid.rows.saturating_sub(1)) * row_pt;
            let by = match toward {
                Page::Up => by,
                Page::Down => -by,
            };
            state.changed(view, |row| {
                row.fold(at);
                row.owed -= by;
            })
        }
        Event::Preedit { view, text } => {
            let mut next = state.clone();
            if next.focused == Some(view) {
                next.shown_anew();
            }
            next.changed(view, |row| row.preedit = (!text.is_empty()).then_some(text))
        }
        Event::Focus { view, on } => {
            let focused = match (on, state.focused) {
                (true, _) => Some(view),
                (false, Some(had)) if had == view => None,
                // A view that lost a focus it did not have.
                (false, had) => had,
            };
            if focused == state.focused {
                return stay();
            }
            // The view that has it now tells where its text input stands
            // as it is drawn, even where it stood when it last had it.
            let mut next = Views {
                focused,
                caret: None,
                ..state.clone()
            };
            if focused.is_some() {
                next.shown_anew();
            }
            let any = focused.is_some();
            let told = if any != state.focused.is_some() {
                Some(Effect::Focused(any))
            } else {
                None
            };
            // The view that had it and the one that has it draw the cursor
            // anew.
            let redrawn = state.focused.into_iter().chain(focused);
            told.into_iter().fold(next.drawn(redrawn), Next::run)
        }
        Event::Blinked(attempt) if attempt != state.blink.attempt => stay(),
        Event::Blinked(_) => {
            let mut next = state.clone();
            next.last = next.last.next();
            next.blink = Blink {
                on: !state.blink.on,
                attempt: next.last,
            };
            let focused = next.focused;
            next.drawn(focused)
        }
        Event::Seated {
            view,
            position,
            used,
            caret,
        } => {
            let mut next = state.clone();
            let Some(row) = next.rows.get_mut(&view) else {
                return stay();
            };
            row.position = position;
            row.owed -= used;
            if position == Position::Follow {
                // The place it glided from is gone: at the bottom, it
                // follows.
                row.glide = None;
            }
            match caret {
                // Where the text input stands, told when it moved — only in
                // the view with the focus, and kept while the cursor is
                // hidden or its line is not shown.
                Some(caret)
                    if state.focused == Some(view) && state.caret != Some((view, caret)) =>
                {
                    next.caret = Some((view, caret));
                    to(next).run(Effect::Caret { view, caret })
                }
                _ => to(next),
            }
        }
        Event::Forget => {
            // The page life its views were of is gone, its focus with it.
            let next = Views {
                rows: BTreeMap::new(),
                listed: Vec::new(),
                focused: None,
                caret: None,
                ..state.clone()
            };
            if state.focused.is_some() {
                to(next).run(Effect::Focused(false))
            } else {
                to(next)
            }
        }
        Event::Free => {
            let released: Vec<Effect> = state.rows.keys().copied().map(Effect::Release).collect();
            let freed = Views {
                rows: BTreeMap::new(),
                listed: Vec::new(),
                ..state.clone()
            };
            released.into_iter().fold(to(freed), Next::run)
        }
    }
}

/// The views `listed` shown, in order — as the routes lay them out, none
/// twice — the others hidden. The first sizes the terminal: at another size
/// than the terminal's, the terminal takes it, and its screen's change
/// draws every shown view. Else each view newly shown or of a new size is
/// drawn.
fn laid(state: &Views, listed: &[(ViewId, Grid)]) -> Next<Views, Effect> {
    let mut next = state.clone();
    let mut order = Vec::new();
    let mut fresh = Vec::new();
    for &(view, grid) in listed {
        order.push(view);
        let row = next.rows.entry(view).or_insert_with(|| Row::new(grid));
        if !state.shown(view) || row.grid != grid {
            fresh.push(view);
        }
        row.grid = grid;
    }
    next.listed = order;
    match next.listed.first().and_then(|first| next.rows.get(first)) {
        Some(first) if first.grid != next.size => {
            let size = first.grid;
            next.size = size;
            to(next).run(Effect::Size(size))
        }
        _ => next.drawn(fresh),
    }
}

/// The timers the views need: each gliding view's stop, and the blink of
/// the view with the focus while it is shown; each named by its attempt,
/// so a late one changes nothing.
pub fn work(state: &Views) -> Owed<Effect, Event> {
    let glides = state
        .rows
        .iter()
        .filter_map(|(&view, row)| row.glide.map(|glide| (view, glide)))
        .fold(Owed::nothing(), |owed, (view, glide)| {
            owed.after(
                stops_after(glide.segment.v0),
                Event::Stopped {
                    view,
                    attempt: glide.attempt,
                },
            )
        });
    match state.focused {
        Some(view) if state.shown(view) => glides.after(BLINK, Event::Blinked(state.blink.attempt)),
        _ => glides,
    }
}

/// Where `draw`'s view stands once what it owes is seated on `screen` — the
/// terminal's screen as a view of `draw`'s width reads it — its history
/// wiped `wipes` times by now, and the viewport it shows through.
///
/// A following view starts from the top of the newest rows its height
/// shows. A pinned view whose row is no longer held lost it to a wipe — and
/// starts there too — or to eviction — and starts at the oldest row held,
/// at its top. Then it moves by what it owes, row by row, no higher than
/// the first row held; at or past the top of the newest rows — or less
/// than [`SCROLL_BOTTOM_EPSILON`] short of it — it follows them. A resize keeps its row: a row of a line that has fewer rows now is
/// that line's last — as a change of the view's own width does. Only a
/// pinned view glides.
pub fn seat(screen: &RenderView<'_>, draw: &Draw, wipes: u64) -> Seated {
    let held = screen.held();
    let rows = usize::from(draw.rows).max(1);
    let bottom = held.saturating_sub(rows);
    let row_pt = draw.metrics.and_then(|metrics| metrics.row_pt());
    let from = match draw.position {
        Position::Follow => (bottom, 0.0),
        Position::Pinned {
            top,
            into,
            wipes: seen,
        } => {
            let index = screen.index_of(top);
            if row_id(screen, index).is_some_and(|id| id.line == top.line) {
                (index, into)
            } else if wipes > seen {
                // ED3 or RIS took its line, and no reprint brought it back.
                (bottom, 0.0)
            } else {
                // Evicted: the oldest row held.
                (0, 0.0)
            }
        }
    };
    let (index, into) = match row_pt {
        Some(row_pt) if draw.by.is_finite() => moved(from.0, from.1, draw.by, row_pt),
        _ => from,
    };
    let at_bottom = match row_pt {
        Some(row_pt) => {
            index as f64 * row_pt + into >= bottom as f64 * row_pt - SCROLL_BOTTOM_EPSILON
        }
        None => index >= bottom,
    };
    let position = (!at_bottom)
        .then(|| row_id(screen, index))
        .flatten()
        .map_or(Position::Follow, |top| Position::Pinned {
            top,
            into,
            wipes,
        });
    Seated {
        position,
        viewport: viewport(position, draw.glide, draw.metrics),
    }
}

/// The id of held row `index`, if it is held.
fn row_id(screen: &RenderView<'_>, index: usize) -> Option<RowId> {
    (index < screen.held())
        .then(|| screen.rows(index..index + 1).next())
        .flatten()
        .map(|row| row.id)
}

/// Row `index`, `into` points down it, moved `by` points over rows of
/// `row_pt`: the row it reaches and how far into it, never above the first.
fn moved(index: usize, into: f64, by: f64, row_pt: f64) -> (usize, f64) {
    let total = index as f64 * row_pt + into + by;
    if total.is_nan() || total <= 0.0 {
        return (0, 0.0);
    }
    // The remainder is exact: never below 0, never a whole row.
    let into = total % row_pt;
    (((total - into) / row_pt).round() as usize, into)
}

/// The viewport a view at `position` shows through: the newest rows when
/// it follows; else from its row, the part of it above the edge in
/// physical px, gliding along `glide` (in px too, to the stop the glide in
/// points has) when it glides and the display's cell is known.
fn viewport(position: Position, glide: Option<Segment>, metrics: Option<Metrics>) -> Viewport {
    let Position::Pinned { top, into, .. } = position else {
        return Viewport::Bottom;
    };
    let Some(metrics) = metrics else {
        return Viewport::At {
            top,
            offset_px: 0.0,
        };
    };
    let offset_px = (into * metrics.scale) as f32;
    match glide {
        Some(segment) => Viewport::Glide {
            top,
            offset_px,
            segment: Segment {
                o0: segment.o0 * metrics.scale,
                v0: segment.v0 * metrics.scale,
                t0: segment.t0,
            },
            stop: segment.stops_at(),
            row_px: f64::from(metrics.cell.height),
        },
        None => Viewport::At { top, offset_px },
    }
}

/// The cell of a screen of `grid` under `point`, the pointer in CSS px from
/// a view's top-left corner, on cells of `metrics`: clamped to the screen.
pub fn cell_at(point: CssPoint, metrics: Metrics, grid: Grid) -> GridPoint {
    let along = |px: f64, cell: u32, cells: u16| {
        let at = (px * metrics.scale / f64::from(cell)).floor();
        // A negative or no number is the first; `as` saturates past the last.
        let at = if at > 0.0 { at as usize } else { 0 };
        at.min(usize::from(cells).saturating_sub(1))
    };
    GridPoint {
        col: along(point.x, metrics.cell.width, grid.cols),
        row: along(point.y, metrics.cell.height, grid.rows),
    }
}

/// A CSS px coordinate as a mouse report carries it: whole, never below 0.
fn css_px(px: f64) -> u32 {
    if px > 0.0 {
        px as u32
    } else {
        0
    }
}
