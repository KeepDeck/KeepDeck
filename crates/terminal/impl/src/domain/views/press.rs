//! What the pointer does in a view, as xterm 5.5 does it:
//!
//! - **Over the scrollbar** — beside the grid, or along its right edge when
//!   the scrollbar is drawn over it, there only while it has a thumb and
//!   the program does not hear the mouse — a press stops the view where it
//!   is seen. On the thumb, as it is seen too, it drags it, and the view
//!   goes from the row it showed toward the ends of the history as the thumb
//!   goes from there toward the ends of its track ([`Hold`]); back where it
//!   was grabbed, the view stands where it did. On the track it pages toward
//!   the pointer, and a hit its search still goes to takes it no more, as
//!   when the wheel moves it. A press on a scrollbar not known as it is seen
//!   does nothing. Whether there is a thumb, a press and a click are told by the
//!   frame on screen; a move goes by the last one seated, which may not be
//!   there yet.
//! - **The program hears it** while it tracks the mouse in SGR, Shift is
//!   not held as a press goes down, or a move goes with no button, and the
//!   view takes input: each press it hears, its moves and its release are
//!   reported, Shift or not, and nothing else is done with them — the view
//!   does not move. It hears no move with a button held, and no release, of
//!   a press it did not hear. It heard a press once its report is written
//!   ([`heard`]): one the screen reports nothing of selects nothing either,
//!   and leaves a press of the same button heard before as it was. The rest
//!   of a press it heard is told at the edge of a screen a larger size waits
//!   to reach, for a pointer past it ([`onto_screen`]), so no release is
//!   lost there. A view hidden or gone hears no release: the buttons the
//!   program heard in it are let go of as it goes ([`let_go`]). A view without
//!   input reads the pointer as if the program did not track it.
//! - **The left button selects**: a click starts at the nearest boundary —
//!   a rectangle with Option held — a double click takes the word, a
//!   triple one the line; a drag takes what the pointer is on as it goes,
//!   by the kind it started with, and past the view's edge scrolls it each
//!   [`DRAG_TICK`], as the wheel does, and takes the edge row to its end or
//!   start (a rectangle keeps the column). With Shift, a click moves the selection's
//!   end to the pointer. A release of an Option+click within
//!   [`ALT_CLICK`] — no more than a cell selected, the view at the bottom,
//!   the view taking input — walks the shell's cursor to the cell.
//! - **The right button** takes the word under it, unless the selection
//!   holds the pointer or the word is spaces — not while the program hears
//!   the mouse.
//! - **A word or a line not in memory** is taken once it is read: until then
//!   the selection goes by cells ([`super::taking`]).
//! - **A move with no button** underlines the link under it — none while
//!   the view glides, or until a record of the history it takes is read
//!   ([`over`]) — and the cursor it shows follows
//!   ([`pointer::cursor`]); what lies under it is read again as the text
//!   moves under the still pointer ([`under`]). It also lets go of a press
//!   whose release was lost.

#[cfg(test)]
mod tests;

use std::sync::Arc;

use keepdeck_fsm::{stay, to, Next};
use keepdeck_vt::{MouseAction, MouseButton, MouseEvent};

use super::jump::{Grabbed, Intent};
use super::taking::{Ask, Part};
use super::{
    cell_at, css_px, over, Attempt, Effect, Metrics, Position, Press, Row, Seen, ViewId, Views,
    BAR_ZONE,
};
use crate::domain::display::ScrollerStyle;
use crate::domain::gesture::CssPoint;
use crate::domain::links::Found;
use crate::domain::pointer::{self, Action, Button, Hit, Hover, Pointer, TextHit};
use crate::domain::selection::{Kind, Selection, Unit};
use crate::domain::terminal::Grid;
use crate::domain::under::Grain;

