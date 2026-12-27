//! The views of one terminal: which of them show it, where each stands in
//! its history, and when each is drawn. One row per view.
//!
//! - **Shown or hidden.** The page's layout lists the views that show the
//!   terminal ([`Event::Laid`]), each with what its cells are counted from;
//!   the views count each in cells themselves, with the display's cell,
//!   scale and scrollbar track, and anew whenever one of those changes. A
//!   listed view is shown once it holds a whole cell either way; a view
//!   not listed, or listed and holding none — or listed before the display
//!   says its cell — is hidden and keeps its place until the page lets it
//!   go ([`Event::Gone`]) or the terminal is freed. A shown view that comes
//!   to hold no whole cell is let go on the display, which keeps nothing of
//!   it in its hole, and is drawn anew once it holds one again. A view is
//!   drawn only while it is shown, so a terminal no view shows hands out no
//!   Frame — its program is still read and answered.
//! - **An open update.** While the terminal holds an update open
//!   ([`Event::Held`]) its screen is half built and its history may be set
//!   aside: no view is drawn, nor seated against it. What moves a view
//!   meanwhile is kept in its row, and the screen's change that shows the
//!   update ([`Event::Changed`]) draws every shown view as it stands then.
//! - **The size.** The terminal takes the size of the view shown first: a
//!   hidden view never sizes it, and it keeps one screen, which takes that
//!   size together with its program, once the size settles. Every view is
//!   drawn at its own size: the history laid out at its width, the screen
//!   cut to it or with room to spare.
//! - **The place.** A view follows the newest output, or is pinned to a row
//!   of the history and a part of a row below that row's top
//!   ([`Position`]). Output never moves a pinned view; the person's own
//!   keys and paste bring every view back to the bottom, the deck's text
//!   moves none. Where a view stands is settled against the history in the
//!   step that draws it ([`seat`]), with the content it shows: a row the
//!   history evicted gives way to the oldest one held, and a view whose row
//!   ED3 or RIS wiped goes back to the bottom — unless the program printed
//!   the row again, and then it stays on it. A view starts at the bottom of
//!   the alternate screen: its place on the main one, shown or hidden, is
//!   set aside with what it has moved since, and is where it stands again
//!   once the main screen is back.
//! - **The wheel.** A turn is counted in whole lines, the rest carried per
//!   view (xterm's `getLinesScrolled`) — a turn the screen does not read
//!   carries nothing — for the program's report or arrow keys; whether it
//!   goes to the program or scrolls the view — by the turn's points — is
//!   the terminal's screen's to say.
//! - **The glide.** After a gesture a view off the bottom, or leaving it for
//!   a row not found yet, whose last turn the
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
//!   cursor in the program's shape, blinking — shown anew
//!   when the focus comes, the person writes or composes — or, while the
//!   program asks for a steady cursor ([`Event::Blinks`]), always shown,
//!   with no timer; every other view draws it hollow. Where the text input
//!   stands in the view with the focus — the cursor's cell, after the text
//!   an input method composes, whether the program shows its cursor or
//!   hides it — is told when it changes ([`Effect::Caret`]), as the view is
//!   drawn; while the cursor's line is not shown, where it was told last
//!   stands.
//! - **Composition.** An input method's text not committed yet is kept in
//!   its view's row and drawn at the cursor; the grid is untouched.
//! - **Input.** The layout says whether the person's input through a view
//!   reaches the program. Through a view without it, nothing does: a press
//!   or a drag selects as if the program did not hear the mouse, and shows
//!   the pointer so; an Option+click walks no cursor; the wheel never goes
//!   to the program — on the main screen it scrolls the view, on the
//!   alternate one it does nothing; the view draws the focus, but the
//!   program hears only the focus of a view with input — told anew when
//!   the focused view's input changes; nothing is composed in it; and a
//!   key, typed text or a paste of the pasteboard it names is not written
//!   ([`writes`]). The page keys still page it.
//!
//! Distances are points (the page's CSS px), and a view's place counts
//! down: positive toward newer output. A scroll or a glide speed arrives
//! with the scroll event's sign — positive toward older output — and is
//! turned here, in [`Event::Scrolled`] and [`Event::Glided`] alone. Time is
//! the events' own, on the system's uptime clock; the timers — the glide's
//! stop, the blink — are fired back as events.
//!
//! - **The pointer** ([`press`]) selects in a view, or the program hears
//!   it while it tracks the mouse in SGR and Shift is not held; it drags the
//!   scrollbar's thumb, pages from its track, moves the shell's cursor on
//!   an Option+click and shows the link under it underlined — read again
//!   each time the view is drawn anew while the pointer stays still over
//!   it, as its text may have moved, and once for each cell it moves to
//!   ([`over`]). A word or a line it selects that is not in memory is taken
//!   once it is read ([`taking`]), and a click that asks for a link is
//!   answered then too ([`opening`]). Each view keeps its selection, which a
//!   person's input, a switch of the screens and the history's eviction
//!   clear, and tells whether it has one — or one is still read, as a copy
//!   waits for it — and what the pointer shows over it when that changes.
//! - **The scrollbar** follows the display's style: beside the grid,
//!   always shown, or over it, shown while the view scrolls and a second
//!   after, and while the pointer is over it. Its thumb stands where the
//!   view was drawn last.
//! - **The search.** Each view keeps its own ([`super::search`]): the screen's
//!   lines and summaries are read in pages ([`Effect::Page`]) and the history
//!   in chunks toward the oldest line, each told back after whatever waits
//!   ([`Effect::Scan`]), so output and input are read between two of them.
//!   Pages are read while the frame is ready — no update held or a change not
//!   yet drawn — and no chunk is begun while an update is held, but for one
//!   that waited for a record: it is read as the record comes, before another
//!   takes its place. A chunk that stops at a record not in memory has it
//!   read behind all that is shown ([`Effect::ReadCount`]), and the request
//!   is withdrawn once its search, or its reading, is over. A
//!   scanned response that arrives while the frame is unfinished waits in its
//!   view until the next ready frame, and steps wait behind those pages and
//!   each other, kept as what they come to ([`steps`]). Before every change
//!   of the screen its search is told what the history holds now, and its
//!   pages over lines that may read otherwise are asked again, in time for
//!   the change to draw them; the others, and a step on its way, go on. A
//!   page that comes to a record not in memory has it read
//!   ([`Effect::ReadPage`]), one record at a time, and goes on from there
//!   ([`search::Readings`]): while a frame is unfinished the history only,
//!   its answer waiting for the next ready one. The record is read as soon
//!   as what is shown, when the person waits for the hit. A
//!   switch of the screens ends it. A Find that offers the selection waits
//!   until that is read ([`offering`]). Its
//!   hits are drawn under the selection and the link, found as the frame is
//!   read ([`tinting`]); a hit it moves to is
//!   shown where the view is next drawn ([`revealing`]), once its records
//!   are read, unless the person moved the view meanwhile, and the view stays
//!   there, at the bottom too, until the person moves it. What it tells the
//!   page is told when it changes ([`Effect::Found`]).
//! - **The way ahead** ([`ahead`]). A view that moved, or glides, has the
//!   record it comes to next read before its frame needs it, one at a time;
//!   nothing it shows waits for that.
//! - **The wait for a frame** ([`awaited`]). From the first thing missing
//!   for a view's frame to that frame, or until none is to come, it is one
//!   wait, whatever is read and wherever the view is moved meanwhile. One
//!   that lasts is told ([`Effect::Late`]), and so is its end.
//! - **A frame that cannot be read** leaves the last one on screen, and the
//!   view is told so ([`Effect::Unreadable`]) until it shows a frame again or
//!   is hidden, wherever it is moved meanwhile. Nothing is told when no read
//!   failed ([`Event::Dropped`]), nor when only what is laid over the frame
//!   could not be read: the view is drawn without it.
//! - **A place that cannot be reached**, as the record of the hit to go to, or
//!   of the height a thumb's share takes, could not be read, leaves the view
//!   where it stood, and it is told once ([`Effect::Unreached`]): not while it
//!   is told of a frame that cannot be read, nor while a later search still
//!   takes it to a hit.

#[cfg(test)]
mod tests;

mod ahead;
mod awaited;
pub(crate) mod corners;
pub(crate) mod jump;
mod offering;
pub(crate) mod opening;
pub(crate) mod over;
mod press;
pub(crate) mod published;
pub(crate) mod relative;
mod revealing;
pub(crate) mod seating;
mod steps;
pub(crate) mod taking;
pub(crate) mod tinting;

pub(crate) use press::{over_text, reads_text, takes, takes_link};

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use keepdeck_fsm::{stay, to, Next, Owed};
use keepdeck_vt::{
    LineNo, Mods, MouseAction, MouseButton, MouseEvent, Need, RenderView, RowId, Shift, Toward,
};

use super::display::{cell_facts, ScrollerStyle};
use super::frame::{
    self, Bar, Caret, CursorLook, Highlight, HighlightKind, Shape, TextPoint, Thumb, Viewport,
};
use super::gesture::CssPoint;
use super::keys::{Page, Writer};
use super::layout::{Listed, ViewId};
use super::links;
use super::metrics::CellMetrics;
use super::pointer::{Button, Hit, Hover, Pointer, ALT_CLICK, DRAG_TICK};
use super::reads::{Priority, RequestId, Reserve};
use super::scroll::{self, offset_at, stops_after, Segment, SCROLL_BOTTOM_EPSILON};
use super::search::{
    self, Change, Chunk, Finding, Findings, Found, History, Page as SearchPage, PageScanned,
    PageStop, Scanned, Search,
};
use super::selection::{Selection, Unit};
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

    /// A cell's width in points, none as for [`Metrics::row_pt`].
    pub fn cell_pt(&self) -> Option<f64> {
        let cell_pt = f64::from(self.cell.width) / self.scale;
        (cell_pt > 0.0 && cell_pt.is_finite()).then_some(cell_pt)
    }
}

/// Where a view stands.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Position {
    /// At the bottom: the newest rows, whatever comes.
    Follow,
    /// Row `top` — a row at the width the view was seated at — at the view's
    /// top edge, `into` points of it above the edge (`0 ≤ into <` a row's
    /// height), as the history stood after `wipes` wipes of it; `revealed`
    /// while it stands where its search put it to show a hit, and the person
    /// has not moved it since.
    ///
    /// `cell` is the cell of `top`'s line the view stands by: at any width
    /// its top row is the one that holds it, so a change of width alone
    /// leaves it as it was. It is the first cell of the row the view was last
    /// moved to, and none until the frame shown there tells it.
    Pinned {
        top: RowId,
        cell: Option<u32>,
        into: f64,
        wipes: u64,
        revealed: bool,
    },
}

impl Position {
    /// The cell it stands by, if it is told.
    fn anchor(self) -> Option<TextPoint> {
        match self {
            Self::Pinned {
                top,
                cell: Some(col),
                ..
            } => Some(TextPoint {
                line: top.line,
                col,
            }),
            _ => None,
        }
    }

    /// The same place, by the cell its top row starts at when it stands by
    /// none yet: `start` tells it of a row of the frame read there.
    pub(crate) fn told(mut self, start: impl FnOnce(RowId) -> Option<u32>) -> Self {
        if let Self::Pinned { top, cell, .. } = &mut self {
            if cell.is_none() {
                *cell = start(*top);
            }
        }
        self
    }
}

/// A glide's or a blink's attempt: what its timer names.
pub use super::attempt::Attempt;

pub use awaited::{Wait, LATE};

/// How long the cursor of the view with the focus stays shown, and then
/// hidden, as it blinks in the app (xterm's blink interval).
pub const BLINK: Duration = Duration::from_millis(600);

/// How long a scrollbar over the content stays shown after its view
/// scrolled.
pub const FADE: Duration = Duration::from_secs(1);

/// The width, in points, of the strip along a view's right edge over which
/// a scrollbar over the content shows and takes the pointer — the width
/// xterm 5.5 reserves for one beside it.
pub const BAR_ZONE: f64 = 15.0;

/// The least height of a thumb, in points: what a long history leaves to
/// grab.
pub const LEAST_THUMB: f64 = 20.0;

/// One terminal's views.
#[derive(Clone, Debug, PartialEq)]
pub struct Views {
    rows: BTreeMap<ViewId, Row>,
    /// The views the layout listed last, in its order, each with what its
    /// cells are counted from: laid out anew when the facts it is counted
    /// with change.
    laid: Vec<Listed>,
    /// The shown views, in the layout's order; the other rows are hidden.
    listed: Vec<ViewId>,
    /// The size asked of the terminal: its screen's once the size settles.
    size: Grid,
    metrics: Option<Metrics>,
    /// The terminal holds an update open: nothing is drawn but by its
    /// screen's change.
    held: bool,
    /// The view with the focus, if one of the terminal's has it.
    focused: Option<ViewId>,
    /// The focused view's cursor blink.
    blink: Blink,
    /// How long it stays shown, and then hidden.
    phase: Duration,
    /// Where the text input stood in a view with the focus, as last told.
    caret: Option<(ViewId, Caret)>,
    /// How the display shows scrollbars.
    style: ScrollerStyle,
    /// The buffer the screen shows — the alternate one or not — and the
    /// lines it holds as a search reads them, as last told.
    buffer: Option<(bool, History)>,
    /// The screen's change is told ([`Event::Buffer`]) and not drawn yet
    /// ([`Event::Changed`]): what changes meanwhile is drawn by it.
    changing: bool,
    /// Screen transitions since the last suspended row walk.
    geometry: seating::Geometry,
    /// The last attempt given.
    last: Attempt,
    /// The next request for a record the text under a pointer takes: never
    /// the same one twice.
    texts: u64,
    /// The next request for a record ahead of a view, the same way.
    aheads: u64,
    /// The next request for a record a search's count waits for, the same
    /// way.
    counts: u64,
    /// The next request for a record a search's pages wait for, the same way.
    pages: u64,
    /// The mark of the next wait for a frame, the same way.
    waits: u64,
    /// The terminal's screen fell: no frame comes any more.
    fallen: bool,
}

