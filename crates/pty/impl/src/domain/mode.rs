//! A session's mode, chosen once at its start, and the two rules that follow
//! from it: what its output queue does when it is full, and who may drive its
//! PTY.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// Where a session's output goes. Pane: the app's own terminal engine, which
/// draws it and answers the program. Bytes: the raw bytes to the page, for
/// whoever renders them there — a plugin's session. A request that names no
/// mode is Bytes: every session was, before the mode existed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "pty/")]
pub enum SessionMode {
    Pane,
    #[default]
    Bytes,
}

/// What a session's output queue does when it holds its cap.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WhenFull {
    /// The reader waits for room, and the program with it: nothing is lost.
    Wait,
    /// The oldest output goes, and the gap is announced in the stream: the
    /// program never waits on the page.
    Drop,
}

/// A Pane session's screen must see every byte, or it shows a terminal that
/// never was: its program waits. A Bytes session's program never waits on a
/// page that may not be reading.
pub fn when_full(mode: SessionMode) -> WhenFull {
    match mode {
        SessionMode::Pane => WhenFull::Wait,
        SessionMode::Bytes => WhenFull::Drop,
    }
}

/// Who drives a session's PTY — its input and its size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Writer {
    /// The page's doors.
    Page,
    /// The terminal engine's ordered write, which answers the program in
    /// order with the input.
    Core,
}

/// Why a session's PTY takes nothing from a writer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "pty/")]
pub enum Refused {
    /// No live session by that id: never registered, stopping or over.
    NotLive,
    /// The session is live, and another writer drives it.
    NotItsWriter,
}

#[cfg(test)]
mod tests;