/// What a pointer event over a view is read against.
struct Context {
    view: ViewId,
    metrics: Metrics,
    row_pt: f64,
    size: Grid,
    /// The size the terminal's screen has now: another than `size` while
    /// that waits to reach it.
    screen: Grid,
    style: ScrollerStyle,
    focused: bool,
    /// The program hears the mouse through the view: it tracks it, and the
    /// view takes input.
    tracking: bool,
    /// The person's input through the view reaches the program.
    input: bool,
    /// The screen's revision.
    revision: u64,
    /// How many times its history was wiped.
    wipes: u64,
}

/// A thumb as it was grabbed. A drag goes by it alone, whatever thumb the
/// frames drawn meanwhile have.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Hold {
    /// Where the pointer grabbed it along the track.
    y: f64,
    /// The points its top had to go, along a track `height` tall.
    span: f64,
    height: f64,
    /// Where the view stood, stopped by the press.
    home: Position,
    grabbed: Grabbed,
}

impl Hold {
    /// Whether the track, the view's width and the screen are those it was
    /// grabbed at.
    fn holds(&self, height: f64, cols: u16, revision: u64) -> bool {
        self.height == height && self.grabbed.holds(cols, revision)
    }

    /// Whether the thumb is where it was grabbed with the pointer at `y`: one
    /// with no way to go always is.
    fn rests(&self, y: f64) -> bool {
        y == self.y || self.span <= 0.0
    }

    /// Where the thumb goes with the pointer at `y`, not at rest, the history
    /// wiped `wipes` times by now.
    fn intent(&self, y: f64, wipes: u64) -> Intent {
        let down = self.grabbed.share() + (y - self.y) / self.span;
        Intent::led(down.clamp(0.0, 1.0), self.grabbed, wipes)
    }
}

/// The buttons the program heard go down and has not heard come up.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Heard {
    left: bool,
    middle: bool,
    right: bool,
    /// The pointer as it was last reported with a button.
    last: Option<Pointer>,
}

impl Heard {
    fn holds(mut self, button: Button) -> bool {
        self.of(button).is_some_and(|heard| *heard)
    }

    fn set(&mut self, button: Button, down: bool) {
        if let Some(heard) = self.of(button) {
            *heard = down;
        }
    }

    fn of(&mut self, button: Button) -> Option<&mut bool> {
        match button {
            Button::Left => Some(&mut self.left),
            Button::Middle => Some(&mut self.middle),
            Button::Right => Some(&mut self.right),
            Button::None => None,
        }
    }
}

/// What a pointer event did to a view's row: the effects it asks for, and
/// whether the view is drawn anew.
#[derive(Default)]
struct Done {
    effects: Vec<Effect>,
    redraw: bool,
}

/// What a pointer event over `view`, shown, is read against, the program
/// tracking the mouse or not; none before the display's cell is known.
fn context(state: &Views, view: ViewId, tracking: bool) -> Option<Context> {
    let metrics = state.metrics?;
    let row_pt = metrics.row_pt().filter(|_| state.shown(view))?;
    let input = state.takes_input(view);
    Some(Context {
        view,
        metrics,
        row_pt,
        size: state.size,
        screen: state.screen_size().unwrap_or(state.size),
        style: state.style,
        focused: state.focused == Some(view),
        tracking: tracking && input,
        input,
        revision: state.geometry.revision,
        wipes: state.geometry.wipes(),
    })
}

/// Whether `pointer` over `view` does anything with the text under it: a
/// press does, but on the scrollbar, and a move that selects. The scrollbar
/// held, the rest of a press the program heard and every release go by the
/// pointer alone, so they wait for no history; a move that holds nothing
/// takes the link there alone ([`takes_link`]). For a press, `thumb` is
/// whether the frame on screen has one.
pub(crate) fn reads_text(
    state: &Views,
    view: ViewId,
    pointer: Pointer,
    tracking: bool,
    thumb: bool,
) -> bool {
    let (Some(cx), Some(row)) = (context(state, view, tracking), state.rows.get(&view)) else {
        return false;
    };
    match (pointer.action, pointer.button) {
        (Action::Down, _) => !over_bar(&cx, row.grid, thumb, pointer.at),
        (Action::Move, Button::None) | (Action::Up, _) => false,
        (Action::Move, _) => matches!(row.press, Some(Press::Select { .. })),
    }
}

