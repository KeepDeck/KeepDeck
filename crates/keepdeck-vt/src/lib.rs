#![doc = include_str!("../README.md")]

mod attrs;
mod buffers;
mod cell;
mod changes;
mod charset;
mod color;
#[cfg(test)]
mod diff_run;
mod emulator;
mod encode;
mod facts;
mod lines;
mod modes;
mod parser;
mod pen;
#[cfg(test)]
mod props;
pub mod record;
mod screen;
#[cfg(test)]
mod test_raw;
mod view;
mod width;

pub use attrs::{CellFlags, UnderlineStyle};
pub use cell::{Cell, Row};
pub use changes::{Changes, Shift};
pub use color::{Colors, Palette, TermColor};
pub use emulator::{Setup, VtEmulator};
pub use encode::{
    encode_key, encode_paste, CharKey, Key, KeyPress, Mods, MouseAction, MouseButton, MouseEvent,
    Wheel,
};
pub use facts::{Clipboard, Fact, ProgramStatus, PromptMark};
pub use lines::{
    pack, Cluster, Finished, HeldPart, HeldRecord, HeldRecords, LineNo, LineText, Need, PackJob,
    PackOutcome, Packed, ProtectedTail, ReadAvailability, ReadFinish, ReadJob, ReadKind,
    ReadOutcome, Receipt, RecordedPart, Refusal, Reserve, RowId, ScanStop, Seek, SeekFrom,
    SeekResult, Snapshot, SnapshotLine, SnapshotPart, SpillJob, SpillOutcome, Toward,
    WindowAction, WindowBody, WindowBodyState, WindowBoundary, WindowFacts, WindowLineRef,
    WindowOutcome, WindowSignal, WindowWriteState,
};
pub use modes::{Modes, MouseEncoding, MouseProtocol, MouseTracking};
pub use screen::{ExactHeight, ExactRows, ExactStep, ExactTarget, NoHeight, TargetRow};
pub use view::{
    CursorShape, CursorState, DisplayRow, DisplayRows, DisplayStop, RenderView, RowStart,
    ScrollExtent, ShowError, ShownRow,
};
pub use width::clusters;
