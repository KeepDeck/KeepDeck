#![doc = include_str!("../README.md")]

mod attrs;
mod buffers;
mod cell;
mod changes;
mod charset;
mod color;
mod emulator;
mod facts;
mod lines;
mod modes;
mod parser;
mod pen;
mod screen;
mod view;
mod width;

pub use attrs::{CellFlags, UnderlineStyle};
pub use cell::{Cell, Row};
pub use changes::Changes;
pub use color::{Colors, Palette, TermColor};
pub use emulator::{Setup, VtEmulator};
pub use facts::{Clipboard, Fact, PromptMark};
pub use lines::LineNo;
pub use modes::{Modes, MouseEncoding, MouseProtocol, MouseTracking};
pub use view::{CursorShape, CursorState, RenderView};