/// What `pointer` over `view` takes whole at `text`, for which part of the
/// selection; none when the cells there are enough.
pub(crate) fn takes(
    state: &Views,
    view: ViewId,
    pointer: Pointer,
    tracking: bool,
    text: &TextHit,
) -> Option<Ask> {
    let cx = context(state, view, tracking)?;
    let row = state.rows.get(&view)?;
    let ask = |part, grain| Ask {
        part,
        grain,
        behind: false,
    };
    match (pointer.action, pointer.button) {
        (Action::Down, _) if reports(&cx, pointer) => None,
        (Action::Down, Button::Left) => match (extended(row, &cx, pointer), pointer.clicks) {
            (Some(selection), _) => ending(selection.kind, text).map(|grain| ask(Part::End, grain)),
            (None, 0 | 1) => None,
            (None, 2) => Some(ask(Part::Start, Grain::Word)),
            (None, _) => Some(ask(Part::Start, Grain::Line)),
        },
        (Action::Down, Button::Right) => {
            (!cx.tracking && !held(row, text)).then(|| ask(Part::Whole, Grain::Word))
        }
        // What the program hears moves no selection.
        (Action::Move, button) if !row.heard.holds(button) => {
            let start = row.taking.and_then(|taking| taking.start());
            let kind = match start {
                Some(grain) => grain.kind(),
                None => row.selection?.kind,
            };
            ending(kind, text).map(|grain| Ask {
                behind: start.is_some(),
                ..ask(Part::End, grain)
            })
        }
        _ => None,
    }
}

/// Whether `pointer` over `view` shows the link under it: it holds nothing
/// and is over the text, which does not glide under it, and nothing a press
/// asked for is still read there.
pub(crate) fn takes_link(state: &Views, view: ViewId, pointer: Pointer, tracking: bool) -> bool {
    context(state, view, tracking)
        .zip(state.rows.get(&view))
        .is_some_and(|(cx, row)| {
            pointer.free()
                && !over_bar(&cx, row.grid, row.thumb.is_some(), pointer.at)
                && within(&cx, row.grid, pointer)
                && row.glide.is_none()
                && !row.claimed()
        })
}

/// Whether a click at `at` of `view`, shown, is for its text and not for the
/// scrollbar over it, the frame on screen with a `thumb` or not.
pub(crate) fn over_text(
    state: &Views,
    view: ViewId,
    at: CssPoint,
    tracking: bool,
    thumb: bool,
) -> bool {
    context(state, view, tracking)
        .zip(state.rows.get(&view))
        .is_some_and(|(cx, row)| !over_bar(&cx, row.grid, thumb, at))
}

/// The pointer over `view`: what it does there, the view drawn anew when
/// what it shows changed.
pub(super) fn pointer(
    state: &Views,
    view: ViewId,
    pointer: Pointer,
    hit: Box<Hit>,
    tracking: bool,
    thumb: bool,
    seen: Option<Seen>,
) -> Next<Views, Effect> {
    let Some(cx) = context(state, view, tracking) else {
        return stay();
    };
    let mut next = state.clone();
    let mut last = next.last;
    let Some(row) = next.rows.get_mut(&view) else {
        return stay();
    };
    let done = handle(row, &mut last, &cx, pointer, *hit, thumb, seen);
    next.last = last;
    let drawn = if done.redraw {
        next.drawn([view])
    } else {
        to(next)
    };
    done.effects.into_iter().fold(drawn, Next::run)
}

/// The program heard `button` go down in `view`: its moves and its release
/// are the program's too.
pub(super) fn heard(state: &Views, view: ViewId, button: Button) -> Next<Views, Effect> {
    let mut next = state.clone();
    let Some(row) = next.rows.get_mut(&view) else {
        return stay();
    };
    row.heard.set(button, true);
    to(next)
}