/// The lines of a screen no change of which was told yet: none above its
/// first.
const UNTOLD: History = History {
    first: LineNo(0),
    live: LineNo(0),
    wipes: 0,
    lost: false,
};

/// The cursor's blink, as the program asks.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Blink {
    /// It asks for a steady cursor: always shown, with no timer.
    Steady,
    /// It asks for a blinking one, or asks nothing: shown or not, and the
    /// attempt its timer names.
    Blinking { on: bool, attempt: Attempt },
}

impl Blink {
    /// Whether the cursor shows now.
    fn on(self) -> bool {
        match self {
            Blink::Steady => true,
            Blink::Blinking { on, .. } => on,
        }
    }
}

/// One view of the terminal.
#[derive(Clone, Debug, PartialEq)]
struct Row {
    /// The current seating target, even while its draw is deferred.
    attempt: Attempt,
    /// Only this target's frame read. Its ID belongs to the consumer,
    /// independent of the worker attempt shared by several consumers.
    read: FrameRead,
    tail: Option<seating::Anchor>,
    /// This target was seated again from its anchor after losing the rows
    /// of its frame: once, until it is drawn or gives way to another.
    reseated: bool,
    /// The frame this target has begun to read: it misses a record, or waits
    /// for a held update to be shown.
    gathering: Option<seating::Gathering>,
    /// The frame it last put on screen, while its history rows still read
    /// the same. Shared, as the views' state is cloned at every step.
    published: Option<Arc<published::Published>>,
    /// Direction of the last unseated wheel turn, independent of the
    /// cumulative distance still owed (which can have the opposite sign).
    wheel_up: Option<bool>,
    /// What was asked for ahead of it, the way it moves.
    ahead: Option<ahead::Ahead>,
    /// Its wait for a frame, as long as it lasts.
    awaited: Option<awaited::Awaited>,
    /// The frame it was to show could not be read, and it has shown none
    /// since.
    unreadable: bool,
    /// Its size in cells.
    grid: Grid,
    /// The person's input through it reaches the program, as last laid.
    input: bool,
    /// Where it stood when it was last drawn.
    position: Position,
    /// The points it has moved since, down: not seated yet.
    owed: f64,
    /// Where it stood on the main screen, while the alternate one is shown.
    aside: Option<Aside>,
    /// The part of a line its wheel turns carry, with the turns' sign.
    partial: f64,
    /// The screen said its last wheel turn scrolls it: a turn that went to
    /// the program, or did nothing, leaves no glide to follow it.
    scrolled: bool,
    glide: Option<Glide>,
    /// The text an input method composes in it and has not committed.
    preedit: Option<String>,
    /// Its selection: one with nothing in it still anchors a Shift+click.
    selection: Option<Selection>,
    /// The corners found of its rectangle: neither a new target nor other
    /// colours lose them.
    corners: corners::Corners,
    /// Whether it has something to copy, as last told: a frame drawn may
    /// find a rectangle's columns between two events.
    copyable: bool,
    /// The hits found of its search for the frame it is making.
    tinting: tinting::Tinting,
    /// What of its selection is still read.
    taking: Option<taking::Taking>,
    /// The click on it that waits for its link.
    opening: Option<opening::Opening>,
    /// What the pointer pressed in it and holds.
    press: Option<Press>,
    /// The buttons the program heard pressed in it, until it hears them
    /// released.
    heard: press::Heard,
    /// What the pointer over it shows, as last told.
    hover: Hover,
    /// The link under the pointer as it was read there, underlined: where it
    /// leads and from where to where it goes. Shared, as the views' state is
    /// cloned at every step and an address may be long.
    link: Option<Arc<links::Found>>,
    /// How the reading of that link stands.
    over: over::Over,
    /// The pointer over its text holding nothing, as last told: where what
    /// lies under it is read again when the text moves under it.
    hovering: Option<Pointer>,
    /// Where its thumb stood when it was last drawn.
    thumb: Option<Thumb>,
    /// The pointer is over its scrollbar.
    over_bar: bool,
    /// Its scrollbar over the content shows a while after it scrolled,
    /// until this attempt's timer.
    fade: Option<Attempt>,
    /// Where the thumb was dragged to: where it stands once drawn.
    jump: Option<jump::Intent>,
    /// Its search.
    finding: Option<Finding>,
    /// Its last Find, while it offers the selection and has no query yet.
    offer: Option<Search>,
    /// Its search's Find has not had the screen's lines read yet: nothing
    /// of it is told until they are, so the page never hears of a count
    /// before it.
    answering: bool,
    /// The hit its search moved to: shown once drawn.
    reveal: Option<Reveal>,
    /// A hit it is to show no more, while the search still goes on from it.
    unseen: Option<Unseen>,
    /// Steps asked while its search could take none, applied once it can.
    steps: steps::Steps,
    step_active: bool,
    step_quiet: bool,
    deferred: Option<(Attempt, Scanned)>,
}

/// A hit a view's search moved to, not shown yet.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Reveal {
    hit: search::Hit,
    /// The hit shown last, however many the search moved over since: where it
    /// goes back to if this one cannot be shown. None before the first.
    from: Option<search::Hit>,
    /// It took the place of one not shown yet. Its failure takes the search
    /// back, but does not count to pass it over: the steps after would miss
    /// the one it replaced, never seen.
    replaced: bool,
}

/// What a hit left unshown leaves to the next one its search moves to, asked
/// for before: that one takes its place as if it still waited to be shown.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Unseen {
    /// As [`Reveal::from`].
    from: Option<search::Hit>,
}

/// A view's place on the main screen: where it was last drawn there and the
/// points it had moved since, not seated yet. Nothing on the alternate
/// screen changes it; what became of its line is seen as it is seated again.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Aside {
    position: Position,
    owed: f64,
}

#[derive(Clone, Debug, Default, PartialEq)]
enum FrameRead {
    #[default]
    Idle,
    /// A compatible point on a new target, with no request registered yet.
    Continuing(Arc<seating::Walk>),
    Waiting {
        request: RequestId,
        need: Need,
        /// Where the search for the position goes on. None when the view is
        /// seated and reads its rows: the row's gathering holds that.
        walk: Option<Arc<seating::Walk>>,
        /// What laid over the rows it is for; none for the rows themselves.
        laid: Option<tinting::Laid>,
    },
    /// Keep the last ID so a delayed Waiting cannot reopen a finished read,
    /// and the walk that read was for until the view is seated.
    Loaded {
        request: RequestId,
        walk: Option<Arc<seating::Walk>>,
    },
    /// A frame may still be drawn from memory, but this target owes no
    /// more IO, even if a different missing record is encountered first —
    /// unless `need` was only `dropped`, not failed, and its record has left
    /// the history since ([`Views::reads_past`]).
    Failed { need: Need, dropped: bool },
}

impl FrameRead {
    fn accepts(&self, request: RequestId, need: Need) -> bool {
        match *self {
            Self::Idle | Self::Continuing(_) => true,
            Self::Waiting {
                request: old,
                need: current,
                ..
            } => request > old && need != current,
            Self::Loaded { request: old, .. } => request > old,
            Self::Failed { .. } => false,
        }
    }

    fn waiting(&self) -> Option<RequestId> {
        match *self {
            Self::Waiting { request, .. } => Some(request),
            _ => None,
        }
    }

    fn cancel(&self, view: ViewId) -> Option<Effect> {
        self.waiting()
            .map(|request| Effect::CancelRead { view, request })
    }
}

/// What the pointer pressed in a view and holds.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Press {
    /// A selection: the pointer last told — where a drag past the view goes
    /// on from at each tick, `beyond` lines a tick, the tick's attempt —
    /// and the attempt of the time an Option+click still moves the cursor
    /// in.
    Select {
        pointer: Pointer,
        beyond: i32,
        tick: Option<Attempt>,
        alt: Option<Attempt>,
    },
    /// The thumb, grabbed `grab` points below its top, the pointer last at
    /// `y` along the track; and what it was grabbed as, until a move finds
    /// another track, width or screen.
    Thumb {
        grab: f64,
        y: f64,
        hold: Option<press::Hold>,
    },
    /// The track: it paged once, if what it shows was known.
    Track,
    /// A press given to the program, whether it heard it or not: it selects
    /// nothing.
    Report,
}

/// A view's glide: from where the view stands, at `segment`'s speed from
/// its time (points, positive down, `o0` 0).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Glide {
    segment: Segment,
    attempt: Attempt,
}

/// What a view shows on screen as its scrollbar is pressed, which may be
/// behind the last Frame seated: its thumb, and the place its top row stands
/// at, a glide's at the moment it was drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Seen {
    pub thumb: Thumb,
    pub position: Position,
}

/// What reaches a terminal's views.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// The page's layout lists these views of the terminal, in its order,
    /// each with what its cells are counted from, taking input or not;
    /// every other view is hidden.
    Laid(Vec<Listed>),
    /// The page let these views go: their holes left the page, and no
    /// layout lists them again.
    Gone(Vec<ViewId>),
    /// The display's cell and scale.
    Metrics(Metrics),
    /// The terminal's screen changed at `at` — shown whole, an update held
    /// open included: what its views show is drawn anew, a gliding one
    /// from where its glide stands then, and one whose history was wiped too
    /// often under a jump not shown yet where it stands.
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
    /// The program asks for a blinking cursor, or for a steady one: told
    /// before each change of the screen.
    Blinks(bool),
    /// Register the draw's missing record before submitting its read: for
    /// the position `progress` looks for, for what is `laid` over the rows of
    /// a frame, or else for the rows of a frame already seated.
    Waiting {
        view: ViewId,
        attempt: Attempt,
        request: RequestId,
        need: Need,
        progress: Option<Box<seating::Progress>>,
        laid: Option<tinting::Laid>,
    },
    /// Go on with this target once its exact request has loaded.
    Loaded {
        view: ViewId,
        attempt: Attempt,
        request: RequestId,
    },
    /// Stop requesting reads for this target, and draw it once of what memory
    /// has: the last frame stays if that is not enough ([`Event::Undrawn`]).
    /// For what is laid over the frame, draw it without: without its
    /// rectangle ([`corners`]) or that record's hits ([`tinting`]). A hit not
    /// shown yet is given up instead: the search goes back to the one shown
    /// last, and the view is drawn where it stands.
    Failed {
        view: ViewId,
        attempt: Attempt,
        request: RequestId,
    },
    /// The same, but no read failed: the record left the history, or the read
    /// was cancelled. Once that record has left, others are read for this
    /// target again.
    Dropped {
        view: ViewId,
        attempt: Attempt,
        request: RequestId,
    },
    /// `view` was drawn standing at `position`, `used` points of what it
    /// owed seated, the text input at `caret` in it, its thumb at `thumb`:
    /// the answer to its [`Effect::Draw`], before its next one.
    Seated {
        view: ViewId,
        attempt: Attempt,
        position: Position,
        used: f64,
        caret: Option<Caret>,
        thumb: Option<Thumb>,
    },
    /// [`Effect::Draw`] showed nothing in `view`: what it misses is asked
    /// for by now, or the frame on screen stays — refreshed, once its read
    /// was refused, as nothing else is to come for it.
    Undrawn { view: ViewId },
    /// [`Effect::Refresh`] showed nothing in `view`: the rectangle over its
    /// frame misses a corner's record ([`corners`]), which only a whole frame
    /// asks for.
    Unrefreshed { view: ViewId },
    /// `view` has waited [`LATE`] for its frame, as `wait` goes on.
    Late { view: ViewId, wait: Wait },
    /// The terminal's screen fell, for good.
    Fell,
    /// What [`Effect::LookAhead`] found: the `record` missing first that
    /// way, or none near.
    Ahead {
        view: ViewId,
        attempt: Attempt,
        toward: Toward,
        record: Option<Reserve>,
    },
    /// The record asked for by `request` ([`Effect::ReadAhead`]) is loaded,
    /// or cannot be read: either way it is not asked for again.
    AheadAnswered { view: ViewId, request: RequestId },
    /// The record asked for by `request` ([`Effect::ReadCount`]) is loaded.
    CountLoaded { view: ViewId, request: RequestId },
    /// It cannot be read.
    CountFailed { view: ViewId, request: RequestId },
    /// The record asked for by `request` ([`Effect::ReadPage`]) is loaded.
    PageLoaded { view: ViewId, request: RequestId },
    /// It cannot be read.
    PageFailed { view: ViewId, request: RequestId },
    /// [`Effect::Page`] stopped before its answer.
    PageStopped {
        view: ViewId,
        page: SearchPage,
        stop: PageStop,
    },
    /// What waited when `page` had read enough at once is done.
    PageOn { view: ViewId, page: SearchPage },
    /// `view`'s frame on screen was drawn again ([`Effect::Refresh`]), its
    /// text input at `caret` and its thumb at `thumb`: the view stands, and
    /// owes, as it did.
    Refreshed {
        view: ViewId,
        caret: Option<Caret>,
        thumb: Option<Thumb>,
    },
    /// The exact height a view waited for is counted, or cannot be: where
    /// `wanted` puts the view by it.
    Jumped {
        wanted: jump::Wanted,
        answer: jump::Answer,
    },
    /// The pointer over `view`, `hit` what lies under it, the program
    /// hearing the mouse (`tracking`) or not; for a press, whether the frame
    /// on screen has a `thumb`, and what the view shows there, if that is
    /// known and still stands.
    Pointer {
        view: ViewId,
        pointer: Pointer,
        hit: Box<Hit>,
        tracking: bool,
        thumb: bool,
        seen: Option<Seen>,
    },
    /// The report of `button` going down in `view` is written
    /// ([`Effect::Report`]).
    Heard { view: ViewId, button: Button },
    /// What lies under `view`'s still `pointer` now, read again as its text
    /// moved under it ([`Effect::Under`]), the program hearing the mouse
    /// (`tracking`) or not.
    Under {
        view: ViewId,
        pointer: Pointer,
        hit: Box<Hit>,
        tracking: bool,
    },
    /// The reading of the link under `view`'s `pointer` came to `came`: told
    /// right after the pointer, or what lies under it, with the link.
    Sought {
        view: ViewId,
        pointer: Pointer,
        came: over::Came,
    },
    /// The reading for `ask` of `view`'s selection came to `came`: told
    /// right after the pointer, unless what it takes came with it, and as the
    /// reading goes on ([`Effect::Take`]).
    Took {
        view: ViewId,
        ask: taking::Ask,
        came: taking::Came,
    },
    /// The pointer just told needs no more read for the end of `view`'s
    /// selection.
    Settled { view: ViewId },
    /// `click` on `view` asks for the link it opens; `shown` is the one
    /// underlined in the frame clicked on.
    Clicked {
        view: ViewId,
        click: opening::ClickId,
        shown: Option<Arc<links::Found>>,
    },
    /// The reading for `click` on `view` came to `came`: told right after the
    /// click, and as the reading goes on ([`Effect::GoOpen`]).
    LinkCame {
        view: ViewId,
        click: opening::ClickId,
        came: opening::Came,
    },
    /// `click`'s time to wait for open frames is out.
    OpenLapsed {
        view: ViewId,
        click: opening::ClickId,
    },
    /// The record asked for by `request` ([`Effect::ReadText`]) is loaded.
    TextLoaded { view: ViewId, request: RequestId },
    /// It cannot be read.
    TextFailed { view: ViewId, request: RequestId },
    /// Select all of `view`'s buffer: its lines `first` to `last`.
    SelectAll {
        view: ViewId,
        first: LineNo,
        last: LineNo,
    },
    /// The screen shows the alternate buffer or not, holding the lines of
    /// `history`, at `at`: told before each change of the screen, with the text
    /// that took other numbers since the last one, in order.
    Buffer {
        alt: bool,
        history: History,
        shifts: Vec<Shift>,
        at: Duration,
    },
    /// The page asks `search` of `view`'s search.
    Search { view: ViewId, search: Search },
    /// The Find that offered `view`'s selection has its query, in `search`:
    /// the selection's text or its own ([`Effect::Offer`]).
    Offered { view: ViewId, search: Search },
    /// A chunk of `view`'s search's reading under `attempt` found
    /// `scanned`.
    Scanned {
        view: ViewId,
        attempt: Attempt,
        scanned: Scanned,
    },
    /// A search page request was read: the request and what it found.
    Paged {
        view: ViewId,
        page: SearchPage,
        scanned: PageScanned,
    },
    /// How the display shows scrollbars.
    Scroller(ScrollerStyle),
    /// A tick of a drag past `view`.
    Dragging { view: ViewId, attempt: Attempt },
    /// The time an Option+click in `view` moves the cursor in is over.
    Lapsed { view: ViewId, attempt: Attempt },
    /// `view`'s scrollbar over the content fades.
    Faded { view: ViewId, attempt: Attempt },
    /// The terminal is freed.
    Free,
}

