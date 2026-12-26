//! The terminal's rules: what a pane shows (the Frame, and the rules that
//! build it from the VT screen), the theme it is shown in, the size of a
//! cell, what a key press sends, where and when the page's layout of its
//! views goes on screen (the layout, the epoch marker, the placement
//! arithmetic and the epochs' machine), which terminal each view shows
//! (the routes' machine), each terminal's own machine (its
//! life, its synchronized output and the wait before its program hears a
//! resize), what a terminal hands out of its program's reports, the
//! scroll's arithmetic and the window's scroll gesture, each terminal's
//! views (which show it, where each stands in its history, when each is
//! drawn), what goes on the clipboard, in which order, and its port, the
//! copy a terminal makes a part at a time, the port of the display its
//! views are shown in, the attempts its machines' timers name, the shared history budget and its priority wait, the coalesced read
//! needs and their one issued attempt, the thumb jumps that wait for the
//! exact height, the history spill write and removal state, a terminal's
//! history directory from its opening until it is gone, the history
//! memory-window policy, the word, the line and the link under a pointer read
//! by parts, and a search of its lines and a view's search.
//! Pure — no IO, no clock, no threads, no GPU, nothing of the
//! infrastructure; `tests/domain_is_pure.rs` reads the source and holds it
//! to that.

pub mod attempt;
pub mod clipboard;
pub mod copies;
pub mod display;
pub mod epochs;
pub mod frame;
pub mod gesture;
pub mod history_dir;
pub mod jumps;
pub mod keys;
pub mod layout;
pub mod links;
pub mod marker;
pub mod metrics;
pub mod packing;
pub mod place;
pub mod pointer;
pub mod reads;
pub mod reports;
pub mod routes;
#[cfg(test)]
mod screen_for_tests;
pub mod scroll;
pub mod search;
pub mod selection;
pub mod spilling;
pub mod terminal;
pub mod theme;
pub mod under;
pub mod views;
pub mod window;