/// The releases of the buttons the program heard go down in `view`, shown
/// until now, where the pointer last was: a view hidden or gone hears none.
pub(super) fn let_go(state: &Views, view: ViewId) -> Vec<Effect> {
    let heard = state.rows.get(&view).map(|row| row.heard);
    let (Some(cx), Some(heard)) = (context(state, view, false), heard) else {
        return Vec::new();
    };
    let Some(last) = heard.last else {
        return Vec::new();
    };
    [Button::Left, Button::Middle, Button::Right]
        .into_iter()
        .filter(|&button| heard.holds(button))
        .map(|button| {
            let released = Pointer {
                button,
                action: Action::Up,
                clicks: 0,
                ..last
            };
            report(&cx, onto_screen(&cx, released))
        })
        .collect()
}

/// What lies under `view`'s still `pointer`, read again as the view's text
/// moved under it: the link there and the cursor it shows — for a pointer
/// that is still the last told over the view, holding nothing.
pub(super) fn under(
    state: &Views,
    view: ViewId,
    pointer: Pointer,
    hit: Hit,
    tracking: bool,
) -> Next<Views, Effect> {
    let Some(cx) = context(state, view, tracking) else {
        return stay();
    };
    let mut next = state.clone();
    let Some(row) = next.rows.get_mut(&view) else {
        return stay();
    };
    if row.hovering != Some(pointer) || row.press.is_some() {
        // The pointer went on, or pressed, since.
        return stay();
    }
    let mut done = Done::default();
    let over = bar_under(row, &cx, pointer, &mut done);
    let before = row.link.clone();
    hovered(row, &cx, pointer, hit.link, over);
    if done.redraw || row.link != before {
        next.drawn([view])
    } else {
        to(next)
    }
}

/// A tick of a drag past `view`: while its selection's pointer stays past
/// the view, shown, it scrolls by the drag's lines and the pointer is read
/// again where the view stands then — a hidden view owes nothing.
pub(super) fn tick(state: &Views, view: ViewId, attempt: Attempt) -> Next<Views, Effect> {
    let (Some(row), Some(row_pt)) = (
        state.rows.get(&view),
        state.metrics.and_then(|metrics| metrics.row_pt()),
    ) else {
        return stay();
    };
    let Some(Press::Select {
        pointer,
        beyond,
        tick: Some(tick),
        alt,
    }) = row.press
    else {
        return stay();
    };
    if tick != attempt {
        // A late tick of a drag gone on or over.
        return stay();
    }
    let mut next = state.clone();
    let scrolls = beyond != 0 && row.selection.is_some() && state.shown(view);
    let tick = scrolls.then(|| next.attempt());
    let fade = if scrolls { next.fade() } else { None };
    let Some(row) = next.rows.get_mut(&view) else {
        return stay();
    };
    row.press = Some(Press::Select {
        pointer,
        beyond,
        tick,
        alt,
    });
    if !scrolls {
        return to(next);
    }
    row.leave_hit();
    // Positive down, toward newer output.
    row.owed += f64::from(beyond) * row_pt;
    row.fade = fade.or(row.fade);
    next.drawn([view]).run(Effect::Hit { view, pointer })
}

