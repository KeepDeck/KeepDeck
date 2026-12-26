//! What a selection takes under the pointer once its text is read: the word
//! or the line of a double or a triple click, the one a drag ended on, the
//! word of a right click.
//!
//! - **Cells first.** A press and a drag select by cells at once, whatever is
//!   read. A word or a line at hand comes with the pointer itself; one that is
//!   not is taken later ([`took`]), and a right click selects nothing until
//!   then.
//! - **The start, then the last end.** One text is read at a time. While the
//!   start waits, the drag's last boundary stands behind it, and none before
//!   it is read. Once the start is taken the end is read; with no start the
//!   selection stays by cells, and its end is not read either.
//! - **A release ends no wait.** A press does, a click that asks for a link
//!   too ([`super::opening`]), and whatever clears the selection, hides the
//!   view or lets it go.
//! - **What it waits for** is a record, asked for ahead of a link under a
//!   pointer ([`super::over`]), which is not looked for meanwhile, or the
//!   close of an open frame: the screen's change that shows it goes on with
//!   the reading. A record missing right after it was loaded is not asked for
//!   again.
//! - **Nothing read in doubt is taken.** Text that is not what was drawn, or
//!   cannot be read, leaves the cells.
//! - **Its end is told** ([`Ended`]), whatever it is: a copy and a Find of the
//!   selection wait for it. Until then the view says it has a selection.

use keepdeck_fsm::{stay, to, Next};

use super::{Effect, Row, ViewId, Views};
use crate::domain::reads::{Priority, RequestId, Reserve};
use crate::domain::selection::{Kind, Selection};
use crate::domain::under::{Grain, Taken};

/// What of a selection is read.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Part {
    /// What it starts on.
    Start,
    /// What the pointer is on, or was last.
    End,
    /// All of it: a right click's word.
    Whole,
}

/// A word or a line for a part of a selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ask {
    pub part: Part,
    pub grain: Grain,
    /// The selection's start is not read yet, and goes first.
    pub behind: bool,
}

/// What the reading for an [`Ask`] came to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Came {
    /// It stands behind the start's.
    Behind,
    /// It takes this record first.
    Missing(Reserve),
    /// It takes the close of the frame first.
    Open,
    Told(Taken),
    /// What was drawn is not there any more.
    Untold,
}

/// How the reading of a selection ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ended {
    /// The selection is what the pointer took.
    Whole,
    /// Its word or its line was not read: it stays by the cells it shows.
    Cells,
    /// Nothing waits for it any more: the selection is gone, or the person
    /// went on to something else.
    Dropped,
}

/// A selection's reading that is not over.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Taking {
    part: Part,
    grain: Grain,
    waits: Waits,
    /// The end's reading stands behind this one, the start's.
    behind: bool,
}

/// What a reading a press asked for waits for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Waits {
    Record {
        request: RequestId,
        reserve: Reserve,
    },
    /// The close of the frame.
    Frame,
    /// Nothing: it goes on, by this record if it waited for one.
    Going(Option<Reserve>),
}

impl Waits {
    pub(super) fn request(&self) -> Option<RequestId> {
        match self {
            Waits::Record { request, .. } => Some(*request),
            Waits::Frame | Waits::Going(_) => None,
        }
    }

    /// How it goes on if `answer`, a request answered, is the one it waits
    /// for and loaded its record; none when it waits for another, or for none.
    pub(super) fn answered(&self, answer: RequestId) -> Option<Waits> {
        match *self {
            Waits::Record { request, reserve } if request == answer => {
                Some(Waits::Going(Some(reserve)))
            }
            _ => None,
        }
    }

    /// Whether it goes on by `reserve`, loaded just now: missing all the
    /// same, that record is not asked for again.
    pub(super) fn had(&self, reserve: Reserve) -> bool {
        *self == Waits::Going(Some(reserve))
    }
}

impl Taking {
    /// The grain its start is read by, while that is what is read.
    pub(super) fn start(&self) -> Option<Grain> {
        (self.part == Part::Start).then_some(self.grain)
    }

    /// The request it waits for.
    pub(super) fn request(&self) -> Option<RequestId> {
        self.waits.request()
    }

    fn goes_on(&self, view: ViewId) -> Effect {
        let ask = Ask {
            part: self.part,
            grain: self.grain,
            behind: false,
        };
        Effect::Take { view, ask }
    }
}

impl Views {
    /// Whether some of `view`'s selection is still read.
    pub(crate) fn taking(&self, view: ViewId) -> bool {
        self.rows
            .get(&view)
            .is_some_and(|row| row.taking.is_some())
    }

    /// Whether the reading for `part` of `view`'s selection is to be kept.
    pub(crate) fn waits(&self, view: ViewId, part: Part) -> bool {
        let taking = self.rows.get(&view).and_then(|row| row.taking);
        taking.is_some_and(|taking| taking.part == part || (taking.behind && part == Part::End))
    }
}

impl Row {
    /// How the reading of its selection ended once it stands as `now`, or is
    /// gone: as `told`, else dropped. None while it goes on, or with none.
    pub(super) fn settles(&self, now: Option<&Row>, told: Option<Ended>) -> Option<Ended> {
        let goes_on = now.is_some_and(|row| row.taking.is_some());
        (self.taking.is_some() && !goes_on).then(|| told.unwrap_or(Ended::Dropped))
    }
}

