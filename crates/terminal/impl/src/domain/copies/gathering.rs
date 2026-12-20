//! What a copy takes of a terminal's lines, and its text gathered from them
//! a portion at a time.

use std::collections::VecDeque;
use std::ops::ControlFlow;

use keepdeck_vt::record::ReadDone;
use keepdeck_vt::{ReadJob, SnapshotLine, SnapshotPart, VtEmulator};

use super::portion::{portions, Portion};
use crate::domain::clipboard::{Clip, Refused, Text};
use crate::domain::selection::{self, Selection, Unit};

/// What a copy takes of the shown buffer, its frame closed.
pub enum Taken {
    /// Lines as they stand, to gather the text from a portion at a time.
    Lines(Gathering, VecDeque<Portion>),
    /// The text itself: a rectangle's is read at once.
    Text(Result<Option<Clip>, Refused>),
}

/// A copy's text gathered from its lines' portions, the oldest first.
pub struct Gathering {
    /// The stretch of the lines it takes; all of them with none.
    stretch: Option<Unit>,
    text: Text,
}

/// `screen`'s whole shown buffer: the history and the screen, or the
/// alternate screen alone.
pub fn buffer(screen: &mut VtEmulator) -> Taken {
    let first = screen.view().first();
    let lines = screen.snapshot(first, None);
    Taken::Lines(Gathering::of(None), portions(lines))
}

/// What `selection` takes of `screen`, read at `width` for a rectangle.
pub fn selected(screen: &mut VtEmulator, selection: &Selection, width: usize) -> Taken {
    if selection.rect {
        return Taken::Text(selection::copy(screen, selection, width));
    }
    let (start, end) = selection.range();
    Taken::Lines(
        Gathering::of(Some(Unit { start, end })),
        portions(screen.snapshot(start.line, Some(end.line))),
    )
}

impl Gathering {
    fn of(stretch: Option<Unit>) -> Self {
        Self {
            stretch,
            text: Text::default(),
        }
    }

    /// Adds what it takes of `portion`, the next one, each of its records
    /// read once by `read`. Breaks once no line after is wanted: its stretch
    /// has ended, or the text is past its limit. Refuses the copy, whose text
    /// then misses lines, when a record is not read or is another one.
    pub fn add(
        &mut self,
        portion: &Portion,
        mut read: impl FnMut(ReadJob) -> Option<ReadDone>,
    ) -> Result<ControlFlow<()>, Refused> {
        let Self { stretch, text } = self;
        let mut take = |line: &SnapshotLine<'_>| match stretch {
            Some(stretch) => stretch.copy(text, line.number, &line.text),
            None => text.push(&line.text),
        };
        let mut records: Vec<ReadDone> = Vec::new();
        for part in portion.parts() {
            let flow = match part {
                SnapshotPart::Held(part) => part.visit(&mut take),
                SnapshotPart::Recorded(part) => {
                    let known = |record: &ReadDone| record.job().reserve() == part.reserve();
                    let at = match records.iter().position(known) {
                        Some(at) => at,
                        None => {
                            records.push(read(part.read_job()).ok_or(Refused::Unreadable)?);
                            records.len() - 1
                        }
                    };
                    part.visit(&records[at], &mut take)
                        .map_err(|_| Refused::Unreadable)?
                }
            };
            if flow.is_break() {
                return Ok(flow);
            }
        }
        Ok(ControlFlow::Continue(()))
    }

    /// The text gathered, or `None` when there is none.
    pub fn done(self) -> Result<Option<Clip>, Refused> {
        self.text.done()
    }
}