/// What the views ask, in order.
#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    /// Remember the tail at input even when a held update defers the draw, or
    /// tell whether the view has come back down to it.
    Anchor { view: ViewId, attempt: Attempt },
    /// Take from the history what this view's frame needs while an update
    /// is held, before another read can displace the installed record.
    /// Nothing is shown, nor is what the view owes spent: the change that
    /// shows the screen draws it.
    Resume(Draw),
    /// Rebind an outstanding record to a fresh attempt, even while held.
    ContinueRead {
        view: ViewId,
        attempt: Attempt,
        need: Need,
        progress: seating::Progress,
    },
    /// Submit only the wait accepted by this view's current target.
    RequestRead {
        view: ViewId,
        request: RequestId,
        need: Need,
    },
    /// Withdraw this view's exact request, leaving other readers alone.
    CancelRead { view: ViewId, request: RequestId },
    /// Find the record missing first `toward` older or newer lines past the
    /// frame just shown in `view`, seated under `attempt`, and tell it
    /// ([`Event::Ahead`]).
    LookAhead {
        view: ViewId,
        attempt: Attempt,
        toward: Toward,
    },
    /// Read this record whole before `view` comes to it, after whatever is
    /// waited for: it takes the place of the one asked for before.
    ReadAhead {
        view: ViewId,
        request: RequestId,
        record: Reserve,
    },
    /// Withdraw this exact request of [`Effect::ReadAhead`].
    CancelAhead { view: ViewId, request: RequestId },
    /// Read the record `need` names for the count of `view`'s search: it
    /// takes the place of the one asked for before.
    ReadCount {
        view: ViewId,
        request: RequestId,
        need: Need,
    },
    /// The count of `view`'s search does not wait for `request` any more.
    CancelCount { view: ViewId, request: RequestId },
    /// Read the record `need` names for the pages of `view`'s search: it
    /// takes the place of the one asked for before, or of its own priority.
    ReadPage {
        view: ViewId,
        request: RequestId,
        need: Need,
        priority: Priority,
    },
    /// No page of `view`'s search waits for `request` any more.
    CancelPage { view: ViewId, request: RequestId },
    /// `view` has gone without its frame for [`LATE`], or does so no more:
    /// told as it changes.
    Late { view: ViewId, late: bool },
    /// The frame `view` is to show could not be read, and the last one stays
    /// on screen; or it shows one again: told as it changes.
    Unreadable { view: ViewId, unreadable: bool },
    /// The person sent `view` to a hit, or its thumb to a row, and a record
    /// that takes could not be read: it stays where it stood. Told once for
    /// each.
    Unreached { view: ViewId },
    /// The terminal takes this size; once it has, its screen changed.
    Size(Grid),
    /// Draw a view: seat it ([`seat`]), hand over its Frame, answer
    /// [`Event::Seated`].
    Draw(Draw),
    /// Draw the frame on screen in a view again, with what is laid over it
    /// as it is now: the same rows, wherever the view is to go and whatever
    /// it waits for. Nothing is seated or asked for, and the answer is
    /// [`Event::Refreshed`] — [`Event::Unrefreshed`], and the frame stays,
    /// when a corner of its rectangle misses a record; none, and it stays,
    /// when its rows are not at hand any more.
    Refresh(Draw),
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
    /// The view is gone with its terminal, or shown no more as it holds no
    /// whole cell: let it go.
    Release(ViewId),
    /// The page let the view go: the screen keeps none of the rows it
    /// showed from packing any more, though no frame closes.
    Gone(ViewId),
    /// Whether a view of the terminal that takes input has the focus
    /// changed: its program hears it.
    Focused(bool),
    /// The text input of the view with the focus stands at `caret` now.
    Caret { view: ViewId, caret: Caret },
    /// The program hears the mouse: report `event` to it, and once that is
    /// written, tell the `press` it is of ([`Event::Heard`]). An event the
    /// screen reports nothing of is told of to nobody.
    Report {
        event: MouseEvent,
        press: Option<(ViewId, Button)>,
    },
    /// An Option+click: walk the shell's cursor to this cell of the
    /// screen, as the person's input.
    Cursor(GridPoint),
    /// Tell `view` again what lies under `pointer`, in the frame last shown
    /// ([`Event::Pointer`]).
    Hit { view: ViewId, pointer: Pointer },
    /// Tell `view` what lies under its still `pointer`, in the frame last
    /// shown ([`Event::Under`]).
    Under { view: ViewId, pointer: Pointer },
    /// Read this record whole for the text under `view`'s pointer: it takes
    /// the place of the one asked for before.
    ReadText {
        view: ViewId,
        request: RequestId,
        reserve: Reserve,
        priority: Priority,
    },
    /// No reading of `view`'s text is waited for any more: drop them, and
    /// the request they wait for.
    DropText {
        view: ViewId,
        request: Option<RequestId>,
    },
    /// Go on with the reading for `ask` of `view`'s selection, and tell what
    /// it comes to ([`Event::Took`]).
    Take { view: ViewId, ask: taking::Ask },
    /// Go on with the reading for `click` on `view`, and tell what it comes to
    /// ([`Event::LinkCame`]).
    GoOpen {
        view: ViewId,
        click: opening::ClickId,
    },
    /// `click` opens this link, or none: its one answer.
    Opened {
        click: opening::ClickId,
        link: Option<links::Link>,
    },
    /// Go on with the reading that waited for `request` and tell `view` what
    /// lies under its still `pointer` ([`Event::Under`]).
    GoOn {
        view: ViewId,
        request: RequestId,
        pointer: Pointer,
    },
    /// Whether `view` has a selection changed; one still read counts.
    Selected { view: ViewId, has: bool },
    /// What was read of `view`'s selection `ended`.
    SelectionRead { view: ViewId, ended: taking::Ended },
    /// Give the Find `search` of `view` the text of `selection`, read at this
    /// width, for its query when it can have it ([`search::offer`]), and tell
    /// it ([`Event::Offered`]).
    Offer {
        view: ViewId,
        search: Search,
        selection: Option<(Selection, usize)>,
    },
    /// What the pointer over `view` shows changed.
    Hovered { view: ViewId, hover: Hover },
    /// Read `chunk` of `view`'s search's reading of the history, and tell
    /// what it found ([`Event::Scanned`]) after whatever waits.
    Scan { view: ViewId, chunk: Chunk },
    /// Read `view`'s search page at once, from where its reading stopped if
    /// it did, and tell what it found ([`Event::Paged`]), or why it stopped
    /// again ([`Event::PageStopped`]), before anything else: the screen does
    /// not change in between. A page that has read enough at once is told so
    /// after whatever waits too ([`Event::PageOn`]). The lines of `refused`
    /// are passed over; a page is answered only while the frame is `ready`.
    Page {
        view: ViewId,
        page: SearchPage,
        refused: Option<Reserve>,
        ready: bool,
    },
    /// Of what is read for the pages of `view`'s search only that for `left`
    /// is of use.
    KeepPages { view: ViewId, left: Vec<SearchPage> },
    /// What `view`'s search tells the page changed.
    Found { view: ViewId, findings: Findings },
}

/// What drawing a view needs: where it stood, the points it has moved
/// since (down) — or where down the rows above the bottom's its thumb was
/// dragged to, or the place of a hit its search moved to — its size in
/// cells — its width the one its rows are laid out at — the display's
/// cell and scale, its glide, how it draws the cursor and the text an
/// input method composes in it, what it lays over its text — its search's
/// hits (boxed, as the views' effects go by value), under its selection —
/// a rectangle with nothing in it too, whose anchor is found while it is
/// shown ([`corners`]) — then the link under the pointer — and its
/// scrollbar.
#[derive(Clone, Debug, PartialEq)]
pub struct Draw {
    pub view: ViewId,
    pub attempt: Attempt,
    pub position: Position,
    pub by: f64,
    pub jump: Option<f64>,
    pub reveal: Option<TextPoint>,
    pub cols: u16,
    pub rows: u16,
    pub metrics: Option<Metrics>,
    pub glide: Option<Segment>,
    pub cursor: CursorLook,
    pub preedit: Option<String>,
    pub found: Option<Box<Found>>,
    pub highlights: Vec<Highlight>,
    /// The link under the pointer, the one highlighted.
    pub link: Option<Arc<links::Found>>,
    pub bar: Bar,
}

/// Where a drawn view stands, and the viewport its Frame is built through.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Seated {
    pub attempt: Attempt,
    pub position: Position,
    pub viewport: Viewport,
}

impl Draw {
    fn stays_revealed(&self) -> bool {
        matches!(
            self.position,
            Position::Pinned { revealed: true, .. }
        ) && self.by == 0.0
            && self.glide.is_none()
    }

    fn seated(&self, position: Position) -> Seated {
        let glide = if self.reveal.is_some() {
            None
        } else {
            self.glide
        };
        Seated {
            attempt: self.attempt,
            position,
            viewport: viewport(position, glide, self.metrics),
        }
    }
}

/// A cell of the terminal's screen: its column and its row, 0-based.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GridPoint {
    pub col: usize,
    pub row: usize,
}

impl Views {
    /// The views of a terminal of `size`: none yet.
    pub fn new(size: Grid, phase: Duration) -> Views {
        Views {
            rows: BTreeMap::new(),
            laid: Vec::new(),
            listed: Vec::new(),
            size,
            metrics: None,
            held: false,
            focused: None,
            blink: Blink::Blinking {
                on: true,
                attempt: Attempt::default(),
            },
            phase,
            caret: None,
            style: ScrollerStyle::Overlay,
            buffer: None,
            changing: false,
            geometry: seating::Geometry::default(),
            last: Attempt::default(),
            texts: 0,
            aheads: 0,
            counts: 0,
            pages: 0,
            waits: 0,
            fallen: false,
        }
    }

    /// The consumer binding, independent of the shared read attempt.
    pub(crate) fn frame_attempt(&self, view: ViewId, request: RequestId) -> Option<Attempt> {
        let row = self.rows.get(&view)?;
        (row.read.waiting() == Some(request)).then_some(row.attempt)
    }

    /// Whether a record is asked for `view`'s frame, and not come yet.
    fn reads_frame(&self, view: ViewId) -> bool {
        self.rows
            .get(&view)
            .is_some_and(|row| row.read.waiting().is_some())
    }

    /// Let `view`'s target of `attempt` read record `other` if the one it
    /// waited for was dropped and has `left` the history since, which is
    /// looked up only then. A record that left never comes back, so each is
    /// passed over once; while it is held, nothing is read for this target,
    /// neither it nor `other`, or the two could be asked for in turns.
    pub(crate) fn reads_past(
        &mut self,
        view: ViewId,
        attempt: Attempt,
        other: Reserve,
        left: impl FnOnce(Reserve) -> bool,
    ) {
        let Some(row) = self.rows.get_mut(&view).filter(|row| row.attempt == attempt) else {
            return;
        };
        if let FrameRead::Failed { need, dropped: true } = row.read {
            if need.reserve != other && left(need.reserve) {
                row.read = FrameRead::Idle;
            }
        }
    }

    /// Whether a record of `view`'s frame was refused, and none is asked for.
    fn refused_frame(&self, view: ViewId) -> bool {
        self.rows
            .get(&view)
            .is_some_and(|row| matches!(row.read, FrameRead::Failed { .. }))
    }

    /// The draw `view` owes, as it stands.
    fn draw(&self, view: ViewId) -> Option<Effect> {
        let row = self.rows.get(&view)?;
        Some(Effect::Draw(self.draw_of(view, row)))
    }

