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
//!   ([`super::selection::copy`]). A copy of no text writes nothing; whoever asked hears what was handed
//!   to the clipboard ([`Copied`]) — not whether it landed there.
//! - **A paste of the pasteboard.** Its text, when it holds some; else the
//!   path of a file its image is saved to — a PTY is a byte stream, and a
//!   path is how a pasted image reaches a program; else nothing. Pasted as
//!   the person's paste, never submitted.

#[cfg(test)]
mod tests;

use std::ops::Range;

use keepdeck_vt::LineText;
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

/// What a paste of the pasteboard found, by the read that found it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PasteboardRead {
    Text(Option<String>),
    ImageFile(Option<String>),
}

/// What a paste of the pasteboard does next.
#[derive(Clone, Debug, PartialEq, Eq)]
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

/// A copy's text, built from a buffer's lines as `scan` reads them toward
/// newer ones.
#[derive(Debug, Default)]
pub struct Text {
    /// The lines so far, up to the last one with text, joined by line
    /// breaks.
    text: String,
    /// How many lines `text` holds.
    lines: u32,
    /// Lines read since with no text: they go before the next line with
    /// text, and nowhere if none comes.
    blank: u32,
    /// The line being read, its pieces so far.
    line: String,
    /// A line is being read: a piece that continues it joins it.
    reading: bool,
}

/// A copy's text and how many lines it holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Clip {
    pub text: String,
    pub lines: u32,
}

impl Text {
    /// The next line read: a piece that continues the line before joins
    /// it.
    pub fn push(&mut self, line: &LineText<'_>) {
        self.piece(line.text(), line.continues());
    }

    /// Bytes `bytes` of the next line read — a selection's part of it —
    /// joining the line before as [`Text::push`] does.
    pub fn push_part(&mut self, line: &LineText<'_>, bytes: Range<usize>) {
        self.piece(&line.text()[bytes], line.continues());
    }

    /// A row of a rectangle: a line of its own.
    pub fn push_row(&mut self, row: &str) {
        self.piece(row, false);
    }

    fn piece(&mut self, piece: &str, continues: bool) {
        if !(self.reading && continues) {
            self.close();
            self.reading = true;
        }
        self.line.push_str(piece);
    }

    /// The text read, or `None` when it holds none.
    pub fn done(mut self) -> Option<Clip> {
        self.close();
        (self.lines > 0).then_some(Clip {
            text: self.text,
            lines: self.lines,
        })
    }

    /// The line being read is whole: kept trimmed if it has text, counted
    /// as blank if not.
    fn close(&mut self) {
        if !std::mem::take(&mut self.reading) {
            return;
        }
        let kept = self.line.trim_end_matches([' ', '\t']);
        if kept.is_empty() {
            self.blank += 1;
        } else {
            // The blank lines before it are lines of the text now.
            let blank = std::mem::take(&mut self.blank);
            let breaks = blank + u32::from(self.lines > 0);
            for _ in 0..breaks {
                self.text.push('\n');
            }
            // A non-breaking space is copied as a space, as xterm copies
            // it.
            self.text.push_str(&kept.replace('\u{A0}', " "));
            self.lines += blank + 1;
        }
        self.line.clear();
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
    /// Nothing: there was no text, or no screen to copy it from.
    Nothing,
}

impl Clip {
    /// How many bytes the text takes as UTF-8.
    pub fn bytes(&self) -> u32 {
        u32::try_from(self.text.len()).unwrap_or(u32::MAX)
    }

    /// What handing it to the clipboard copies.
    pub fn copied(&self) -> Copied {
        Copied::Text {
            lines: self.lines,
            bytes: self.bytes(),
        }
    }
}
