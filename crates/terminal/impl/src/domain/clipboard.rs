//! What a terminal puts on the clipboard, and the port it puts it there
//! through.
//!
//! - **OSC 52.** A program may write the clipboard, never read it: any
//!   program in a pane could read the user's clipboard otherwise (KeepDeck's
//!   departure from xterm). A write whose bytes are not UTF-8, or are none,
//!   writes nothing.
//! - **A copy.** [`Text`] builds the text of a buffer's lines as they are
//!   read, oldest first: a piece of a longer line joins its line, each line
//!   loses the spaces and tabs at its end — the cells' padding — and the
//!   lines are joined by line breaks; empty lines at the end are no text;
//!   a non-breaking space is a space. A selection's copy reads the part of
//!   each line it spans, a rectangle's each row as a line of its own
//!   ([`super::copies::gathering`]). A copy of no text writes nothing, and so
//!   does one whose text is not whole: a line of it cannot be read, or it
//!   takes more than [`LIMIT`] ([`Refused`]). Whoever asked hears what was
//!   handed to the clipboard ([`Copied`]) — not whether it landed there.
//! - **The order.** A copy's text may be ready long after it was asked for,
//!   and the clipboard is one for every terminal: each text has the turn it
//!   was asked at ([`Turns`]), and one whose turn is before that of a text
//!   already there goes nowhere ([`Written`]). A turn is given as a copy or a
//!   piece of a program's output is queued for its terminal, not when the
//!   terminal comes to it: one that lags behind changes no order. The texts
//!   one piece writes share its turn and go in the piece's order; a write
//!   split between pieces has the turn of the one that ends it.
//! - **A paste of the pasteboard.** Its text, when it holds some; else the
//!   path of a file its image is saved to — a PTY is a byte stream, and a
//!   path is how a pasted image reaches a program; else nothing. Pasted as
//!   the person's paste, never submitted.

#[cfg(test)]
mod tests;

use std::ops::{ControlFlow, Range};

use keepdeck_vt::{LineNo, LineText, ScanStop, Toward, VtEmulator};
use serde::Serialize;
use ts_rs::TS;

use super::keys::{Input, Writer};

/// Who hears what a read of the pasteboard found: a text, or none.
pub type Reply = Box<dyn FnOnce(Option<String>) + Send>;

/// The system clipboard, as the terminal writes and reads it. Texts land
/// in the order given, the caller never waits for them, and a write that
/// fails is dropped. Each text replaces the clipboard, so one given while
/// an older one has not landed yet may take its place: the clipboard ends
/// with the last text given. A read is answered later, off the caller's
/// thread, after every text given before it has landed.
pub trait Clipboard: Send + Sync {
    /// `text` goes on the clipboard, after every text given before.
    fn write(&self, text: String);
    /// The pasteboard's text, to `reply`; none when it holds no text or
    /// cannot be read.
    fn text(&self, reply: Reply);
    /// The pasteboard's image saved to a file of its own, its path to
    /// `reply`; none when it holds no image or it could not be saved.
    fn image_file(&self, reply: Reply);
}

/// When a text for the clipboard was asked for, among all of them. A copy has
/// one of its own; the texts one piece of output writes have the piece's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Turn(u64);

/// The turns given: how many.
#[derive(Debug, Default)]
pub struct Turns(u64);

impl Turns {
    /// The turn of what is asked for now: after every one given before.
    pub fn issue(&mut self) -> Turn {
        self.0 += 1;
        Turn(self.0)
    }
}

/// The turn of the text written last to one clipboard, if any was.
#[derive(Debug, Default)]
pub struct Written(Option<Turn>);

impl Written {
    /// Whether the text asked for at `turn` is to be written now: none asked
    /// for after it was. It counts as written from here on.
    pub fn write(&mut self, turn: Turn) -> bool {
        let newest = self.0.is_none_or(|written| written <= turn);
        if newest {
            self.0 = Some(turn);
        }
        newest
    }
}

/// What a paste of the pasteboard found, by the read that found it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PasteboardRead {
    Text(Option<String>),
    ImageFile(Option<String>),
}

