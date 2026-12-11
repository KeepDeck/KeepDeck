//! The terminal feature: what a pane shows, and the painter that draws it.
//!
//! [`domain`] holds what a pane shows as a value — a [`domain::frame::Frame`]:
//! the rows by line number with every cell's grapheme, width, resolved colours
//! and style, the cursor, the highlighted runs and the sub-row scroll offset —
//! and the rules that build one from keepdeck-vt's screen, in a
//! [`domain::theme::TerminalTheme`]'s colours. Whatever draws a pane draws
//! only what its Frame says, so a pane whose Frame equals the last one shown
//! is not drawn again. Each terminal's own machine,
//! [`domain::terminal`], decides when its screen is shown — never while the
//! program holds a synchronized update open — when its program hears a
//! resize, and that only a release frees its screen and history. Its views,
//! [`domain::views`], decide which of them show it and where each stands in
//! its history.
//!
//! [`infrastructure`] draws it: [`infrastructure::paint`] puts a Frame into a
//! texture on the GPU, and on macOS [`infrastructure::macos`] says where its
//! face is and shows each pane in a layer below the page
//! ([`infrastructure::macos::display`]), drawn again whenever its Frame
//! changes, and reads the window's scroll events for the scroll gesture
//! ([`infrastructure::macos::scroll_source`]).
//!
//! The domain is pure: no IO, clock, threads or GPU, and a test that reads its
//! source holds it to that. The feature knows no Tauri.

pub mod domain;
pub mod infrastructure;