    /// How `row`, `view`'s, is drawn.
    fn draw_of(&self, view: ViewId, row: &Row) -> Draw {
        let link = row.link.as_deref().map(|link| Highlight {
            kind: HighlightKind::Link,
            start: link.start,
            end: link.end,
            shape: Shape::Linear,
        });
        Draw {
            preedit: row.preedit.clone(),
            found: row.found(),
            highlights: row.selected().into_iter().chain(link).collect(),
            link: row.link.clone(),
            ..self.seat_draw(view, row)
        }
    }

    /// How the history's part of `row`'s frame is held: its seat, its
    /// selection and its search, as a rectangle's corners and the hits may
    /// miss a record too.
    fn hold_draw(&self, view: ViewId, row: &Row) -> Draw {
        Draw {
            found: row.found(),
            highlights: row.selected().into_iter().collect(),
            ..self.seat_draw(view, row)
        }
    }

    /// A walk needs no copy of the input text, selection or search hits.
    fn seat_draw(&self, view: ViewId, row: &Row) -> Draw {
        let cursor = if self.focused == Some(view) {
            CursorLook::Focused {
                on: self.blink.on(),
            }
        } else {
            CursorLook::Unfocused
        };
        Draw {
            view,
            attempt: row.attempt,
            position: row.position,
            by: row.owed,
            jump: row.jump.map(|intent| intent.down()),
            reveal: row.reveals(),
            cols: row.grid.cols,
            rows: row.grid.rows,
            metrics: self.metrics,
            glide: row.glide.map(|glide| glide.segment),
            cursor,
            preedit: None,
            found: None,
            highlights: Vec::new(),
            link: None,
            bar: self.bar(row),
        }
    }

    /// How `row`'s scrollbar is drawn: beside the grid, always shown; over
    /// it, while it glides, a while after it scrolled, while the pointer is
    /// over it or drags its thumb.
    fn bar(&self, row: &Row) -> Bar {
        let scale = self.metrics.map_or(1.0, |metrics| metrics.scale);
        let grid_pt = self
            .metrics
            .and_then(|metrics| metrics.row_pt())
            .map_or(0.0, |row_pt| f64::from(row.grid.rows) * row_pt);
        let shown = match self.style {
            ScrollerStyle::Legacy => true,
            ScrollerStyle::Overlay => {
                row.fade.is_some()
                    || row.glide.is_some()
                    || row.over_bar
                    || matches!(row.press, Some(Press::Thumb { .. }))
            }
        };
        Bar {
            track_px: (self.style.track() * scale).round() as u32,
            shown,
            least: if grid_pt > 0.0 {
                (LEAST_THUMB / grid_pt) as f32
            } else {
                0.0
            },
        }
    }

    /// A new attempt for a timer.
    fn attempt(&mut self) -> Attempt {
        self.last = self.last.next();
        self.last
    }

    /// A scrollbar over the content shows a while from now: its timer's
    /// attempt — none beside the content, which always shows.
    fn fade(&mut self) -> Option<Attempt> {
        (self.style == ScrollerStyle::Overlay).then(|| self.attempt())
    }

    /// `view` scrolled by `change` to its row: drawn, its scrollbar over
    /// the content shown a while from now.
    fn scrolled(&self, view: ViewId, change: impl FnOnce(&mut Row)) -> Next<Views, Effect> {
        let mut next = self.clone();
        let fade = next.fade();
        next.changed(view, |row| {
            change(row);
            row.fade = fade.or(row.fade);
        })
    }

    /// `view` scrolled by `by` points, positive toward older output, at
    /// `at`, as the screen says a turn scrolls it: what it glided by then
    /// owed, and a glide may follow. A jump not shown yet gives way to a turn
    /// that moves it, which goes on from where the view stands, and so does a
    /// hit not shown yet.
    fn scrolled_by(&self, view: ViewId, by: f64, at: Duration) -> Next<Views, Effect> {
        self.scrolled(view, |row| {
            row.fold(at);
            if by.is_finite() && by != 0.0 {
                row.leave_hit();
            }
            row.leave_jump(by);
            row.owed -= by;
            row.scrolled = true;
        })
    }

    /// The views once `view` is drawn with its text input at `caret`: told
    /// when it moved — only in the view with the focus, and kept while the
    /// cursor's line is not shown.
    fn caret_at(mut self, view: ViewId, caret: Option<Caret>) -> Next<Views, Effect> {
        match caret {
            Some(caret) if self.focused == Some(view) && self.caret != Some((view, caret)) => {
                self.caret = Some((view, caret));
                to(self).run(Effect::Caret { view, caret })
            }
            _ => to(self),
        }
    }

    /// The blink started anew, shown — its timer counts from now — if the
    /// cursor blinks: a steady one is shown already.
    fn shown_anew(&mut self) {
        if let Blink::Blinking { .. } = self.blink {
            self.blink = self.blinking();
        }
    }

    /// A blink that starts now, shown: its timer counts from now.
    fn blinking(&mut self) -> Blink {
        Blink::Blinking {
            on: true,
            attempt: self.attempt(),
        }
    }

    fn shown(&self, view: ViewId) -> bool {
        self.listed.contains(&view)
    }

    /// Whether the screen shows another buffer than it did once it shows
    /// the alternate one or not, as `alt` says.
    fn switches(&self, alt: bool) -> bool {
        self.buffer.is_some_and(|(was, _)| was != alt)
    }

    /// Whether the person's input through `view` reaches the program: as
    /// the layout last said — and for a view no layout listed yet, as
    /// through every view before the layout said.
    fn takes_input(&self, view: ViewId) -> bool {
        self.rows.get(&view).is_none_or(|row| row.input && self.shown(view))
    }

    /// Whether the program hears its terminal has the focus: a view that
    /// takes input has it.
    fn heard_focus(&self) -> bool {
        self.focused.is_some_and(|view| self.takes_input(view))
    }

    /// `next` with the program told of the focus it hears now, when that
    /// differs from what it heard in `self`.
    fn focus_told(&self, next: Next<Views, Effect>) -> Next<Views, Effect> {
        let heard = next.state.as_ref().unwrap_or(self).heard_focus();
        if heard == self.heard_focus() {
            return next;
        }
        next.run(Effect::Focused(heard))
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

    fn pages_ready(&self) -> bool {
        !self.held || self.changing
    }

    /// The chunk read while `view`'s pages waited, gone on with. Whether what
    /// the view draws of its search changed.
    fn resume_deferred(&mut self, view: ViewId, asked: &mut Vec<Effect>) -> bool {
        let change = self.rows.get_mut(&view).and_then(|row| {
            let (attempt, scanned) = row.deferred.take()?;
            row.scanned(attempt, &scanned)
        });
        let drew = change.is_some_and(|change| self.search(view, change, asked));
        self.settle_step(view);
        drew
    }

    /// `view`'s step is over once its search has come to its hit.
    fn settle_step(&mut self, view: ViewId) {
        let Some(row) = self.rows.get_mut(&view) else {
            return;
        };
        if row.step_active && !row.finding.as_ref().is_some_and(Finding::busy) {
            row.step_active = false;
            row.step_quiet = false;
        }
    }

    fn run_step(
        &mut self,
        view: ViewId,
        toward: Toward,
        reveal: bool,
        asked: &mut Vec<Effect>,
    ) -> bool {
        let Some(finding) = self.rows.get(&view).and_then(|row| row.finding.as_ref()).cloned()
        else {
            return false;
        };
        let mut change = finding.step(toward);
        if !reveal {
            change = change.quietly(&finding);
            change.finding.leave(false);
        }
        let drew = self.search(view, change, asked);
        if let Some(row) = self.rows.get_mut(&view) {
            let busy = row.finding.as_ref().is_some_and(Finding::busy);
            row.step_active = busy;
            row.step_quiet = busy && !reveal;
        }
        drew
    }

    /// Goes on with what waited for `view`'s pages: a chunk read meanwhile,
    /// then the steps asked since, each once the one before it has come to its
    /// hit. Whether what the view draws of its search changed.
    fn continue_search(&mut self, view: ViewId, asked: &mut Vec<Effect>) -> bool {
        let mut drew = false;
        while self.pages_ready() {
            let Some(row) = self.rows.get_mut(&view) else {
                break;
            };
            let Some(finding) = row.finding.as_ref().filter(|it| !it.awaiting_pages()) else {
                break;
            };
            if row.deferred.is_some() {
                drew |= self.resume_deferred(view, asked);
                continue;
            }
            if finding.stepping() {
                break;
            }
            let Some((toward, reveal)) = row.steps.next() else {
                break;
            };
            drew |= self.run_step(view, toward, reveal, asked);
        }
        drew
    }

    /// `view`'s search changed to `change`: kept in its row with the hit it
    /// moved to, to show once drawn, its rescan asked onto `asked`, and the
    /// next chunk of its reading — none while an update is held — or the
    /// record that chunk, or a page, waits for. Whether what the view draws of
    /// it changed.
    fn search(&mut self, view: ViewId, change: Change, asked: &mut Vec<Effect>) -> bool {
        let (held, ready) = (self.held, self.pages_ready());
        let Some(row) = self.rows.get_mut(&view) else {
            return false;
        };
        let Change {
            mut finding,
            reveal,
            pages,
        } = change;
        asked.extend(read_pages(view, &finding, pages, ready));
        if !held {
            if let Some((out, chunk)) = finding.chunk() {
                finding = out;
                asked.push(Effect::Scan { view, chunk });
            }
        }
        let request = RequestId(self.counts);
        if let Some(need) = finding.ask(request) {
            self.counts += 1;
            asked.push(Effect::ReadCount {
                view,
                request,
                need,
            });
        }
        if finding.ask_page_record(RequestId(self.pages)) {
            self.pages += 1;
        }
        let drawn = row.finding.as_ref().map(Finding::found) != Some(finding.found());
        if let Some(hit) = reveal {
            let unseen = row.unseen.take().map(|unseen| unseen.from);
            let before = row.reveal.map(|before| before.from).or(unseen);
            row.reveal = Some(Reveal {
                hit,
                from: before.unwrap_or_else(|| row.finding.as_ref().and_then(Finding::shown)),
                replaced: before.is_some(),
            });
        }
        row.finding = Some(finding);
        if !row.heads_to_hit() {
            row.unseen = None;
        }
        drawn || reveal.is_some()
    }

    /// The record the count of `view`'s search waits for by `request` is
    /// `loaded`, or cannot be read: its next chunk is read at once, an update
    /// held or not, while that record is there.
    fn count_on(&self, view: ViewId, request: RequestId, loaded: bool) -> Next<Views, Effect> {
        let finding = self.rows.get(&view).and_then(|row| row.finding.as_ref());
        let going = finding
            .and_then(|finding| finding.recorded(request, loaded))
            .and_then(|finding| finding.chunk());
        let Some((finding, chunk)) = going else {
            return stay();
        };
        let mut next = self.clone();
        if let Some(row) = next.rows.get_mut(&view) {
            row.finding = Some(finding);
        }
        to(next).run(Effect::Scan { view, chunk })
    }

    /// `view`'s search stands as `going` leaves it, its pages read on, or the
    /// record they wait for asked for: an update held or not, while a record
    /// just loaded is there.
    fn pages_on(
        &self,
        view: ViewId,
        going: impl FnOnce(&Finding) -> Option<(Finding, Vec<SearchPage>)>,
    ) -> Next<Views, Effect> {
        let finding = self.rows.get(&view).and_then(|row| row.finding.as_ref());
        let Some((mut finding, pages)) = finding.and_then(going) else {
            return stay();
        };
        let mut next = self.clone();
        let asked = read_pages(view, &finding, pages, self.pages_ready());
        if finding.ask_page_record(RequestId(next.pages)) {
            next.pages += 1;
        }
        if let Some(row) = next.rows.get_mut(&view) {
            row.finding = Some(finding);
        }
        asked.into_iter().fold(to(next), Next::run)
    }

    /// `asked`, in order, then `view` drawn when `redraw`.
    fn asking(self, asked: Vec<Effect>, view: ViewId, redraw: bool) -> Next<Views, Effect> {
        let Next { state, effects } = if redraw { self.drawn([view]) } else { to(self) };
        Next {
            state,
            effects: asked.into_iter().chain(effects).collect(),
        }
    }
}

/// `pages` of `view`'s search, which stands as `finding`, to be read.
fn read_pages(
    view: ViewId,
    finding: &Finding,
    pages: Vec<SearchPage>,
    ready: bool,
) -> Vec<Effect> {
    pages
        .into_iter()
        .map(|page| Effect::Page {
            view,
            refused: finding.refused(&page),
            page,
            ready,
        })
        .collect()
}

impl Row {
    /// A view newly shown at `grid`, taking `input` or not: at the bottom.
    fn new(grid: Grid, input: bool) -> Row {
        Row {
            attempt: Attempt::default(),
            read: FrameRead::Idle,
            tail: None,
            reseated: false,
            gathering: None,
            published: None,
            wheel_up: None,
            ahead: None,
            awaited: None,
            unreadable: false,
            grid,
            input,
            position: Position::Follow,
            owed: 0.0,
            aside: None,
            partial: 0.0,
            scrolled: false,
            glide: None,
            preedit: None,
            selection: None,
            corners: corners::Corners::default(),
            copyable: false,
            tinting: tinting::Tinting::default(),
            taking: None,
            opening: None,
            press: None,
            heard: press::Heard::default(),
            hover: Hover::default(),
            link: None,
            over: over::Over::Idle,
            hovering: None,
            thumb: None,
            over_bar: false,
            fade: None,
            jump: None,
            finding: None,
            offer: None,
            answering: false,
            reveal: None,
            unseen: None,
            steps: steps::Steps::default(),
            step_active: false,
            step_quiet: false,
            deferred: None,
        }
    }

    /// It has another target, seated under `attempt`: nothing found for the
    /// one before is kept but its read, which the caller settles.
    fn renew(&mut self, attempt: Attempt) {
        self.attempt = attempt;
        self.tail = None;
        self.reseated = false;
        self.gathering = None;
        self.tinting.drop_begun();
        self.wheel_up = None;
    }