fn handle(
    row: &mut Row,
    last: &mut Attempt,
    cx: &Context,
    pointer: Pointer,
    hit: Hit,
    thumb: bool,
    seen: Option<Seen>,
) -> Done {
    let mut attempt = || {
        *last = last.next();
        *last
    };
    let mut done = Done::default();
    let over = bar_under(row, cx, pointer, &mut done);
    let before = (row.selection, row.link.clone());
    // A move with no button held: a press still held lost its release. A
    // press of any button takes the place of the one held.
    if pointer.free() || pointer.action == Action::Down {
        if let Some(press) = row.press.take() {
            if matches!(press, Press::Thumb { .. } | Press::Track) {
                let_go_bar(row, &mut attempt, cx, &mut done);
            }
        }
    }
    match (pointer.action, row.press) {
        (Action::Down, _) => {
            row.taking = None;
            row.opening = None;
            let on_bar = over_bar(cx, row.grid, thumb, pointer.at);
            if on_bar && pointer.button == Button::Left {
                row.heard.set(pointer.button, false);
                bar(row, &mut attempt, cx, pointer, seen, &mut done);
            } else {
                down(row, &mut attempt, cx, pointer, &hit, &mut done);
            }
        }
        // The program heard the press: it hears the rest of it, whatever
        // Shift or another button does meanwhile.
        (Action::Move | Action::Up, press) if row.heard.holds(pointer.button) => {
            done.effects.push(report(cx, onto_screen(cx, pointer)));
            row.heard.last = Some(pointer);
            if pointer.action == Action::Up {
                row.heard.set(pointer.button, false);
                if press == Some(Press::Report) {
                    row.press = None;
                }
            }
        }
        // The left button alone holds these: another let go ends none.
        (Action::Up, Some(Press::Select { .. } | Press::Thumb { .. } | Press::Track))
            if pointer.button != Button::Left => {}
        (Action::Move, Some(Press::Select { .. })) | (Action::Up, Some(Press::Select { .. })) => {
            drag(row, &mut attempt, cx, pointer, &hit, &mut done);
        }
        // Only a move along the track drags: the view stays where the press
        // stopped it until then.
        (Action::Move, Some(Press::Thumb { grab, y, hold })) if pointer.at.y != y => {
            let y = pointer.at.y;
            let height = f64::from(row.grid.rows) * cx.row_pt;
            let hold = hold.filter(|hold| hold.holds(height, row.grid.cols, cx.revision));
            row.press = Some(Press::Thumb { grab, y, hold });
            if let Some(hold) = hold.filter(|hold| hold.rests(y)) {
                row.put_back(hold.home);
                done.redraw = true;
            } else {
                let intent = match hold {
                    Some(hold) => hold.intent(y, cx.wipes),
                    None => Intent::to(share(row, height, y - grab), cx.wipes),
                };
                if row.jump.map(|intent| intent.down()) != Some(intent.down()) {
                    row.leave_hit();
                    row.jump = Some(intent);
                    row.owed = 0.0;
                    row.glide = None;
                    done.redraw = true;
                }
            }
        }
        (Action::Up, Some(Press::Thumb { .. } | Press::Track)) => {
            row.press = None;
            let_go_bar(row, &mut attempt, cx, &mut done);
        }
        (Action::Move, Some(Press::Thumb { .. } | Press::Track)) => {}
        // With a button held, or let go, it is the rest of a press the
        // program never heard.
        (Action::Move | Action::Up, Some(Press::Report) | None) => {
            if pointer.button == Button::None && reports(cx, pointer) {
                done.effects.push(report(cx, pointer));
            }
        }
    }
    if let Some(text) = hit.text.filter(|_| row.selection != before.0) {
        row.stand_corner(&text, cx.revision);
    }
    hovered(row, cx, pointer, hit.link, over);
    done.redraw |= row.selection != before.0 || row.link != before.1;
    done
}