/// What a paste of the pasteboard does next.
#[derive(Clone, Debug, PartialEq)]
pub enum PasteboardNext {
    /// Paste this.
    Paste(Input),
    /// Read the pasteboard's image into a file.
    ReadImageFile,
    /// Paste nothing.
    Nothing,
}

/// What a paste of the pasteboard does with what `read` found: its text,
/// when it holds some, is pasted; else its image's file is read, and its
/// path pasted; else nothing is.
pub fn pasteboard(read: PasteboardRead) -> PasteboardNext {
    let paste = |text| {
        PasteboardNext::Paste(Input::Paste {
            text,
            submit: false,
            by: Writer::Person,
        })
    };
    match read {
        PasteboardRead::Text(Some(text)) if !text.is_empty() => paste(text),
        PasteboardRead::Text(_) => PasteboardNext::ReadImageFile,
        PasteboardRead::ImageFile(Some(path)) if !path.is_empty() => paste(path),
        PasteboardRead::ImageFile(_) => PasteboardNext::Nothing,
    }
}

/// The text an OSC 52 request puts on the clipboard: the bytes it writes,
/// when they are UTF-8 and some; nothing for a request to read it.
pub fn osc52(request: keepdeck_vt::Clipboard) -> Option<String> {
    match request {
        keepdeck_vt::Clipboard::Set(bytes) => String::from_utf8(bytes)
            .ok()
            .filter(|text| !text.is_empty()),
        keepdeck_vt::Clipboard::Query => None,
    }
}

/// The most a copy's text takes, in bytes of UTF-8. Preliminary, until it is
/// measured what a copy that long costs.
pub const LIMIT: u32 = 256 * 1024 * 1024;

/// The pad of a line's end: no text of a copy.
const PAD: [char; 2] = [' ', '\t'];

/// Why a copy has no whole text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// A line of it cannot be read.
    Unreadable,
    /// It takes more bytes than its limit.
    TooLarge,
}

/// A copy's text, built from a buffer's lines as they are read toward newer
/// ones. It never grows past its limit: text that would take it there is not
/// added, and the copy is refused ([`Text::done`]).
#[derive(Debug)]
pub struct Text {
    /// The most bytes it may take.
    limit: u32,
    /// The text so far, up to its last character that is no pad.
    text: String,
    /// The line breaks before the next character: the lines that ended since
    /// the last one, the blank ones too. Nowhere if none comes.
    breaks: usize,
    /// The line breaks in `text`.
    broken: usize,
    /// The pad read since then in the same line: it goes before the next
    /// character of the line, and nowhere if none comes.
    pad: String,
    /// A line is being read: a piece that continues it joins it.
    reading: bool,
    /// The text goes on past the limit.
    over: bool,
}

/// A copy's text and how many lines it holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Clip {
    pub text: String,
    pub lines: u32,
}

impl Default for Text {
    fn default() -> Self {
        Self::within(LIMIT)
    }
}

impl Text {
    /// A text of at most `limit` bytes, with nothing read yet.
    pub fn within(limit: u32) -> Self {
        Self {
            limit,
            text: String::new(),
            breaks: 0,
            broken: 0,
            pad: String::new(),
            reading: false,
            over: false,
        }
    }

