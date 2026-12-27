//! Lines of output, their numbers and the history that keeps them: a line is
//! the cells of a wrap chain kept once (`line`), packed with its neighbours
//! into blocks (`block`), held by the `LineStore` (`store`) and laid out at
//! any width when read — the screen's, whose rows it keeps by line, or a
//! view's, whose rows it counts a block at a time. After ED3 or RIS a
//! program's reprint is matched to the lines it erased (`reconcile`). A
//! closed block no view's window shows — one window a view, until the
//! frame closes — is compressed on the caller's thread and read back
//! through a small cache (`pack`). A range of lines is taken as it stands to
//! be read apart from the store (`snapshot`).

mod block;
mod descriptor;
mod line;
mod numbers;
mod pack;
mod reconcile;
mod snapshot;
mod store;
mod style;

#[cfg(test)]
mod reference;
#[cfg(test)]
pub(crate) use tests::{
    gap_overwrite_record_block, narrowed_cluster_record_block, numbered_emulator, pack_record_body,
    packed_record_block, styled_two_line_record_block, two_packed_record_blocks,
};
#[cfg(test)]
mod tests;

pub(crate) use block::{check_sections, SectionError, Weight, BLOCK_LINES, ENDS_LINE_LEN, HEAD};
pub use descriptor::Descriptor;
pub use line::WIDE_BIT;
pub(crate) use line::{given_len, wrapped_len, Scratch};
pub use line::{Cluster, GeometryLine, LineText};
pub use pack::{pack, PackJob, PackOutcome, Packed};
pub use snapshot::{HeldPart, RecordedPart, Snapshot, SnapshotLine, SnapshotPart};
pub(crate) use store::{
    Closed, CountedLines, HeightStep, HeightWalk, IndexedRow, LineStore, Pulled, Returned, Uneven,
};
pub use store::{
    Finished, HeldRecord, HeldRecords, ProtectedTail, ReadAvailability, ReadFinish, ReadJob,
    ReadKind, ReadOutcome, Receipt, Refusal, Reserve, ScanStop, Seek, SeekFrom, SeekResult, SpillJob, SpillOutcome, WindowAction,
    WindowBody, WindowBodyState, WindowBoundary, WindowFacts, WindowLineRef, WindowOutcome,
    WindowSignal, WindowWriteState,
};

/// One held record whose exact data must be loaded before its lines can be
/// read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Need {
    /// The record whose exact geometry or body is unavailable.
    pub reserve: Reserve,
    /// The smallest read that supplies the missing data.
    pub kind: ReadKind,
}

impl Need {
    fn geometry(reserve: Reserve) -> Self {
        Self {
            reserve,
            kind: ReadKind::Geometry,
        }
    }

    fn full(reserve: Reserve) -> Self {
        Self {
            reserve,
            kind: ReadKind::Full,
        }
    }
}

/// A logical line's number: a line of output from one line break to the
/// next, however many rows it wraps into. The main screen's settled numbers
/// are for good: a stored line keeps its number, and no settled number is
/// given to another line. Numbers given while ED3 or RIS has set the
/// history aside are provisional until the frame closes
/// ([`close_frame`](crate::VtEmulator::close_frame)): the lines printed
/// again then take back the numbers they had, a line that changed keeps
/// its number with the new content, and the provisional numbers are given
/// out again. The alternate screen's are screen positions. A view carries
/// the number of the first line it holds as
/// [`RenderView::first`](crate::RenderView::first).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct LineNo(pub u64);

/// A row: row `sub` of line `line` at the width it is laid out at. Rows go
/// in order of their line, then of `sub`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct RowId {
    pub line: LineNo,
    pub sub: u32,
}

/// Which way a scan of the held lines goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Toward {
    /// To lower numbers: the history's start.
    Older,
    /// To higher numbers: the screen.
    Newer,
}

/// How many rows a stored line may take at the width it arrives at: a
/// longer line is stored in pieces of this many rows, each continuing the
/// one before (a block holds at most 256 lines).
pub(crate) const PIECE: usize = 256;

#[cfg(test)]
pub(crate) fn put_varint(out: &mut Vec<u8>, value: u64) {
    numbers::put_varint(out, value);
}

/// What a line's geometry says about its layout: its cells without
/// `WIDE_BIT`, whether it holds a unit, and the width it arrived at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct LineShape {
    pub(crate) cells: u32,
    pub(crate) has_unit: bool,
    pub(crate) width: u16,
}