/// How far down its way `row`'s thumb, as it was last drawn, is with its top
/// at `top` along a track `height` tall; at its start with no way to go.
fn share(row: &Row, height: f64, top: f64) -> f64 {
    let thumb = row.thumb.map_or(1.0, |thumb| f64::from(thumb.height));
    let span = height * (1.0 - thumb);
    if span > 0.0 {
        (top / span).clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// Whether `pointer` is over `row`'s scrollbar, kept in the row: a
/// scrollbar over the content is drawn anew as the pointer comes over it or
/// leaves it.
fn bar_under(row: &mut Row, cx: &Context, pointer: Pointer, done: &mut Done) -> bool {
    let over = over_bar(cx, row.grid, row.thumb.is_some(), pointer.at);
    if row.over_bar != over {
        row.over_bar = over;
        done.redraw |= cx.style == ScrollerStyle::Overlay;
    }
    over
}

/// The thumb or the track let go: a scrollbar over the content fades from
/// now.
fn let_go_bar(row: &mut Row, attempt: &mut impl FnMut() -> Attempt, cx: &Context, done: &mut Done) {
    if cx.style == ScrollerStyle::Overlay {
        row.fade = Some(attempt());
    }
    done.redraw = true;
}

/// What `row`'s pointer shows after `pointer`, over the scrollbar or not
/// (`over`). A pointer that holds nothing over the text takes the `link`
/// under it — none while the view glides, as its text moves under the
/// pointer — and is kept, to read again where the view stands as it is
/// drawn anew; any other is not, and nothing is read for it any more. A
/// press leaves the link it was over, and so does a click still waiting for
/// its own.
fn hovered(row: &mut Row, cx: &Context, pointer: Pointer, link: Option<Found>, over: bool) {
    row.hovering = None;
    let still = row.glide.is_none();
    if pointer.free() && row.press.is_none() {
        let inside = !over && within(cx, row.grid, pointer);
        let link = link.filter(|_| inside && still);
        let waits = row.opening.is_some() && inside && still;
        if !waits && link.as_ref() != row.link.as_deref() {
            row.link = link.map(Arc::new);
        }
        row.hovering = inside.then_some(pointer);
    }
    if row.hovering.is_none() || !still {
        row.over = over::Over::Idle;
    }
    row.hover = Hover {
        cursor: pointer::cursor(
            over,
            row.link.is_some(),
            pointer.mods.alt && cx.focused,
            cx.tracking,
        ),
        link: row.link.is_some(),
    };
}

/// A press off the scrollbar: the program's while it hears the mouse — and
/// all of it then, kept as such — else a selection's start. One that is not
/// the program's ends whatever press of its button was heard before.
fn down(
    row: &mut Row,
    attempt: &mut impl FnMut() -> Attempt,
    cx: &Context,
    pointer: Pointer,
    hit: &Hit,
    done: &mut Done,
) {
    if reports(cx, pointer) {
        done.effects.push(report(cx, pointer));
        row.heard.last = Some(pointer);
        row.press = Some(Press::Report);
        return;
    }
    row.heard.set(pointer.button, false);
    let Some(text) = hit.text else {
        return;
    };
    match pointer.button {
        Button::Left => {
            row.selection = match extended(row, cx, pointer) {
                Some(selection) => Some(selection.to(head(&selection, &text, row.grid.cols))),
                None => match pointer.clicks {
                    0 | 1 => {
                        let rect = pointer.mods.alt;
                        let unit = match rect {
                            true => text.corner(row.grid.cols),
                            false => Unit::at(text.point),
                        };
                        Some(Selection::new(unit, Kind::Cells, rect))
                    }
                    clicks => {
                        let taken = match clicks {
                            2 => text.word.map(|word| (word.unit, Kind::Words)),
                            _ => text.line.map(|line| (line, Kind::Lines)),
                        };
                        let (unit, kind) = taken.unwrap_or((Unit::at(text.point), Kind::Cells));
                        Some(Selection::new(unit, kind, false))
                    }
                },
            };
            // The time an Option+click walks the cursor in: never through a
            // view without input.
            let alt = (pointer.mods.alt && !cx.tracking && cx.input).then(&mut *attempt);
            row.press = Some(Press::Select {
                pointer,
                beyond: 0,
                tick: None,
                alt,
            });
        }
        Button::Right if !cx.tracking => {
            let held = held(row, &text);
            if let Some(word) = text.word.filter(|word| !word.blank && !held) {
                row.selection = Some(Selection::new(word.unit, Kind::Words, false));
            }
        }
        Button::Right | Button::Middle | Button::None => {}
    }
}

/// A move or a release while a selection is pressed.
fn drag(
    row: &mut Row,
    attempt: &mut impl FnMut() -> Attempt,
    cx: &Context,
    pointer: Pointer,
    hit: &Hit,
    done: &mut Done,
) {
    let Some(Press::Select {
        beyond, tick, alt, ..
    }) = row.press
    else {
        return;
    };
    if pointer.action == Action::Up {
        row.press = None;
        // A word or a line still read is more than a cell.
        let small =
            row.taking.is_none() && row.selection.is_none_or(|selection| selection.small());
        if alt.is_some() && pointer.mods.alt && small && row.at_bottom() {
            done.effects
                .push(Effect::Cursor(cell_at(pointer.at, cx.metrics, cx.size)));
        }
        return;
    }
    let beyond = hit.text.map_or(beyond, |text| text.beyond);
    if let (Some(selection), Some(text)) = (row.selection, hit.text) {
        row.selection = Some(selection.to(head(&selection, &text, row.grid.cols)));
    }
    // Ticks go on, every DRAG_TICK from the first, while it stays past.
    let tick = match beyond {
        0 => None,
        _ => tick.or_else(|| Some(attempt())),
    };
    row.press = Some(Press::Select {
        pointer,
        beyond,
        tick,
        alt,
    });
}

/// The selection a press of the left button moves the end of: with Shift,
/// the one there is.
fn extended(row: &Row, cx: &Context, pointer: Pointer) -> Option<Selection> {
    row.selection
        .filter(|_| pointer.mods.shift && !cx.tracking)
}

/// Whether `row`'s selection holds the pointer at `text`.
fn held(row: &Row, text: &TextHit) -> bool {
    row.selection
        .is_some_and(|selection| row.selects() && selection.holds(text.point))
}

/// What the end of a selection of `kind` takes whole at `text`: past the
/// view's edge no word, as the edge row's own end is taken ([`head`]).
fn ending(kind: Kind, text: &TextHit) -> Option<Grain> {
    Grain::of(kind).filter(|grain| *grain == Grain::Line || text.beyond == 0)
}

/// What `selection`'s end takes under `text`: by its kind; past the view's
/// edge, the edge row's end or start — a rectangle keeps the column, in a view
/// `cols` wide. A row that cannot be read as it is seen gives its cells alone.
fn head(selection: &Selection, text: &TextHit, cols: u16) -> Unit {
    if selection.rect {
        return text.corner(cols);
    }
    if let Some(line) = text.line.filter(|_| selection.kind == Kind::Lines) {
        return line;
    }
    let edge = match text.beyond {
        0 => None,
        beyond if beyond > 0 => Some(text.row.end),
        _ => Some(text.row.start),
    };
    match (edge, selection.kind) {
        (Some(edge), _) => Unit::at(edge),
        (None, Kind::Words) => text.word.map_or(Unit::at(text.point), |word| word.unit),
        (None, _) => Unit::at(text.point),
    }
}

/// A press of the left button on the scrollbar: the view stops where it is
/// seen, and the thumb seen there is grabbed, or the track paged toward the
/// pointer. With no thumb known as it is seen the press only holds, so the
/// program does not hear the rest of it.
fn bar(
    row: &mut Row,
    attempt: &mut impl FnMut() -> Attempt,
    cx: &Context,
    pointer: Pointer,
    seen: Option<Seen>,
    done: &mut Done,
) {
    let Some(Seen { thumb, position }) = seen else {
        row.press = Some(Press::Track);
        return;
    };
    let height = f64::from(row.grid.rows) * cx.row_pt;
    let top = f64::from(thumb.top) * height;
    let bottom = top + f64::from(thumb.height) * height;
    let y = pointer.at.y;
    let grabs = (top..=bottom).contains(&y);
    if !grabs {
        // The track moves the view, as the wheel does.
        row.leave_hit();
    }
    row.stop(position);
    if grabs {
        let span = height * (1.0 - f64::from(thumb.height));
        let share = if span > 0.0 { top / span } else { 0.0 };
        let hold = Hold {
            y,
            span,
            height,
            home: row.position,
            grabbed: Grabbed::new(position, share, row.grid.cols, cx.revision),
        };
        row.press = Some(Press::Thumb {
            grab: y - top,
            y,
            hold: Some(hold),
        });
    } else {
        row.press = Some(Press::Track);
        // A page: the view's rows less one, as the page keys go.
        let page = f64::from(row.grid.rows.saturating_sub(1)) * cx.row_pt;
        row.owed += if y < top { -page } else { page };
        if cx.style == ScrollerStyle::Overlay {
            row.fade = Some(attempt());
        }
    }
    done.redraw = true;
}

/// Whether the program hears a press or a move that holds nothing: it
/// tracks the mouse in SGR through a view that takes input, and Shift is
/// not held.
fn reports(cx: &Context, pointer: Pointer) -> bool {
    cx.tracking && !pointer.mods.shift
}

/// The report of `pointer` at its cell of the terminal's screen, a press's
/// to be told of once it is written.
fn report(cx: &Context, pointer: Pointer) -> Effect {
    let cell = cell_at(pointer.at, cx.metrics, cx.size);
    let event = MouseEvent {
        col: cell.col,
        row: cell.row,
        x: css_px(pointer.at.x),
        y: css_px(pointer.at.y),
        button: match pointer.button {
            Button::Left => MouseButton::Left,
            Button::Middle => MouseButton::Middle,
            Button::Right => MouseButton::Right,
            Button::None => MouseButton::None,
        },
        action: match pointer.action {
            Action::Down => MouseAction::Down,
            Action::Move => MouseAction::Move,
            Action::Up => MouseAction::Up,
        },
        mods: pointer.mods,
    };
    Effect::Report {
        event,
        press: (pointer.action == Action::Down).then_some((cx.view, pointer.button)),
    }
}

/// `pointer` on the terminal's screen as it is now: on its last point along
/// each axis a larger size waits for, where the pointer is past it. Along
/// the others it stays where it is, as its cell is on the screen there
/// ([`cell_at`]).
fn onto_screen(cx: &Context, mut pointer: Pointer) -> Pointer {
    if cx.screen.cols < cx.size.cols {
        pointer.at.x = pointer.at.x.min(grid_width(cx, cx.screen) - 1.0);
    }
    if cx.screen.rows < cx.size.rows {
        let height = f64::from(cx.screen.rows) * cx.row_pt;
        pointer.at.y = pointer.at.y.min(height - 1.0);
    }
    pointer
}

/// The width, in points, of a view of `grid`'s cells.
fn grid_width(cx: &Context, grid: Grid) -> f64 {
    f64::from(grid.cols) * cx.metrics.cell_pt().unwrap_or(0.0)
}

/// Whether `pointer` is over a view of `grid`'s cells.
fn within(cx: &Context, grid: Grid, pointer: Pointer) -> bool {
    let (x, y) = (pointer.at.x, pointer.at.y);
    let height = f64::from(grid.rows) * cx.row_pt;
    (0.0..grid_width(cx, grid)).contains(&x) && (0.0..height).contains(&y)
}

/// Whether `at` is over the scrollbar of a view of `grid`'s cells: its track
/// beside the grid, or the strip along the grid's right edge it is drawn
/// over — the strip is the text's while there is no `thumb` to take, or the
/// program hears the mouse.
fn over_bar(cx: &Context, grid: Grid, thumb: bool, at: CssPoint) -> bool {
    let width = grid_width(cx, grid);
    let height = f64::from(grid.rows) * cx.row_pt;
    let along = match cx.style {
        ScrollerStyle::Legacy => width..width + cx.style.track(),
        ScrollerStyle::Overlay if !thumb || cx.tracking => return false,
        ScrollerStyle::Overlay => (width - BAR_ZONE).max(0.0)..width,
    };
    along.contains(&at.x) && (0.0..height).contains(&at.y)
}
