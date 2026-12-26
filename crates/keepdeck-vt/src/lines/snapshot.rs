//! A range of the shown buffer's lines as they stood at one moment, readable
//! with no emulator: what a copy is made from while output goes on. Taking it
//! reads no disk and unpacks nothing.
//!
//! Its parts go in the order of their lines, each line in one part alone. A
//! line too long for one piece is held in pieces that have numbers of their
//! own, so a range ends with the very piece its last number names, in
//! whichever part that is, and has every piece before it. The lines are whole:
//! whoever cuts them — at a selection's ends, or at a rectangle's columns,
//! which either of its corners may set — has all their cells.

use std::ops::{ControlFlow, Range};

use super::block::{BlockView, Body, Builder, Recorded};
use super::line::{row_holding, row_starts, Encoded, LinePrefix, LineText, Shape};
use super::{Descriptor, LineNo, ReadJob, Reserve, RowId};
use crate::record::{Error, ReadDone};
use crate::{Row, RowStart};

/// The parts of the lines taken, the oldest first. A part given out leaves
/// it: what that part holds is let go with it.
pub struct Snapshot {
    parts: std::vec::IntoIter<SnapshotPart>,
}

impl Snapshot {
    pub(crate) fn new(parts: Vec<SnapshotPart>) -> Self {
        Self {
            parts: parts.into_iter(),
        }
    }
}

impl Iterator for Snapshot {
    type Item = SnapshotPart;

    fn next(&mut self) -> Option<Self::Item> {
        self.parts.next()
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        self.parts.size_hint()
    }
}

/// Consecutive lines of a snapshot.
pub enum SnapshotPart {
    /// Lines whose text it holds.
    Held(HeldPart),
    /// Lines of an accepted record, whose text is read from it.
    Recorded(RecordedPart),
}

/// One line of a snapshot.
pub struct SnapshotLine<'a> {
    pub number: LineNo,
    pub text: LineText<'a>,
    rows: Rows<'a>,
}

/// Where a line's rows start.
enum Rows<'a> {
    /// Where its width breaks it.
    Laid(Encoded<'a>, LinePrefix),
    /// At these cells, whatever the width: a line of the screen.
    Screen(&'a [u32]),
}

impl SnapshotLine<'_> {
    /// Puts the line's cell each of its rows starts at into `starts`, in
    /// place of what it held, as a view `width` wide shows the line.
    pub fn row_starts(&self, width: usize, starts: &mut Vec<u32>) {
        starts.clear();
        match self.rows {
            Rows::Laid(line, prefix) => starts.extend(row_starts(line, prefix, width)),
            Rows::Screen(rows) => starts.extend_from_slice(rows),
        }
    }

    /// The line's row that holds its cell `cell` in a view `width` wide, its
    /// last for a cell past its end, as
    /// [`RenderView::row_holding`](crate::RenderView::row_holding) tells it.
    pub fn row_holding(&self, cell: u32, width: usize) -> RowStart {
        let (sub, start) = match self.rows {
            Rows::Laid(line, prefix) => row_holding(line, prefix, cell, width),
            Rows::Screen(rows) => (0..)
                .zip(rows.iter().copied())
                .take_while(|&(_, start)| start <= cell)
                .last()
                .expect("a line's first row starts at its cell 0"),
        };
        RowStart {
            id: RowId {
                line: self.number,
                sub,
            },
            start,
        }
    }
}

/// Which lines of a body a part has.
struct Lines {
    /// The number of the body's line 0.
    base: u64,
    /// Their places in the body.
    places: Range<usize>,
    /// The cell the last of them ends before, when the rest of it was taken
    /// back to the screen, where it is a line of its own.
    clip: Option<u32>,
}

impl Lines {
    /// Visits them in `view`, the body, each of the shape `shape` says,
    /// until `visit` breaks.
    fn visit<'a>(
        &self,
        view: &BlockView<'a>,
        shape: impl Fn(usize) -> Shape,
        rows: impl Fn(usize) -> Option<&'a [u32]>,
        mut visit: impl FnMut(&SnapshotLine<'_>) -> ControlFlow<()>,
    ) -> ControlFlow<()> {
        for place in self.places.clone() {
            let (line, shape) = (view.line(place), shape(place));
            let clip = self.clip.filter(|_| place + 1 == self.places.end);
            let prefix = LinePrefix::new(shape, clip.unwrap_or(shape.cells()));
            visit(&SnapshotLine {
                number: LineNo(self.base + place as u64),
                text: LineText::new(line, prefix),
                rows: rows(place).map_or(Rows::Laid(line, prefix), Rows::Screen),
            })?;
        }
        ControlFlow::Continue(())
    }
}

