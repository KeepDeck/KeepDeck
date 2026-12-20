//! What a copy takes of a terminal's lines, and its text gathered from them
//! a part at a time.

use std::ops::ControlFlow;

use keepdeck_vt::{HeldPart, Snapshot, VtEmulator};

use crate::domain::clipboard::{Clip, Refused, Text};
use crate::domain::selection::{self, Selection, Unit};

/// What a copy takes of the shown buffer, its frame closed.
pub enum Taken {
    /// Lines as they stand, to gather the text from part by part.
    Lines(Gathering, Snapshot),
    /// The text itself: a rectangle's is read at once.
    Text(Result<Option<Clip>, Refused>),
}

/// A copy's text gathered from its lines' parts, the oldest first.
pub struct Gathering {
    /// The stretch of the lines it takes; all of them with none.
    stretch: Option<Unit>,
    text: Text,
}

/// `screen`'s whole shown buffer: the history and the screen, or the
/// alternate screen alone.
pub fn buffer(screen: &mut VtEmulator) -> Taken {
    let first = screen.view().first();
    Taken::Lines(Gathering::of(None), screen.snapshot(first, None))
}

/// What `selection` takes of `screen`, read at `width` for a rectangle.
pub fn selected(screen: &mut VtEmulator, selection: &Selection, width: usize) -> Taken {
    if selection.rect {
        return Taken::Text(selection::copy(screen, selection, width));
    }
    let (start, end) = selection.range();
    Taken::Lines(
        Gathering::of(Some(Unit { start, end })),
        screen.snapshot(start.line, Some(end.line)),
    )
}

impl Gathering {
    fn of(stretch: Option<Unit>) -> Self {
        Self {
            stretch,
            text: Text::default(),
        }
    }

    /// Adds what it takes of `part`, the next one. Breaks once no line after
    /// is wanted: its stretch has ended, or the text is past its limit.
    pub fn add(&mut self, part: &HeldPart) -> ControlFlow<()> {
        let Self { stretch, text } = self;
        part.visit(|line| match stretch {
            Some(stretch) => stretch.copy(text, line.number, &line.text),
            None => text.push(&line.text),
        })
    }

    /// The text gathered, or `None` when there is none.
    pub fn done(self) -> Result<Option<Clip>, Refused> {
        self.text.done()
    }
}