    /// Have `take` add what it takes of each of `screen`'s lines from `from`
    /// on, until it breaks. A line up to `last` that is not in memory refuses
    /// the copy.
    pub(super) fn read(
        &mut self,
        screen: &mut VtEmulator,
        from: LineNo,
        last: LineNo,
        mut take: impl FnMut(&mut Self, LineNo, &LineText<'_>) -> ControlFlow<()>,
    ) -> Result<(), Refused> {
        let end = screen.try_scan(from, Toward::Newer, |at, line| take(self, at, line));
        match end {
            ControlFlow::Break(ScanStop::Need { from, .. }) if from <= last => {
                Err(Refused::Unreadable)
            }
            ControlFlow::Break(_) | ControlFlow::Continue(()) => Ok(()),
        }
    }

    /// The next line read: a piece that continues the line before joins
    /// it. Breaks once the text is past its limit, as the others do.
    pub fn push(&mut self, line: &LineText<'_>) -> ControlFlow<()> {
        self.piece(line.text(), line.continues())
    }

    /// Bytes `bytes` of the next line read — a selection's part of it —
    /// joining the line before as [`Text::push`] does.
    pub fn push_part(&mut self, line: &LineText<'_>, bytes: Range<usize>) -> ControlFlow<()> {
        self.piece(&line.text()[bytes], line.continues())
    }

    /// A row of a rectangle: a line of its own.
    pub fn push_row(&mut self, row: &str) -> ControlFlow<()> {
        self.piece(row, false)
    }

    fn piece(&mut self, piece: &str, continues: bool) -> ControlFlow<()> {
        if self.over {
            return ControlFlow::Break(());
        }
        if !(self.reading && continues) {
            if self.reading {
                self.breaks += 1;
                self.pad.clear();
            }
            self.reading = true;
        }
        let kept = piece.trim_end_matches(PAD);
        if !kept.is_empty() {
            if !self.fits(kept) {
                self.over = true;
                return ControlFlow::Break(());
            }
            self.keep(kept);
        }
        // No more of the pad than shows that a character after it is past the
        // limit. It is ASCII: any byte of it ends one.
        let pad = &piece[kept.len()..];
        let most = self.room() + 1 - self.pad.len();
        self.pad.push_str(&pad[..pad.len().min(most)]);
        ControlFlow::Continue(())
    }

    /// Whether it holds a line break: it is more than one line.
    pub(super) fn breaks(&self) -> bool {
        self.broken > 0
    }

    /// The bytes it may still take.
    fn room(&self) -> usize {
        self.limit as usize - self.text.len()
    }

    /// Whether `kept` fits in it after the breaks and the pad before it.
    fn fits(&self, kept: &str) -> bool {
        // One byte in place of two for each non-breaking space.
        let kept = kept.len() - kept.matches('\u{A0}').count();
        self.room()
            .checked_sub(self.breaks)
            .and_then(|room| room.checked_sub(self.pad.len()))
            .is_some_and(|room| kept <= room)
    }

    /// Adds `kept`, which fits, after the breaks and the pad before it.
    fn keep(&mut self, kept: &str) {
        // The blank lines before it are lines of the text now.
        for _ in 0..self.breaks {
            self.text.push('\n');
        }
        self.broken += std::mem::take(&mut self.breaks);
        self.text.push_str(&self.pad);
        self.pad.clear();
        // A non-breaking space is copied as a space, as xterm copies it.
        let mut parts = kept.split('\u{A0}');
        self.text.push_str(parts.next().unwrap_or_default());
        for part in parts {
            self.text.push(' ');
            self.text.push_str(part);
        }
    }

    /// The text read, or `None` when it holds none.
    pub fn done(self) -> Result<Option<Clip>, Refused> {
        if self.over {
            return Err(Refused::TooLarge);
        }
        if self.text.is_empty() {
            return Ok(None);
        }
        // No more than its bytes: the last line has one at least.
        let lines = u32::try_from(self.broken + 1).map_err(|_| Refused::TooLarge)?;
        Ok(Some(Clip {
            text: self.text,
            lines,
        }))
    }
}

/// What a copy handed to the clipboard: the text given to the port, not
/// whether the system's clipboard took it — the port writes later, and a
/// write that fails is dropped.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export, export_to = "terminal/")]
pub enum Copied {
    /// A text of so many lines and so many bytes of UTF-8.
    Text { lines: u32, bytes: u32 },
    /// Nothing: there was no text, or no screen to copy it from, or another
    /// text was asked for after it and took its place.
    Nothing,
    /// Nothing: a line of the text could not be read.
    Unreadable,
    /// Nothing: the text takes more than [`LIMIT`].
    TooLarge,
}

impl From<Refused> for Copied {
    fn from(refused: Refused) -> Self {
        match refused {
            Refused::Unreadable => Self::Unreadable,
            Refused::TooLarge => Self::TooLarge,
        }
    }
}

impl Clip {
    /// How many bytes the text takes as UTF-8: [`Text`]'s limit at most.
    pub fn bytes(&self) -> u32 {
        u32::try_from(self.text.len()).expect("a copy's text is within its limit")
    }

    /// What handing it to the clipboard copies.
    pub fn copied(&self) -> Copied {
        Copied::Text {
            lines: self.lines,
            bytes: self.bytes(),
        }
    }
}
