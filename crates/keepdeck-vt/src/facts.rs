//! What a program tells the terminal about itself, beyond the screen: its
//! title, its working directory, where its prompts are and what it puts on
//! the clipboard. The emulator queues them; the caller takes them.

mod base64;
mod program_status;

pub use program_status::ProgramStatus;

use crate::LineNo;

/// One thing the program reported, in the order it reported it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fact {
    /// OSC 0 and OSC 2: the window title.
    Title(String),
    /// OSC 7: the working directory, as sent (a `file://` URI).
    Cwd(String),
    /// OSC 7501, including changes to named records.
    ProgramStatus(ProgramStatus),
    /// OSC 133: a mark of the shell's prompt, at the cursor's line and its
    /// cell offset in that line.
    Prompt {
        mark: PromptMark,
        line: LineNo,
        col: usize,
    },
    /// OSC 0 and OSC 1: the icon name.
    IconName(String),
    /// OSC 52: the program writes the clipboard or asks for it.
    Clipboard(Clipboard),
}

/// Where the shell is (OSC 133's letter).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PromptMark {
    /// `A`: the prompt starts.
    PromptStart,
    /// `B`: the command line starts.
    InputStart,
    /// `C`: the command's output starts.
    OutputStart,
    /// `D`: the command ended, with its exit code when the shell gave one.
    CommandEnd { exit: Option<i32> },
}

/// An OSC 52 request. The terminal answers none: whether a program may read
/// the clipboard is the caller's to decide.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Clipboard {
    /// Put these bytes on the clipboard.
    Set(Vec<u8>),
    /// The program asks what is on it.
    Query,
}

impl PromptMark {
    /// OSC 133's data: the letter, then (for `D`) the exit code; any further
    /// field (`cl=m`, `aid=…`) is ignored, and so is a letter not known.
    pub(crate) fn parse(data: &str) -> Option<Self> {
        let mut fields = data.split(';');
        Some(match fields.next()? {
            "A" => Self::PromptStart,
            "B" => Self::InputStart,
            "C" => Self::OutputStart,
            "D" => Self::CommandEnd {
                exit: fields.next().and_then(|exit| exit.parse().ok()),
            },
            _ => return None,
        })
    }
}

impl Clipboard {
    /// OSC 52's data, `Pc;Pd`: `Pd` is `?` for a query or the bytes in
    /// base64. The selection letters `Pc` are ignored. No `;`, or a `Pd` that
    /// is not base64, is no request.
    pub(crate) fn parse(data: &str) -> Option<Self> {
        let (_selection, payload) = data.split_once(';')?;
        if payload == "?" {
            return Some(Self::Query);
        }
        base64::decode(payload).map(Self::Set)
    }
}