/// Lines held in memory: a closed block's, whose body is shared with the
/// history, or a copy of the open block's or the screen's.
pub struct HeldPart {
    lines: Lines,
    /// Each line's shape.
    shapes: Box<[Shape]>,
    body: Body,
    /// The cells each line's rows start at, for the screen's lines.
    screen: Option<Box<[Box<[u32]>]>>,
}

impl HeldPart {
    /// Lines `places` of a block's `body`, whose line 0 is numbered `base`,
    /// of `shapes`; the last one ends before cell `clip` when it is told.
    pub(super) fn stored(
        base: u64,
        places: Range<usize>,
        clip: Option<u32>,
        shapes: Box<[Shape]>,
        body: Body,
    ) -> Self {
        debug_assert_eq!(shapes.len(), places.len(), "each line's shape");
        Self {
            lines: Lines { base, places, clip },
            shapes,
            body,
            screen: None,
        }
    }

    /// Consecutive lines of the screen, the first numbered `first`: each
    /// one's rows, and the cells they start at.
    pub(crate) fn screen<'r>(
        first: LineNo,
        lines: impl Iterator<Item = (&'r [Row], &'r [u32])>,
    ) -> Self {
        let mut body = Builder::default();
        let (shapes, starts): (Vec<_>, Vec<_>) = lines
            .map(|(rows, starts)| (body.push_text(rows), <Box<[u32]>>::from(starts)))
            .unzip();
        Self {
            lines: Lines {
                base: first.0,
                places: 0..shapes.len(),
                clip: None,
            },
            shapes: shapes.into_boxed_slice(),
            body: Body::Open(Box::new(body)),
            screen: Some(starts.into_boxed_slice()),
        }
    }

    /// The bytes in memory during a [`visit`](Self::visit): the body's, and
    /// those a packed one is unpacked to.
    pub fn visit_bytes(&self) -> u64 {
        self.body.source().read_len() as u64
    }

    /// Visits the lines in order until `visit` breaks. A packed body is
    /// unpacked for this visit alone.
    pub fn visit(
        &self,
        visit: impl FnMut(&SnapshotLine<'_>) -> ControlFlow<()>,
    ) -> ControlFlow<()> {
        let first = self.lines.places.start;
        let bytes = self.body.source().read();
        self.lines.visit(
            &bytes.view(),
            |place| self.shapes[place - first],
            |place| Some(&*self.screen.as_ref()?[place - first]),
            visit,
        )
    }
}

/// Lines of one accepted record. It holds none of the record's text, nor the
/// record itself: the history may let go of it meanwhile
/// ([`take_released_records`](crate::VtEmulator::take_released_records)).
pub struct RecordedPart {
    lines: Lines,
    recorded: Recorded,
}

impl RecordedPart {
    /// Lines `places` of the record `recorded`; the last one ends before cell
    /// `clip` when it is told.
    pub(super) fn new(recorded: Recorded, places: Range<usize>, clip: Option<u32>) -> Self {
        Self {
            lines: Lines {
                base: recorded.descriptor.base,
                places,
                clip,
            },
            recorded,
        }
    }

    /// The reservation the record was accepted under.
    pub fn reserve(&self) -> Reserve {
        self.recorded.reserve
    }

    /// The record's descriptor, to read and verify it by.
    pub fn descriptor(&self) -> Descriptor {
        self.recorded.descriptor
    }

    /// A read of the record, to load and verify it apart from the emulator:
    /// it takes no read cell, and the emulator installs nothing it loads.
    pub fn read_job(&self) -> ReadJob {
        ReadJob::apart(self.recorded)
    }

    /// Visits the lines in order in `record`, this part's own, until `visit`
    /// breaks. Another record is refused, and nothing of it visited.
    pub fn visit(
        &self,
        record: &ReadDone,
        visit: impl FnMut(&SnapshotLine<'_>) -> ControlFlow<()>,
    ) -> Result<ControlFlow<()>, Error> {
        let job = record.job();
        if job.reserve() != self.reserve() || job.descriptor() != self.descriptor() {
            return Err(Error::WrongRecord);
        }
        let geometry = record.geometry().lines();
        Ok(self.lines.visit(
            &BlockView::of(record.loaded().as_bytes()),
            |place| geometry[place].into(),
            |_| None,
            visit,
        ))
    }
}
