//! keepdeck-vt's screen tests, one binary: each module is the tests of one
//! behaviour, `support` what they share.

mod alt_screen;
mod changes;
mod charsets;
mod color;
mod continuation;
mod emulator_smoke;
mod exact_height;
mod facts;
mod focus;
mod history;
mod keys;
#[path = "conformance/keys_rows.rs"]
mod keys_rows;
mod lnm;
mod modes;
mod mouse;
mod move_to_cell;
mod paste;
mod pure;
mod reflow;
mod replies;
mod resize;
mod scrollback;
mod sgr;
mod support;
mod sync_output;
mod tabs;
mod unicode;