/// `view`'s selection ends where the pointer has it, with no text to read
/// there: none read for its end before counts.
pub(super) fn settled(state: &Views, view: ViewId) -> Next<Views, Effect> {
    let Some(before) = state.rows.get(&view).and_then(|row| row.taking) else {
        return stay();
    };
    let start = before.start().map(|_| Taking {
        behind: false,
        ..before
    });
    if start == Some(before) {
        return stay();
    }
    let mut next = state.clone();
    if let Some(row) = next.rows.get_mut(&view) {
        row.taking = start;
    }
    let next = to(next);
    if start.is_some() {
        return next;
    }
    next.run(Effect::SelectionRead {
        view,
        ended: Ended::Whole,
    })
}

/// The reading for `ask` of `view`'s selection came to `came`.
pub(super) fn took(state: &Views, view: ViewId, ask: Ask, came: Came) -> Next<Views, Effect> {
    let Some(row) = state.rows.get(&view) else {
        return stay();
    };
    let before = row.taking;
    let waiting = |waits| Taking {
        part: ask.part,
        grain: ask.grain,
        waits,
        behind: before.is_some_and(|taking| taking.part == ask.part && taking.behind),
    };
    let mut selection = row.selection;
    let mut asks = None;
    let mut ended = Ended::Cells;
    let taking = match came {
        Came::Behind => before.map(|taking| Taking {
            behind: true,
            ..taking
        }),
        Came::Open => Some(waiting(Waits::Frame)),
        Came::Missing(reserve) => match before.map(|taking| taking.waits) {
            // A later end that takes the record asked for already.
            Some(waits @ Waits::Record { reserve: asked, .. }) if asked == reserve => {
                Some(waiting(waits))
            }
            Some(waits) if waits.had(reserve) => None,
            _ => {
                let request = RequestId(state.texts);
                asks = Some(Effect::ReadText {
                    view,
                    request,
                    reserve,
                    priority: Priority::Visible,
                });
                Some(waiting(Waits::Record { request, reserve }))
            }
        },
        Came::Untold => None,
        Came::Told(taken) => {
            let unit = match taken {
                Taken::Word(word) => word
                    .filter(|word| ask.part != Part::Whole || !word.blank)
                    .map(|word| word.unit),
                Taken::Line(line) => Some(line),
            };
            let end = before
                .filter(|taking| ask.part == Part::Start && taking.behind)
                .map(|_| Taking {
                    part: Part::End,
                    grain: ask.grain,
                    waits: Waits::Going(None),
                    behind: false,
                });
            match (ask.part, unit, selection) {
                (Part::Whole, Some(word), _) => {
                    selection = Some(Selection::new(word, Kind::Words, false));
                    ended = Ended::Whole;
                    None
                }
                (Part::End, Some(unit), Some(had)) => {
                    selection = Some(had.to(unit));
                    ended = Ended::Whole;
                    None
                }
                (Part::Start, Some(unit), Some(had)) => {
                    let whole = Selection::new(unit, ask.grain.kind(), false);
                    // A drag since has moved its end.
                    selection = Some(if had.head == had.anchor {
                        whole
                    } else {
                        whole.to(had.head)
                    });
                    asks = end.map(|end| end.goes_on(view));
                    ended = Ended::Whole;
                    end
                }
                _ => None,
            }
        }
    };
    let moved = selection != row.selection;
    if taking == before && !moved {
        return stay();
    }
    let mut next = state.clone();
    if matches!(asks, Some(Effect::ReadText { .. })) {
        next.texts += 1;
    }
    if let Some(row) = next.rows.get_mut(&view) {
        row.taking = taking;
        row.selection = selection;
    }
    let next = if moved {
        next.drawn([view])
    } else {
        to(next)
    };
    let over = before.is_some() && taking.is_none();
    asks.into_iter()
        .chain(over.then_some(Effect::SelectionRead { view, ended }))
        .fold(next, Next::run)
}

/// The record `view`'s selection waits for by `request` is `loaded`, and its
/// reading goes on, or it cannot be read; none when it waits for another.
pub(super) fn recorded(
    state: &Views,
    view: ViewId,
    request: RequestId,
    loaded: bool,
) -> Option<Next<Views, Effect>> {
    let taking = state.rows.get(&view)?.taking?;
    let waits = taking.waits.answered(request)?;
    let after = loaded.then_some(Taking { waits, ..taking });
    let mut next = state.clone();
    if let Some(row) = next.rows.get_mut(&view) {
        row.taking = after;
    }
    let effect = match after {
        Some(taking) => taking.goes_on(view),
        None => Effect::SelectionRead {
            view,
            ended: Ended::Cells,
        },
    };
    Some(to(next).run(effect))
}

/// The frame is closed: every reading of `views` that waited for that goes
/// on.
pub(super) fn closed(views: &mut Views) -> Vec<Effect> {
    let mut going = Vec::new();
    for (&view, row) in &mut views.rows {
        if let Some(taking) = &mut row.taking {
            if taking.waits == Waits::Frame {
                taking.waits = Waits::Going(None);
                going.push(taking.goes_on(view));
            }
        }
    }
    going
}
