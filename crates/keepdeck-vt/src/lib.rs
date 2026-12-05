#![doc = include_str!("../README.md")]

pub mod attrs;
pub mod color;
pub mod emulator;
pub mod grid;
pub mod lines;
mod parser;

pub use attrs::CellFlags;
pub use color::{xterm_256, TermColor};
pub use emulator::{CursorState, RenderView, VtEmulator};
pub use grid::{
    Cell, CellExtra, CursorStyle, MouseEncoding, MouseProtocol, MouseTracking, PromptMarker, Row,
};
pub use lines::LineNo;