    /// Its search, as its frame is drawn with it.
    fn found(&self) -> Option<Box<Found>> {
        self.finding
            .as_ref()
            .map(|finding| Box::new(finding.found().clone()))
    }

    /// Whether it moves on from where `before` stood and has not left yet.
    fn moves_on(&self, before: &Row) -> bool {
        self.same_origin(before)
            && self.jump.is_none()
            && self.reveal.is_none()
            && before.owed.is_finite()
            && self.owed.is_finite()
    }

    /// Whether it owes a move the way `before` did, on the whole.
    fn same_way(&self, before: &Row) -> bool {
        before.owed != 0.0
            && self.owed != 0.0
            && before.owed.is_sign_negative() == self.owed.is_sign_negative()
    }

    /// The row-local inputs to seating. Decoration and timers such as
    /// cursor blink and thumb fade do not move the view.
    fn same_target(&self, before: &Row) -> bool {
        self.owed == before.owed && self.same_origin(before)
    }

    fn same_origin(&self, before: &Row) -> bool {
        self.position == before.position
            && self.jump.map(|intent| intent.down()) == before.jump.map(|intent| intent.down())
            && self.reveals() == before.reveals()
            && self.grid == before.grid
            // Not under way before the view leaves the bottom.
            && (self.position == Position::Follow || self.glide == before.glide)
    }

    /// Where the hit it is to show starts.
    fn reveals(&self) -> Option<TextPoint> {
        self.reveal.map(|reveal| reveal.hit.point())
    }

    /// Its selection, its link and the hits it is to show, or goes back to, go
    /// along with their text.
    fn carry(&mut self, shifts: &[Shift]) {
        self.selection = self.selection.map(|selection| selection.carried(shifts));
        if !shifts.is_empty() {
            self.corners.forget_starts();
        }
        if let Some(link) = &mut self.link {
            let had = Unit {
                start: link.start,
                end: link.end,
            };
            let now = had.carried(shifts);
            if now != had {
                let link = Arc::make_mut(link);
                (link.start, link.end) = (now.start, now.end);
            }
        }
        let carried = |hit: search::Hit| hit.carried(shifts);
        if let Some(reveal) = &mut self.reveal {
            reveal.hit = carried(reveal.hit);
            reveal.from = reveal.from.map(carried);
        }
        if let Some(unseen) = &mut self.unseen {
            unseen.from = unseen.from.map(carried);
        }
    }

    fn clear_steps(&mut self) {
        self.unseen = None;
        self.steps = steps::Steps::default();
        self.step_active = false;
        self.step_quiet = false;
    }

    /// The person moves it elsewhere, or types: a hit its search moved to
    /// before that, not shown yet, takes it no more, and neither does one its
    /// Find or a step asked before that comes to. Its record may take a while
    /// to read.
    fn leave_hit(&mut self) {
        let first = self.reveal.take().is_some_and(|reveal| reveal.from.is_none());
        self.unseen = None;
        self.steps.quiet();
        if self.step_active || self.finding.as_ref().is_some_and(Finding::stepping) {
            self.step_active = true;
            self.step_quiet = true;
        }
        if let Some(finding) = &mut self.finding {
            finding.leave(first);
        }
    }

    /// The person moves it by `by` points itself: a jump not shown yet gives
    /// way to a move of any distance, which goes on from where it stands.
    fn leave_jump(&mut self, by: f64) {
        if by.is_finite() && by != 0.0 && self.jump.take().is_some() {
            // What it owed the jump would have spent.
            self.owed = 0.0;
        }
    }

    /// The step on its way shows no hit: the person typed, or moved the view,
    /// since it was asked.
    fn steps_quietly(&self) -> bool {
        self.step_active && self.step_quiet
    }

    /// What its search comes to once a chunk of its reading is `scanned`; none
    /// when it is of a search replaced.
    fn scanned(&self, attempt: Attempt, scanned: &Scanned) -> Option<Change> {
        let finding = self.finding.as_ref()?;
        let change = finding.scanned(attempt, scanned)?;
        Some(if self.steps_quietly() {
            change.quietly(finding)
        } else {
            change
        })
    }

    /// Whether its search is still to take it to a hit not found yet: one a
    /// step or a Find comes to.
    fn heads_to_hit(&self) -> bool {
        let finds = self.finding.as_ref().is_some_and(Finding::awaited);
        self.steps.shows() || (finds && !self.steps_quietly())
    }

    /// What `view` is told once a record could not be read that would have
    /// taken it where the person sent it. Nothing while it is told that its
    /// frame cannot be read, nor while a later search still takes it to a
    /// hit: one found, or one a step or a Find comes to.
    fn unreached(&self, view: ViewId) -> Option<Effect> {
        let goes_on = self.reveal.is_some() || self.heads_to_hit();
        (!self.unreadable && !goes_on).then_some(Effect::Unreached { view })
    }

    /// The readings of its text dropped once it stands as `now`, or is gone.
    fn drops(&self, view: ViewId, now: Option<&Row>) -> Option<Effect> {
        let over = now.map_or(over::Over::Idle, |row| row.over);
        let taking = now.and_then(|row| row.taking);
        let request = if let Some(opening) = self.ended(now) {
            opening.request()
        } else if let Some(taking) = self.taking.filter(|_| taking.is_none()) {
            taking.request()
        } else {
            Some(self.over.dropped(&over)?)
        };
        Some(Effect::DropText { view, request })
    }

    /// The request its search's count waited for, withdrawn once it waits for
    /// none as it stands as `now`, or is gone, unless it was `answered`.
    fn drops_count(
        &self,
        view: ViewId,
        now: Option<&Row>,
        answered: Option<RequestId>,
    ) -> Option<Effect> {
        let waited = |row: &Row| row.finding.as_ref().and_then(Finding::request);
        let request = waited(self).filter(|request| answered != Some(*request))?;
        now.and_then(waited)
            .is_none()
            .then_some(Effect::CancelCount { view, request })
    }

    /// The record its search's pages wait for, the request it was asked by,
    /// and how soon: the person waits for a page that shows a hit, and for
    /// any their next steps wait for.
    fn page_read(&self) -> Option<(RequestId, Need, Priority)> {
        let finding = self.finding.as_ref()?;
        let (request, need) = finding.page_read()?;
        let priority = if finding.awaited() || !self.steps.is_empty() {
            Priority::Visible
        } else {
            Priority::Background
        };
        Some((request, need, priority))
    }

    /// What changed of it once it stands as `now`, or is gone, unless the
    /// request was `answered`.
    fn turns_page_read(
        &self,
        view: ViewId,
        now: Option<&Row>,
        answered: Option<RequestId>,
    ) -> Option<Effect> {
        let before = self.page_read();
        match now.and_then(Row::page_read) {
            Some(now) if before == Some(now) => None,
            Some((request, need, priority)) => Some(Effect::ReadPage {
                view,
                request,
                need,
                priority,
            }),
            None => before
                .map(|(request, ..)| request)
                .filter(|request| answered != Some(*request))
                .map(|request| Effect::CancelPage { view, request }),
        }
    }

    /// What is read for its search's pages let go of, as far as it is of no
    /// use once it stands as `now`.
    fn keeps_pages(&self, view: ViewId, now: &Row) -> Option<Effect> {
        self.finding
            .as_ref()?
            .pages_left(now.finding.as_ref())
            .map(|left| Effect::KeepPages { view, left })
    }

    /// Its click that is over once it stands as `now`, or is gone.
    fn ended(&self, now: Option<&Row>) -> Option<&opening::Opening> {
        let waits = now.and_then(|row| row.opening.as_ref());
        let waits = waits.map(opening::Opening::click);
        let opening = self.opening.as_ref();
        opening.filter(|opening| waits != Some(opening.click()))
    }

    /// The answer its click is owed once it stands as `now`, or is gone,
    /// unless it was `told`.
    fn unopened(&self, now: Option<&Row>, told: Option<opening::ClickId>) -> Option<Effect> {
        let click = self.ended(now)?.click();
        (told != Some(click)).then_some(Effect::Opened { click, link: None })
    }

    /// Whether what a press asked for is still read: its text is read for
    /// nothing else.
    fn claimed(&self) -> bool {
        self.taking.is_some() || self.opening.is_some()
    }

    /// Its selection as a draw takes it: an empty run is none, and an empty
    /// rectangle still has an anchor.
    fn selected(&self) -> Option<Highlight> {
        self.selection
            .filter(|selection| selection.has() || selection.rect)
            .map(|selection| selection.highlight())
    }

    /// Whether it has a selection with something in it: a rectangle too,
    /// until the columns of both its corners are known ([`corners`]).
    fn selects(&self) -> bool {
        self.selection
            .is_some_and(|selection| selection.has() && !self.is_known_empty(&selection))
    }

    /// Whether a copy of its selection takes something, or waits for what is
    /// still read of it.
    fn copies(&self) -> bool {
        self.taking.is_some() || self.selects()
    }

    /// Its selection, when it has something in it, and the width it is read
    /// at.
    fn copied(&self) -> Option<(Selection, usize)> {
        let selection = self.selection.filter(|_| self.selects())?;
        Some((selection, usize::from(self.grid.cols)))
    }

    /// At the bottom, owing nothing, not gliding: where an Option+click
    /// moves the cursor.
    fn at_bottom(&self) -> bool {
        self.position == Position::Follow && self.owed == 0.0 && self.glide.is_none()
    }

    /// The glide, if any, ended at `at` (or where it stops, if sooner): the
    /// distance it went is owed.
    fn fold(&mut self, at: Duration) {
        if let Some(glide) = self.glide.take() {
            self.owed += offset_at(&glide.segment, at) - glide.segment.o0;
        }
    }

    /// Whatever moves it dropped — a glide, what it owes, where its thumb or
    /// its search takes it — and a pinned view left at `position`, where it
    /// is seen. One at the bottom stays there, and one nothing moves stays
    /// where it stands. A step asked before still shows the hit it comes to;
    /// with none, a first hit not shown yet is what the next one shows.
    fn stop(&mut self, position: Position) {
        if self.owed == 0.0
            && self.glide.is_none()
            && self.jump.is_none()
            && self.reveal.is_none()
        {
            return;
        }
        if self.position != Position::Follow {
            self.position = position;
        }
        self.owed = 0.0;
        self.glide = None;
        self.jump = None;
        let Some(Reveal { from, .. }) = self.reveal.take() else {
            return;
        };
        if self.heads_to_hit() {
            self.unseen = Some(Unseen { from });
        } else if let Some(finding) = self.finding.as_mut().filter(|_| from.is_none()) {
            finding.leave(true);
        }
    }

    /// Its thumb is back where it was grabbed, and it at `position`, where it
    /// stood then: whatever the drag asked for is dropped.
    fn put_back(&mut self, position: Position) {
        self.leave_hit();
        self.position = position;
        self.owed = 0.0;
        self.glide = None;
        self.jump = None;
    }

    /// The screen shows the alternate buffer or not from `at` on. Its place
    /// on the main screen is set aside at the one switch, with the way its
    /// glide went by then, and taken back at the other; on the alternate
    /// screen it starts at the bottom. A jump not shown yet is dropped with
    /// what it would have spent, and no glide goes over.
    fn switch(&mut self, alt: bool, at: Duration) {
        self.fold(at);
        let jumped = self.jump.take().is_some();
        let place = if alt {
            self.aside = Some(Aside {
                position: self.position,
                owed: if jumped { 0.0 } else { self.owed },
            });
            None
        } else {
            self.aside.take()
        };
        (self.position, self.owed) =
            place.map_or((Position::Follow, 0.0), |place| (place.position, place.owed));
        self.reveal = None;
        self.scrolled = false;
    }

