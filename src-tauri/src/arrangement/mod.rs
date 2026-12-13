//! The arrangement in the glue: its machine, started once in setup with the
//! window's least frame as its reference, and its doors for the page. It
//! decides nothing: the even grid, the frame of a team, the chrome a frame
//! is laid with and how far the page was heard are `keepdeck-arrangement`'s;
//! the least a window is made is `keepdeck-window`'s, handed over as it is.

mod doors;
#[cfg(test)]
mod tests;

pub use doors::*;

use keepdeck_arrangement::domain::chrome::Reference;
use keepdeck_arrangement::infrastructure::Arrangement;
use keepdeck_window::domain::frame::MIN_FRAME;
use tauri::{Manager, Runtime};

/// The reference window a team's arrangement is judged in: the least the
/// app's window is made.
fn reference() -> Reference {
    Reference {
        width: MIN_FRAME.width,
        height: MIN_FRAME.height,
    }
}

/// The arrangement's machine of this run, started in `app`'s setup with the
/// [`reference`] window, and managed for the app's whole life: one for the
/// app, whichever page feeds it.
pub fn start<R: Runtime>(app: &tauri::App<R>) {
    app.manage(tauri::async_runtime::block_on(async {
        Arrangement::start(reference())
    }));
}
