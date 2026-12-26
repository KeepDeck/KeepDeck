//! What a copy takes of a terminal's lines, and its text gathered from them
//! a portion at a time.

use std::collections::VecDeque;
use std::ops::ControlFlow;
use std::sync::Arc;

use keepdeck_vt::record::ReadDone;
use keepdeck_vt::{ReadJob, SnapshotLine, SnapshotPart, VtEmulator};

use super::portion::{portions, Portion};
use super::rectangle::Rectangle;
use crate::domain::clipboard::{Clip, Refused, Text};
use crate::domain::selection::{Selection, Unit};

/// What a copy takes of the shown buffer, its frame closed: the lines as they
/// stand, and the text to gather from them.
pub struct Taken {
    pub gathering: Gathering,
    /// The lines, in the order they are read.
    pub portions: VecDeque<Arc<Portion>>,
}

/// A copy's text gathered from its lines' portions, the oldest first. A
/// rectangle of more than one has the last read before them too.
pub struct Gathering {
    takes: Takes,
    text: Text,
}

/// What of the lines is copied.
enum Takes {
    All,
    Stretch(Unit),
    /// A rectangle; with `ahead`, the portion its lower corner is in comes
    /// first, for that alone.
    Rect { rect: Rectangle, ahead: bool },
}

/// `screen`'s whole shown buffer: the history and the screen, or the
/// alternate screen alone.
pub fn buffer(screen: &mut VtEmulator) -> Taken {
    let first = screen.view().first();
    let lines = screen.snapshot(first, None);
    Taken {
        gathering: Gathering::of(Takes::All),
        portions: portions(lines),
    }
}

/// What `selection` takes of `screen`, read at `width` for a rectangle.
pub fn selected(screen: &mut VtEmulator, selection: &Selection, width: usize) -> Taken {
    let Some(corners) = selection.corners() else {
        let (start, end) = selection.range();
        let lines = screen.snapshot(start.line, Some(end.line));
        return Taken {
            gathering: Gathering::of(Takes::Stretch(Unit { start, end })),
            portions: portions(lines),
        };
    };
    let rect = Rectangle::new(corners, width);
    let (first, last) = rect.lines();
    let lines = screen.snapshot(first, Some(last));
    let mut portions = portions(lines);
    let last = portions.back().filter(|_| portions.len() > 1).cloned();
    let ahead = last.is_some();
    if let Some(last) = last {
        portions.push_front(last);
    }
    Taken {
        gathering: Gathering::of(Takes::Rect { rect, ahead }),
        portions,
    }
}

impl Gathering {
    fn of(takes: Takes) -> Self {
        Self {
            takes,
            text: Text::default(),
        }
    }

    /// Adds what it takes of `portion`, the next one, each of its records
    /// read once by `read`. Breaks once no line after is wanted: what it
    /// takes has ended, or the text is past its limit. Refuses the copy,
    /// whose text then misses lines, when a record is not read or is another
    /// one.
    pub fn add(
        &mut self,
        portion: &Portion,
        read: impl FnMut(ReadJob) -> Option<ReadDone>,
    ) -> Result<ControlFlow<()>, Refused> {
        let Self { takes, text } = self;
        let mut lines = Lines {
            portion,
            read,
            records: Vec::new(),
        };
        match takes {
            Takes::All => lines.visit(|line| text.push(&line.text)),
            Takes::Stretch(stretch) => {
                lines.visit(|line| stretch.copy(text, line.number, &line.text))
            }
            Takes::Rect { rect, ahead } => {
                if !rect.cornered() {
                    let _ = lines.visit(|line| rect.find_corner(line))?;
                    if !rect.cornered() {
                        return Err(Refused::Unreadable);
                    }
                    if *ahead {
                        return Ok(ControlFlow::Continue(()));
                    }
                }
                lines.visit(|line| rect.copy(text, line))
            }
        }
    }

    /// The text gathered, or `None` when there is none. Refused when a line
    /// that places a rectangle's corner was not there.
    pub fn done(self) -> Result<Option<Clip>, Refused> {
        match self.takes {
            Takes::Rect { rect, .. } if !rect.placed() => Err(Refused::Unreadable),
            _ => self.text.done(),
        }
    }
}

/// A portion's lines, its records kept as they are read.
struct Lines<'a, R> {
    portion: &'a Portion,
    read: R,
    records: Vec<ReadDone>,
}

impl<R: FnMut(ReadJob) -> Option<ReadDone>> Lines<'_, R> {
    /// Visits them in order until `visit` breaks. Refuses when a record is
    /// not read or is another one.
    fn visit(
        &mut self,
        mut visit: impl FnMut(&SnapshotLine<'_>) -> ControlFlow<()>,
    ) -> Result<ControlFlow<()>, Refused> {
        for part in self.portion.parts() {
            let flow = match part {
                SnapshotPart::Held(part) => part.visit(&mut visit),
                SnapshotPart::Recorded(part) => {
                    let known = |record: &ReadDone| record.job().reserve() == part.reserve();
                    let at = match self.records.iter().position(known) {
                        Some(at) => at,
                        None => {
                            let record = (self.read)(part.read_job());
                            self.records.push(record.ok_or(Refused::Unreadable)?);
                            self.records.len() - 1
                        }
                    };
                    part.visit(&self.records[at], &mut visit)
                        .map_err(|_| Refused::Unreadable)?
                }
            };
            if flow.is_break() {
                return Ok(flow);
            }
        }
        Ok(ControlFlow::Continue(()))
    }
}