    /// The glide, if any, started anew at `at` (not before its start) from
    /// where it stands then, at the speed it has then: the distance it went
    /// is owed, and it goes on along the same curve to the same stop. One of a
    /// view that has not left the bottom yet waits as it is: its curve counts
    /// the time gone once the view is seated.
    fn rebase(&mut self, at: Duration) {
        if self.position == Position::Follow {
            return;
        }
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
/// order — and after them, for each view whose selection came to hold
/// something or nothing, whose pointer shows something else, or whose
/// search tells the page something else — that it is over, for one that
/// went while its view stays, its Find answered or not — that fact; then, for each view drawn anew
/// by anything but the pointer's own events, whose pointer holds nothing
/// over its text, a read of what lies under the pointer now: the text may
/// have moved under it. A view that is to stand where it was, on the same
/// screen, is not drawn anew: the frame it shows is refreshed, with only
/// what is laid over it made again. Every effect comes from here; [`work`] owes only
/// timers.
pub fn update(state: &Views, event: Event) -> Next<Views, Effect> {
    // The pointer's own events read what lies under it themselves.
    let reads = !matches!(event, Event::Pointer { .. } | Event::Under { .. });
    let seated = matches!(event, Event::Seated { .. });
    let answered = match event {
        Event::Seated { view, .. } | Event::Undrawn { view } => Some(view),
        _ => None,
    };
    let counted = match event {
        Event::CountLoaded { request, .. } | Event::CountFailed { request, .. } => Some(request),
        _ => None,
    };
    let paged = match event {
        Event::PageLoaded { request, .. } | Event::PageFailed { request, .. } => Some(request),
        _ => None,
    };
    let refresh = matches!(event, Event::Changed { .. } | Event::Blinked(_));
    // A glide folded or stopped goes where it went.
    let settles = seated || matches!(event, Event::Changed { .. } | Event::Stopped { .. });
    let wrote = matches!(event, Event::Wrote(Writer::Person));
    let switched = matches!(event, Event::Buffer { alt, .. } if state.switches(alt));
    let relaid = matches!(event, Event::Laid(_) | Event::Metrics(_) | Event::Scroller(_));
    // What its views show may be others with the same targets.
    let anew = relaid
        || matches!(
            event,
            Event::Changed { .. }
                | Event::Loaded { .. }
                | Event::Failed { .. }
                | Event::Dropped { .. }
                | Event::Jumped { .. }
                | Event::Unrefreshed { .. }
        );
    let wheel = match &event {
        Event::Scrolled { view, by, .. } | Event::Wheel { view, by, .. }
            if by.is_finite() && *by != 0.0 => Some((*view, *by > 0.0)),
        _ => None,
    };
    let mut next = decide(state, event);
    let Some(after) = &mut next.state else {
        return next;
    };
    // A person's write supersedes every target but one it leaves as it was,
    // waiting for its record. Seating consumes the current target without
    // asking for another one. What was asked of one buffer answers nothing of
    // the other.
    let scaled = state.metrics != after.metrics;
    let reset = wrote || scaled || switched;
    let held = after.held;
    let last = &mut after.last;
    let listed = &after.listed;
    let revision = after.geometry.revision;
    let mut before_draw = Vec::new();
    let mut after_draw = Vec::new();
    let mut moved = Vec::new();
    let mut vain = Vec::new();
    let mut freed = Vec::new();
    let opened = next.effects.iter().find_map(|effect| match effect {
        Effect::Opened { click, .. } => Some(*click),
        _ => None,
    });
    let read = next.effects.iter().find_map(|effect| match effect {
        Effect::SelectionRead { view, ended } => Some((*view, *ended)),
        _ => None,
    });
    let told: Vec<Effect> = after
        .rows
        .iter_mut()
        .flat_map(|(&view, row)| {
            let before = state.rows.get(&view);
            let hidden = relaid && state.shown(view) && !listed.contains(&view);
            // A write that moves it nowhere takes no record from it that it
            // waits for: nothing else would draw it.
            let waits_on = wrote && row.tail.is_none() && row.read.waiting().is_some();
            let renewed = !seated
                && ((reset && !waits_on)
                    || hidden
                    || before.is_none_or(|old| !row.same_target(old)));
            if let Some(intent) = &mut row.jump {
                intent.refresh(renewed, revision);
            }
            // A new target alone leaves the frame on screen as it was.
            if hidden || scaled || before.is_some_and(|old| old.grid != row.grid) {
                row.published = None;
                row.ahead = None;
            }
            if hidden {
                row.unreadable = false;
            }
            row.keep_ahead(revision);
            row.corners.keep_starts(revision);
            if renewed {
                if wrote {
                    row.withdraw_ahead();
                } else if let Some(old) = before {
                    row.turn_ahead(old);
                }
                let turn = wheel
                    .filter(|(id, _)| *id == view && !reset && !hidden)
                    .map(|(_, up)| up);
                if turn.is_some() {
                    // A synchronous Draw or ContinueRead can replace this
                    // source before its old request is withdrawn.
                    after_draw.extend(row.read.cancel(view));
                } else {
                    before_draw.extend(row.read.cancel(view));
                }
                *last = last.next();
                row.renew(*last);
                moved.push(view);
                row.wheel_up = turn;
                // Rebasing a glide on output must not retry a refused read.
                if !refresh || !matches!(row.read, FrameRead::Failed { .. }) {
                    row.read = FrameRead::Idle;
                }
                if !refresh {
                    row.corners.forgive();
                    row.tinting.forgive();
                }
                let moved_on = before.filter(|old| !reset && !hidden && row.moves_on(old));
                if let Some(old) = moved_on {
                    let same_way = row.same_way(old);
                    if row.position == Position::Follow && (held || same_way) {
                        row.tail = state.kept_tail(old);
                    }
                    if let Some(up) = turn.filter(|_| same_way) {
                        before_draw.extend(state.continue_wheel(view, old, row, up));
                    }
                }
                let leaves = row.position == Position::Follow
                    && row.jump.is_none()
                    && row.reveal.is_none();
                if held && leaves && row.tail.is_none() && row.owed > 0.0 {
                    // At the bottom, with nothing below: a draw would spend it
                    // at once, and the next move up is owed whole.
                    row.owed = 0.0;
                }
                // Only the screen tells whether one that comes down again
                // meets the bottom, as output may have moved it since.
                let asks = match row.tail {
                    None => row.owed < 0.0,
                    Some(_) => held && row.owed >= 0.0,
                };
                if leaves && asks && listed.contains(&view) {
                    before_draw.push(Effect::Anchor {
                        view,
                        attempt: row.attempt,
                    });
                }
            }
            if row.waits_for_gone_corner() || row.waits_for_gone_tints() {
                // Another corner, or other hits, may take the same record: the
                // read is withdrawn after the draw, which is a whole one,
                // though the view stands where it did.
                after_draw.extend(row.read.cancel(view));
                row.read = FrameRead::Idle;
                moved.push(view);
                vain.push(view);
            }
            row.forgive_gone_corner();
            // After the draw: the frame may have asked for the same record.
            after_draw.extend(before.and_then(|old| old.drops_ahead(view, Some(row))));
            if !settles && before.is_some_and(|old| !row.same_target(old)) {
                // The click was on what the view showed before.
                row.opening = None;
            }
            before_draw.extend(before.and_then(|old| old.unopened(Some(row), opened)));
            before_draw.extend(before.and_then(|old| old.drops(view, Some(row))));
            after_draw.extend(before.and_then(|old| old.drops_count(view, Some(row), counted)));
            after_draw.extend(before.and_then(|old| old.turns_page_read(view, Some(row), paged)));
            // Before the pages that are read now.
            before_draw.extend(before.and_then(|old| old.keeps_pages(view, row)));
            if before.is_some_and(Row::claimed) && !row.claimed() {
                // No link was looked for meanwhile.
                freed.extend(row.hovering.map(|pointer| Effect::Under { view, pointer }));
            }
            let ended = read.filter(|(of, _)| *of == view).map(|(_, ended)| ended);
            let settled = before.and_then(|old| old.settles(Some(row), ended));
            let dropped = settled
                .filter(|_| ended.is_none())
                .map(|ended| Effect::SelectionRead { view, ended });
            let offer = settled.and_then(|ended| row.offers(view, ended));
            let copies = row.copies();
            let had = std::mem::replace(&mut row.copyable, copies);
            let hover = before.map_or(Hover::default(), |before| before.hover);
            let selected = (copies != had).then_some(Effect::Selected { view, has: copies });
            let hovered = (row.hover != hover).then_some(Effect::Hovered {
                view,
                hover: row.hover,
            });
            let unread = before.is_some_and(|before| before.unreadable);
            let unreadable = (row.unreadable != unread).then_some(Effect::Unreadable {
                view,
                unreadable: row.unreadable,
            });
            let told = before
                .filter(|before| !before.answering)
                .and_then(|before| before.finding.as_ref());
            let found = match &row.finding {
                // Over, told or not yet: the page waits on no answer.
                None if row.offer.is_some() => None,
                None => before.and_then(Row::search_over),
                Some(_) if row.answering => None,
                Some(now) if told == Some(now) => None,
                Some(now) => Some(now.findings())
                    .filter(|findings| told.map(Finding::findings).as_ref() != Some(findings)),
            }
            .map(|findings| Effect::Found { view, findings });
            selected
                .into_iter()
                .chain(hovered)
                .chain(unreadable)
                .chain(found)
                .chain(dropped)
                .chain(offer)
        })
        .collect();
    // A frame whose read was withdrawn is made without it, whatever the event
    // draws: by the screen's change when one is to come.
    if !after.held && !after.changing {
        for view in vain {
            let drawn = next
                .effects
                .iter()
                .any(|effect| matches!(effect, Effect::Draw(draw) if draw.view == view));
            if !drawn {
                next.effects.extend(after.draw(view));
            }
        }
    }
    // The effects were built during the decision, before targets were
    // compared. A draw that moves nothing only refreshes the frame on
    // screen, whatever its view waits for, unless that frame lacks tints.
    next.effects = std::mem::take(&mut next.effects)
        .into_iter()
        .map(|effect| match effect {
            Effect::Draw(draw)
                if !anew
                    && !moved.contains(&draw.view)
                    && !after.rows.get(&draw.view).is_some_and(Row::owes_tints) =>
            {
                Effect::Refresh(draw)
            }
            effect => effect,
        })
        .collect();
    // Publish the attempt the row now holds on every other draw.
    let mut again = Vec::new();
    next.effects.retain_mut(|effect| {
        match effect {
            Effect::Draw(draw) => {
                let view = draw.view;
                let Some(row) = after.rows.get(&view) else {
                    return false;
                };
                if row.read.waiting().is_some() {
                    if !row.shows_other_tints() {
                        return false;
                    }
                    // The tints on screen go before the frame comes.
                    let refreshed = Effect::Refresh(draw.clone());
                    *effect = refreshed;
                    return true;
                }
                draw.attempt = row.attempt;
                if let Some(pointer) = row.hovering.filter(|_| reads) {
                    again.push(Effect::Under { view, pointer });
                }
            }
            // Gone and Free removed these rows before the comparison above.
            Effect::Gone(view) | Effect::Release(view) if !after.rows.contains_key(view) => {
                if let Some(row) = state.rows.get(view) {
                    before_draw.extend(row.read.cancel(*view));
                    before_draw.extend(row.drops_ahead(*view, None));
                    before_draw.extend(row.drops_count(*view, None, None));
                    before_draw.extend(row.turns_page_read(*view, None, None));
                    before_draw.extend(row.late_over(*view));
                    before_draw.extend(row.unreadable.then_some(Effect::Unreadable {
                        view: *view,
                        unreadable: false,
                    }));
                    before_draw.extend(row.unopened(None, opened));
                    before_draw.extend(row.drops(*view, None));
                    let ended = row.settles(None, None);
                    before_draw.extend(
                        ended.map(|ended| Effect::SelectionRead { view: *view, ended }),
                    );
                }
            }
            _ => {}
        }
        true
    });
    freed.retain(|under| !again.contains(under));
    again.extend(freed);
    if !before_draw.is_empty() {
        next.effects.splice(..0, before_draw);
    }
    next.effects.extend(after_draw);
    let late = after.settle_waits(state, answered, &next.effects);
    told.into_iter().chain(late).chain(again).fold(next, Next::run)
}

fn decide(state: &Views, event: Event) -> Next<Views, Effect> {
    match event {
        Event::Laid(listed) => laid(state, state.clone(), listed, false),
        Event::Gone(views) => gone(state, &views),
        Event::Metrics(metrics) if state.metrics == Some(metrics) => stay(),
        Event::Metrics(metrics) => {
            let next = Views {
                metrics: Some(metrics),
                ..state.clone()
            };
            let listed = next.laid.clone();
            laid(state, next, listed, true)
        }
        Event::Changed { at } => {
            let mut next = state.clone();
            next.changing = false;
            let wipes = next.geometry.wipes();
            for row in next.rows.values_mut() {
                row.rebase(at);
                if row.jump.is_some_and(|intent| intent.wiped_out(wipes)) {
                    row.give_up_jump();
                }
            }
            let mut going = taking::closed(&mut next);
            going.extend(opening::closed(&mut next));
            let shown = next.listed.clone();
            going.into_iter().fold(next.drawn_now(shown), Next::run)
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
            if !row.input {
                // Never the program's: the main screen's history scrolls,
                // as the screen scrolls a view; the alternate screen has
                // none, and a turn the screen does not read does nothing.
                let alt = state.buffer.is_some_and(|(alt, _)| alt);
                if alt || !mods.reads_wheel() {
                    return stay();
                }
                return state.scrolled_by(view, by, at);
            }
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
        Event::Scrolled { view, by, at } => state.scrolled_by(view, by, at),
        Event::Glided { view, v, at } => {
            // One the wheel took off the bottom may not be seated yet: it
            // glides from there once it is.
            let glides = state.rows.get(&view).is_some_and(|row| {
                let leaves = (row.owed < 0.0 || row.tail.is_some()) && row.jump.is_none();
                row.scrolled && (row.position != Position::Follow || leaves)
            });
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
            Some(row) if row.glide.is_some() => state.scrolled(view, |row| row.fold(at)),
            _ => stay(),
        },
        Event::Stopped { view, attempt } => match state.rows.get(&view).and_then(|row| row.glide) {
            Some(glide) if glide.attempt == attempt => {
                let stop = glide.segment.stops_at();
                state.scrolled(view, |row| row.fold(stop))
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
                // Even at zero offset, a pending draw may target the old
                // bottom or a search hit. No echo will redraw it for us.
                if !row.at_bottom()
                    || row.tail.is_some()
                    || row.reveal.is_some()
                    || row.jump.is_some()
                    || row.selects()
                {
                    moved.push(view);
                }
                row.position = Position::Follow;
                row.owed = 0.0;
                row.glide = None;
                row.jump = None;
                row.selection = None;
                row.taking = None;
                row.leave_hit();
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
            state.scrolled(view, |row| {
                row.leave_hit();
                row.fold(at);
                row.leave_jump(by);
                row.owed -= by;
            })
        }
        // Nothing is composed in a view without input.
        Event::Preedit { view, .. } if !state.takes_input(view) => stay(),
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
            // The view that had it and the one that has it draw the cursor
            // anew.
            let redrawn = state.focused.into_iter().chain(focused);
            state.focus_told(next.drawn(redrawn))
        }
        Event::Blinked(attempt) => match state.blink {
            Blink::Blinking { on, attempt: owed } if owed == attempt => {
                let mut next = state.clone();
                next.blink = Blink::Blinking {
                    on: !on,
                    attempt: next.attempt(),
                };
                let focused = next.focused;
                next.drawn(focused)
            }
            // A late timer, of a blink started anew or of a cursor steady
            // since.
            _ => stay(),
        },
        // Drawn by the screen's change that comes next.
        Event::Blinks(blinks) => match (blinks, state.blink) {
            (true, Blink::Blinking { .. }) | (false, Blink::Steady) => stay(),
            (true, Blink::Steady) => {
                let mut next = state.clone();
                next.blink = next.blinking();
                to(next)
            }
            (false, Blink::Blinking { .. }) => to(Views {
                blink: Blink::Steady,
                ..state.clone()
            }),
        },
        Event::Waiting {
            view,
            attempt,
            request,
            need,
            progress,
            laid,
        } => {
            if !state.shown(view)
                || !state.rows.get(&view).is_some_and(|row| {
                    row.attempt == attempt && row.read.accepts(request, need)
                })
            {
                return stay();
            }
            // A replacement is submitted to Reads under the same source.
            // Cancelling in between could withdraw a shared queued job.
            let mut next = state.clone();
            let mut handed = None;
            if let Some(row) = next.rows.get_mut(&view) {
                handed = row.hand_over(need);
                row.read = FrameRead::Waiting {
                    request,
                    need,
                    walk: progress.map(|progress| Arc::new(state.geometry.walk(*progress))),
                    laid,
                };
            }
            let next = to(next).run(Effect::RequestRead { view, request, need });
            let handed = handed.map(|request| Effect::CancelAhead { view, request });
            handed.into_iter().fold(next, Next::run)
        }
        Event::Loaded {
            view,
            attempt,
            request,
        }
        | Event::Failed {
            view,
            attempt,
            request,
        }
        | Event::Dropped {
            view,
            attempt,
            request,
        } => {
            let Some(target) = state.rows.get(&view) else {
                return stay();
            };
            let FrameRead::Waiting {
                request: current,
                need,
                ref walk,
                ref laid,
            } = target.read else {
                return stay();
            };
            if target.attempt != attempt || current != request {
                return stay();
            }
            let mut next = state.clone();
            let Some(row) = next.rows.get_mut(&view) else {
                return stay();
            };
            if matches!(event, Event::Loaded { .. }) {
                row.read = FrameRead::Loaded {
                    request,
                    walk: walk.clone(),
                };
                if !next.held {
                    return next.drawn([view]);
                }
                let draw = next.rows.get(&view).map(|row| next.hold_draw(view, row));
                draw.into_iter().map(Effect::Resume).fold(to(next), Next::run)
            } else if let Some(laid) = laid {
                // The rows read wait on, and are shown without it.
                row.read = FrameRead::Idle;
                match laid {
                    tinting::Laid::Corner(point) => row.corners.refuse(*point, need),
                    tinting::Laid::Tints(needle) => row.tinting.refuse(needle.clone(), need),
                }
                next.drawn([view])
            } else if let Some(reveal) = row.reveal.take() {
                // The hit cannot be shown: the view stays where it stands,
                // drawn there as output comes, and asks for that place anew.
                // Only the person's next step tries that hit again, or goes on
                // past one whose reads failed.
                row.read = FrameRead::Idle;
                let failed = matches!(event, Event::Failed { .. });
                let counted = (failed && !reveal.replaced).then_some(reveal.hit);
                // By what the person waits for now, before the search goes
                // back and asks for pages of its own.
                let unreached = row.unreached(view).filter(|_| failed);
                // A step that reads its page goes on from this hit all the
                // same; one that waits its turn goes from where it goes back.
                let steps = row.finding.as_ref().is_some_and(Finding::stepping);
                if steps && !row.steps_quietly() {
                    row.unseen = Some(Unseen { from: reveal.from });
                }
                let back = row
                    .finding
                    .as_ref()
                    .map(|finding| finding.back(reveal.from, counted));
                let mut asked = Vec::new();
                if let Some(change) = back {
                    next.search(view, change, &mut asked);
                }
                let next = next.asking(asked, view, true);
                unreached.into_iter().fold(next, Next::run)
            } else {
                // This transition also drops the walk, its input anchor and
                // the rows read for a frame it can no longer complete. The
                // draws dropped while it waited are made up for by one.
                let dropped = matches!(event, Event::Dropped { .. });
                row.read = FrameRead::Failed { need, dropped };
                row.unreadable |= !dropped;
                row.tail = None;
                row.gathering = None;
                row.tinting.drop_begun();
                next.drawn([view])
            }
        }
        Event::Seated {
            view,
            attempt,
            position,
            used,
            caret,
            thumb,
        } => {
            if !state
                .rows
                .get(&view)
                .is_some_and(|row| {
                    row.attempt == attempt && row.owed == used && row.read.waiting().is_none()
                })
            {
                return stay();
            }
            let mut next = state.clone();
            let Some(row) = next.rows.get_mut(&view) else {
                return stay();
            };
            row.position = position;
            row.unreadable = false;
            row.tail = None;
            row.reseated = false;
            row.gathering = None;
            row.tinting.drop_begun();
            row.wheel_up = None;
            if matches!(row.read, FrameRead::Continuing(_)) {
                row.read = FrameRead::Idle;
            }
            if let FrameRead::Loaded { walk, .. } = &mut row.read {
                *walk = None;
            }
            row.owed -= used;
            row.thumb = thumb;
            // Where the thumb was dragged to is where it stands now, and so
            // is what lies under a still pointer, read until now in the frame
            // from before.
            let jumped = row.jump.take().is_some();
            let under = row
                .hovering
                .filter(|_| jumped)
                .map(|pointer| Effect::Under { view, pointer });
            // So is the hit its search moved to: its glide stopped there.
            let revealed = row.reveal.take().is_some();
            if revealed {
                row.glide = None;
                if let Some(finding) = &mut row.finding {
                    finding.landed();
                }
            }
            if position == Position::Follow {
                // The place it glided from is gone: at the bottom, it
                // follows.
                row.glide = None;
            }
            let toward = row.heading(used).filter(|_| !jumped && !revealed);
            if position == Position::Follow {
                row.withdraw_ahead();
            }
            let look = toward.map(|toward| Effect::LookAhead {
                view,
                attempt,
                toward,
            });
            let next = next.caret_at(view, caret);
            under.into_iter().chain(look).fold(next, Next::run)
        }
        // Memory has not enough for it: what is laid over the frame on screen
        // is made again.
        Event::Undrawn { view } if state.refused_frame(view) => state.clone().drawn([view]),
        // Nothing but its wait changes, ended by the update itself unless the
        // view is found to lack something after all.
        Event::Undrawn { view } if state.awaits_draw(view) => to(state.clone()),
        Event::Undrawn { .. } => stay(),
        // What it waits for draws it whole.
        Event::Unrefreshed { view } if state.reads_frame(view) => stay(),
        Event::Unrefreshed { view } => state.clone().drawn([view]),
        Event::Late { view, wait } => awaited::lasted(state, view, wait),
        Event::Fell => {
            let mut next = Views {
                fallen: true,
                ..state.clone()
            };
            for row in next.rows.values_mut() {
                row.taking = None;
                row.opening = None;
                row.unreadable = false;
                // No height is counted any more.
                row.jump = None;
            }
            to(next)
        }
        Event::Ahead {
            view,
            attempt,
            toward,
            record,
        } => ahead::looked(state, view, attempt, toward, record),
        Event::AheadAnswered { view, request } => ahead::answered(state, view, request),
        Event::CountLoaded { view, request } => state.count_on(view, request, true),
        Event::CountFailed { view, request } => state.count_on(view, request, false),
        Event::PageLoaded { view, request } => {
            state.pages_on(view, |finding| finding.page_recorded(request, true))
        }
        Event::PageFailed { view, request } => {
            state.pages_on(view, |finding| finding.page_recorded(request, false))
        }
        Event::PageStopped { view, page, stop } => {
            let next = state.pages_on(view, |finding| finding.page_stopped(&page, stop));
            // A Find is drawn with its answer, which is not to come at once:
            // the tints of the one before go now.
            let now = next.state.as_ref().unwrap_or(state);
            let draw = (now.shows_other_tints(view) && !now.held && !now.changing)
                .then(|| now.draw(view))
                .flatten();
            draw.into_iter().fold(next, Next::run)
        }
        Event::PageOn { view, page } => state.pages_on(view, |finding| finding.page_on(&page)),
        Event::Refreshed { view, caret, thumb } => {
            let mut next = state.clone();
            let Some(row) = next.rows.get_mut(&view) else {
                return stay();
            };
            row.thumb = thumb;
            next.caret_at(view, caret)
        }
        Event::Jumped { wanted, answer } => jump::answered(state, wanted, answer),
        Event::Pointer {
            view,
            pointer,
            hit,
            tracking,
            thumb,
            seen,
        } => press::pointer(state, view, pointer, *hit, tracking, thumb, seen),
        Event::Heard { view, button } => press::heard(state, view, button),
        Event::Under {
            view,
            pointer,
            hit,
            tracking,
        } => press::under(state, view, pointer, *hit, tracking),
        Event::Sought {
            view,
            pointer,
            came,
        } => over::sought(state, view, pointer, came),
        Event::Took { view, ask, came } => taking::took(state, view, ask, came),
        Event::Settled { view } => taking::settled(state, view),
        Event::Clicked { view, click, shown } => opening::clicked(state, view, click, shown),
        Event::LinkCame { view, click, came } => opening::came(state, view, click, came),
        Event::OpenLapsed { view, click } => opening::lapsed(state, view, click),
        Event::TextLoaded { view, request } => recorded(state, view, request, true),
        Event::TextFailed { view, request } => recorded(state, view, request, false),
        Event::SelectAll { view, first, last } => state.changed(view, |row| {
            row.selection = Some(Selection::all(first, last));
            row.taking = None;
        }),
        Event::Buffer {
            alt,
            history,
            shifts,
            at,
        } => {
            let switched = state.switches(alt);
            let mut next = Views {
                buffer: Some((alt, history)),
                changing: true,
                ..state.clone()
            };
            let first = history.first;
            // Drawn by the screen's change that comes next.
            for row in next.rows.values_mut() {
                if switched {
                    row.switch(alt, at);
                    // Another buffer's lines: none of it is selected,
                    // searched, read ahead or waited for.
                    row.ahead = None;
                    row.awaited = None;
                    row.selection = None;
                    row.taking = None;
                    row.opening = None;
                    row.link = None;
                    row.over = over::Over::Idle;
                    row.finding = None;
                    row.offer = None;
                    row.answering = false;
                    row.clear_steps();
                    row.deferred = None;
                } else {
                    // The first line is told by the numbers of now.
                    row.carry(&shifts);
                    let had = row.selection.is_some();
                    row.selection = row.selection.and_then(|selection| selection.clamp(first));
                    if had && row.selection.is_none() {
                        row.taking = None;
                    }
                    row.link = row.link.take().filter(|link| link.start.line >= first);
                }
            }
            let searching: Vec<ViewId> = next
                .rows
                .iter()
                .filter(|(_, row)| row.finding.is_some())
                .map(|(&view, _)| view)
                .collect();
            let mut asked = Vec::new();
            for &view in &searching {
                let attempt = next.attempt();
                let Some(row) = next.rows.get(&view) else {
                    continue;
                };
                let Some(finding) = &row.finding else {
                    continue;
                };
                let mut change = finding.moved(history, &shifts, attempt);
                if row.steps_quietly() {
                    change = change.quietly(finding);
                }
                next.search(view, change, &mut asked);
            }
            for view in searching {
                next.continue_search(view, &mut asked);
            }
            asked.into_iter().fold(to(next), Next::run)
        }
        Event::Search { view, search } => match search {
            Search::Find { offered: true, .. } => offering::offered(state, view, search),
            search => searches(state, view, search),
        },
        Event::Offered { view, search } => offering::came(state, view, search),
        Event::Scanned {
            view,
            attempt,
            scanned,
        } => {
            if !state.pages_ready() {
                let expected = state
                    .rows
                    .get(&view)
                    .and_then(|row| row.finding.as_ref())
                    .is_some_and(|finding| finding.expects_scanned(attempt));
                if !expected {
                    return stay();
                }
                let mut next = state.clone();
                if let Some(row) = next.rows.get_mut(&view) {
                    row.deferred = Some((attempt, scanned));
                }
                return to(next);
            }
            let row = state.rows.get(&view);
            let Some(change) = row.and_then(|row| row.scanned(attempt, &scanned)) else {
                // A chunk of a search replaced or gone.
                return stay();
            };
            let mut next = state.clone();
            let mut asked = Vec::new();
            if let Some(row) = next.rows.get_mut(&view) {
                row.deferred = None;
            }
            let mut redraw = next.search(view, change, &mut asked);
            next.settle_step(view);
            redraw |= next.continue_search(view, &mut asked);
            next.asking(asked, view, redraw)
        }
        Event::Paged { view, page, scanned } => {
            let Some(change) = state.rows.get(&view).and_then(|row| {
                let finding = row.finding.as_ref()?;
                let change = finding.page_scanned(&page, &scanned)?;
                Some(if row.steps_quietly() {
                    change.quietly(finding)
                } else {
                    change
                })
            }) else {
                return stay();
            };
            let mut next = state.clone();
            let mut asked = Vec::new();
            let redraw = !next.changing;
            next.search(view, change, &mut asked);
            if let Some(row) = next.rows.get_mut(&view) {
                row.answering = false;
            }
            next.settle_step(view);
            next.continue_search(view, &mut asked);
            next.asking(asked, view, redraw)
        }
        Event::Scroller(style) if style == state.style => stay(),
        Event::Scroller(style) => {
            let next = Views {
                style,
                ..state.clone()
            };
            let listed = next.laid.clone();
            laid(state, next, listed, true)
        }
        Event::Dragging { view, attempt } => press::tick(state, view, attempt),
        Event::Lapsed { view, attempt } => match state.rows.get(&view).and_then(|row| row.press) {
            Some(Press::Select {
                pointer,
                beyond,
                tick,
                alt: Some(alt),
            }) if alt == attempt => {
                let mut next = state.clone();
                if let Some(row) = next.rows.get_mut(&view) {
                    row.press = Some(Press::Select {
                        pointer,
                        beyond,
                        tick,
                        alt: None,
                    });
                }
                to(next)
            }
            _ => stay(),
        },
        Event::Faded { view, attempt } => match state.rows.get(&view) {
            Some(row) if row.fade == Some(attempt) => state.changed(view, |row| row.fade = None),
            _ => stay(),
        },
        Event::Free => {
            let released: Vec<Effect> = state.rows.keys().copied().map(Effect::Release).collect();
            let freed = Views {
                rows: BTreeMap::new(),
                laid: Vec::new(),
                listed: Vec::new(),
                ..state.clone()
            };
            released.into_iter().fold(to(freed), Next::run)
        }
    }
}

/// The record `request` named for the text under `view`'s pointer is
/// `loaded`, or cannot be read: told to whichever reading waits for it.
fn recorded(
    state: &Views,
    view: ViewId,
    request: RequestId,
    loaded: bool,
) -> Next<Views, Effect> {
    opening::recorded(state, view, request, loaded)
        .or_else(|| taking::recorded(state, view, request, loaded))
        .unwrap_or_else(|| over::recorded(state, view, request, loaded))
}

/// The views `listed` laid out on `next` — `state` with the facts it is
/// counted with as they are now — as the routes lay them out, none twice:
/// each counted in cells from what it is measured by, with the display's
/// cell, scale and scrollbar track; shown, in order, each that holds a whole
/// cell either way, once the cell is known; every other view hidden, under
/// no pointer. A view shown that holds no whole cell any more is let go on
/// the display. Each view shown takes input or not: one that takes none any
/// more composes nothing, and the program is told of the focus anew when
/// the focused view's input changes. The first view shown sizes the
/// terminal: at another size than the terminal's, the terminal takes it
/// once the size settles, and its screen's change draws every shown view
/// then. Each view newly shown, of a new size or whose composition went is
/// drawn now — every shown one when `all` the facts it is drawn with
/// changed — with the screen as it stands, cut or with room to spare.
fn laid(state: &Views, mut next: Views, listed: Vec<Listed>, all: bool) -> Next<Views, Effect> {
    let facts = next
        .metrics
        .map(|metrics| cell_facts(metrics.cell, metrics.scale, next.style));
    let whole: Vec<(Listed, Grid)> = listed
        .iter()
        .filter_map(|&listed| {
            let fit = listed.measure.fit(&facts?);
            fit.whole.then_some((listed, fit.grid))
        })
        .collect();
    let shows = |view: ViewId| whole.iter().any(|(listed, _)| listed.view == view);
    let released: Vec<Effect> = listed
        .iter()
        .map(|listed| listed.view)
        .filter(|&view| state.shown(view) && !shows(view))
        .map(Effect::Release)
        .collect();
    next.laid = listed;
    // A view hidden is under no pointer: shown again, it takes none until
    // the pointer moves over it. What the program heard pressed in it is let
    // go of.
    let mut let_go = Vec::new();
    for (&view, row) in &mut next.rows {
        if !shows(view) {
            let_go.extend(press::let_go(state, view));
            row.heard = press::Heard::default();
            row.hovering = None;
            row.link = None;
            row.over = over::Over::Idle;
            row.taking = None;
            row.opening = None;
            row.hover = Hover::default();
        }
    }
    let mut order = Vec::new();
    let mut fresh = Vec::new();
    for &(Listed { view, input, .. }, grid) in &whole {
        order.push(view);
        let row = next
            .rows
            .entry(view)
            .or_insert_with(|| Row::new(grid, input));
        let composed = !input && row.preedit.take().is_some();
        if all || !state.shown(view) || row.grid != grid || composed {
            fresh.push(view);
        }
        row.grid = grid;
        row.input = input;
    }
    next.listed = order;
    let sized = match next.listed.first().and_then(|first| next.rows.get(first)) {
        Some(first) if first.grid != next.size => {
            let size = first.grid;
            next.size = size;
            Some(Effect::Size(size))
        }
        _ => None,
    };
    let Next {
        state: moved,
        effects,
    } = next.drawn(fresh);
    state.focus_told(Next {
        state: moved,
        effects: let_go
            .into_iter()
            .chain(released)
            .chain(sized)
            .chain(effects)
            .collect(),
    })
}

/// The views `views` forgotten whole: each one's row — its place, its
/// selection, its search, its glide and whatever the pointer holds in it —
/// and the screen's rows kept for it, its place in the layout's order and
/// in the list laid out anew as the display's facts change, and
/// the focus and the caret, when it had them; the program hears the focus
/// lost when it heard it, and the buttons it heard pressed there let go of.
/// Nothing is drawn or told of them, and nothing let
/// go on the display: the routes let it go. A view the terminal holds
/// nothing of changes nothing; the terminal's size is the next layout's,
/// which comes next.
fn gone(state: &Views, views: &[ViewId]) -> Next<Views, Effect> {
    let named = |view: ViewId| views.contains(&view);
    let rows: Vec<ViewId> = state
        .rows
        .keys()
        .copied()
        .filter(|&view| named(view))
        .collect();
    let holds = !rows.is_empty()
        || state.laid.iter().any(|listed| named(listed.view))
        || state.focused.is_some_and(named)
        || state.caret.is_some_and(|(view, _)| named(view));
    if !holds {
        return stay();
    }
    let mut next = state.clone();
    next.rows.retain(|&view, _| !named(view));
    next.laid.retain(|listed| !named(listed.view));
    next.listed.retain(|&view| !named(view));
    next.focused = next.focused.filter(|&view| !named(view));
    next.caret = next.caret.filter(|&(view, _)| !named(view));
    let let_go = rows.iter().flat_map(|&view| press::let_go(state, view));
    let unshown = rows.iter().copied().map(Effect::Gone);
    state.focus_told(let_go.chain(unshown).fold(to(next), Next::run))
}

/// What the page asks of `view`'s search, a Find of the query it has: a Find
/// replaces it — a new one, its reading under a new attempt, none while an
/// update is held, which the screen's next change starts, and nothing told
/// of it until the screen's lines are read; a step moves its current hit,
/// and an end ends it. A view drawn with the hits gone or moved to: a
/// Find's, as the answer to its rescan, when it asked one.
fn searches(state: &Views, view: ViewId, search: Search) -> Next<Views, Effect> {
    let Some(row) = state.rows.get(&view) else {
        return stay();
    };
    let mut next = state.clone();
    let mut asked = Vec::new();
    let redraw = match search {
        Search::Find {
            query,
            options,
            asked: count,
            ..
        } => {
            let attempt = next.attempt();
            let history = next.buffer.map_or(UNTOLD, |(_, history)| history);
            let mut change = Finding::find(count, &query, options, attempt, history);
            let reads = !change.pages.is_empty();
            if next.held {
                change.pages.clear();
            }
            let answered = !change.pages.is_empty();
            if let Some(row) = next.rows.get_mut(&view) {
                row.offer = None;
                row.answering = reads;
                row.reveal = None;
                row.clear_steps();
                row.deferred = None;
            }
            next.search(view, change, &mut asked) && !answered
        }
        Search::Older | Search::Newer => {
            let Some(finding) = &row.finding else {
                return stay();
            };
            let toward = if matches!(search, Search::Older) {
                Toward::Older
            } else {
                Toward::Newer
            };
            let queued = !next.pages_ready()
                || row.deferred.is_some()
                || !row.steps.is_empty()
                || finding.awaiting_pages()
                || finding.stepping();
            if queued {
                if let Some(row) = next.rows.get_mut(&view) {
                    row.steps.push(toward);
                }
                return to(next);
            }
            next.run_step(view, toward, true, &mut asked)
        }
        Search::End => {
            let drawn = row.finding.is_some();
            if !drawn && row.offer.is_none() {
                return stay();
            }
            if let Some(row) = next.rows.get_mut(&view) {
                row.finding = None;
                row.offer = None;
                row.answering = false;
                row.reveal = None;
                row.clear_steps();
                row.deferred = None;
            }
            drawn
        }
    };
    next.asking(asked, view, redraw)
}

/// The timers the views need: each gliding view's stop, the blink of the
/// view with the focus while it is shown and its cursor blinks, each drag
/// past a view's tick, the end of each Option+click's time, the end of a
/// click's wait for open frames, each scrollbar's fade, and each wait for a
/// frame turning late; each named by its attempt, its click or its wait, so
/// a late one changes nothing.
pub fn work(state: &Views) -> Owed<Effect, Event> {
    let owed = state
        .rows
        .iter()
        .fold(Owed::nothing(), |mut owed, (&view, row)| {
            if let Some(glide) = row.glide {
                owed = owed.after(
                    stops_after(glide.segment.v0),
                    Event::Stopped {
                        view,
                        attempt: glide.attempt,
                    },
                );
            }
            if let Some(Press::Select { tick, alt, .. }) = row.press {
                if let Some(attempt) = tick {
                    owed = owed.after(DRAG_TICK, Event::Dragging { view, attempt });
                }
                if let Some(attempt) = alt {
                    owed = owed.after(ALT_CLICK, Event::Lapsed { view, attempt });
                }
            }
            if let Some(attempt) = row.fade {
                owed = owed.after(FADE, Event::Faded { view, attempt });
            }
            if let Some(late) = row.turns_late(view) {
                owed = owed.after(LATE, late);
            }
            if let Some(opening) = row.opening.as_ref().filter(|opening| opening.runs_out()) {
                let click = opening.click();
                owed = owed.after(opening::OPEN_WAIT, Event::OpenLapsed { view, click });
            }
            owed
        });
    match (state.focused, state.blink) {
        (Some(view), Blink::Blinking { attempt, .. }) if state.shown(view) => {
            owed.after(state.phase, Event::Blinked(attempt))
        }
        _ => owed,
    }
}

/// `view`'s selection, when it has something in it, and the width it is
/// read at: what a copy of it reads.
pub fn selection(views: &Views, view: ViewId) -> Option<(Selection, usize)> {
    views.rows.get(&view)?.copied()
}

/// Whether what the person wrote through `view` — a key, typed text, a
/// paste of the pasteboard — is written to the program: through a view
/// that is shown and takes input, through one the views do not know yet, and when it
/// names no view.
pub fn writes(views: &Views, view: Option<ViewId>) -> bool {
    view.is_none_or(|view| views.takes_input(view))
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
/// than [`SCROLL_BOTTOM_EPSILON`] short of it — it follows them. A resize,
/// as a change of the view's own width, keeps the cell it stands by: its top
/// is the row that holds the cell now, the line's last for a cell past its
/// end. With none told it keeps its row, the line's last when the line has
/// fewer rows now. Only a pinned view glides. A view whose thumb was dragged
/// stands at the row as far down the rows above the bottom's, and owes
/// nothing.
///
/// A view whose search moved to a hit, from where it stands so, shows the
/// row the hit starts on as [`search::reveal`] says, its top a whole row
/// no lower than the bottom's, and is pinned there, revealed — at the
/// bottom's top too. What it owed is spent and its glide stops there; with
/// no history above the screen, it follows. A view standing revealed on its
/// row stays there, output or not — at the bottom too, no lower than its
/// top, where any other view follows — until the person moves it: by what
/// it owes, a glide or its thumb.
///
/// It counts every row held. A view of the main screen is seated the same by
/// steps from the row it stands on ([`relative`], [`revealing`]); this is for
/// the alternate one, which has no history.
pub fn seat(screen: &RenderView<'_>, draw: &Draw, wipes: u64) -> Seated {
    let rows = usize::from(draw.rows).max(1);
    let bottom = jump::bottom(screen.held() as u64, draw.rows) as usize;
    let row_pt = draw.metrics.and_then(|metrics| metrics.row_pt());
    let (from, stays, cell) = match (draw.jump, draw.position) {
        (Some(down), _) => ((jump::index(down, bottom as u64) as usize, 0.0), false, None),
        (None, Position::Follow) => ((bottom, 0.0), false, None),
        (
            None,
            Position::Pinned {
                top,
                cell,
                into,
                wipes: seen,
                ..
            },
        ) => {
            let index = match draw.position.anchor() {
                Some(point) => frame::locate(screen, point).map(|at| at.row),
                None => Some(screen.index_of(top)).filter(|&index| {
                    row_id(screen, index).is_some_and(|id| id.line == top.line)
                }),
            };
            if let Some(index) = index {
                ((index, into), draw.stays_revealed() && bottom > 0, cell)
            } else if wipes > seen {
                // ED3 or RIS took its line, and no reprint brought it back.
                ((bottom, 0.0), false, None)
            } else {
                // Evicted: the oldest row held.
                ((0, 0.0), false, None)
            }
        }
    };
    let by = if draw.jump.is_some() { 0.0 } else { draw.by };
    let (index, into) = moved(from.0, from.1, by, row_pt);
    if let Some(point) = draw.reveal {
        let top = frame::locate(screen, point)
            .map_or(index, |at| search::reveal(at.row, index, rows))
            .min(bottom);
        let position = match row_id(screen, top) {
            Some(top) if bottom > 0 => Position::Pinned {
                top,
                cell: None,
                into: 0.0,
                wipes,
                revealed: true,
            },
            _ => Position::Follow,
        };
        return draw.seated(position);
    }
    let index = if stays { index.min(bottom) } else { index };
    let at_bottom = !stays
        && match row_pt {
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
            cell: cell.filter(|_| by == 0.0 && index == from.0),
            into,
            wipes,
            revealed: stays,
        });
    draw.seated(position)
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
fn moved(index: usize, into: f64, by: f64, row_pt: Option<f64>) -> (usize, f64) {
    let (rows, into) = row_shift(into, by, row_pt);
    let index = index as i128 + i128::from(rows);
    if index < 0 {
        return (0, 0.0);
    }
    (usize::try_from(index).unwrap_or(usize::MAX), into)
}

/// Whole rows to move from the current row and points into the destination.
/// Without a measured row or a finite scroll, keep the current offset.
fn row_shift(into: f64, by: f64, row_pt: Option<f64>) -> (i64, f64) {
    let Some(row_pt) = row_pt.filter(|_| by.is_finite()) else {
        return (0, into);
    };
    let total = into + by;
    if !total.is_finite() {
        // A NaN offset lands at the very start.
        let rows = if total > 0.0 { i64::MAX } else { i64::MIN };
        return (rows, 0.0);
    }
    let remainder = total % row_pt;
    let rows = ((total - remainder) / row_pt).round() as i64;
    if remainder >= 0.0 {
        return (rows, remainder);
    }
    // Measure a negative remainder from the preceding row's top. A tiny
    // distance back can round to a whole row, leaving us at this row's top.
    let into = row_pt + remainder;
    if into < row_pt {
        (rows.saturating_sub(1), into)
    } else {
        (rows, 0.0)
    }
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
