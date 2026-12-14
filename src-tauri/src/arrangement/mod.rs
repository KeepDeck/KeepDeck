//! The arrangement in the glue: its machine, started once in setup with the
//! window's least frame as its reference and the teams' shapes kept in
//! KeepDeck's home, and its doors for the page, whose messages it reads
//! into the machine's ([`feed`]); setup links the terminal core to it,
//! which tells it what the window's display says a hole's cells are counted
//! with. It decides nothing: the even grid, the frame of a team, a tile's
//! first size, a divider's track, a moved tile's zones, the chrome a frame
//! is laid with, the cell it holds, the teams' shapes and how far the page
//! was heard are `keepdeck-arrangement`'s; the least a window is made and
//! whether it is settled are `keepdeck-window`'s, the cell the terminal's,
//! and who leads a team the roles', handed over as they are.

mod doors;
mod feed;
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

/// Why the arrangement's machine is not started.
#[derive(Debug)]
pub enum Fault {
    /// No KeepDeck home to keep the teams' shapes in.
    NoHome,
}

impl std::fmt::Display for Fault {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for Fault {}

/// The arrangement's machine of this run, started in `app`'s setup with the
/// [`reference`] window and the teams' shapes kept in KeepDeck's home, and
/// managed for the app's whole life: one for the app, whichever page feeds
/// it.
pub fn start<R: Runtime>(app: &tauri::App<R>) -> Result<(), Fault> {
    let home = crate::paths::keepdeck_home().ok_or(Fault::NoHome)?;
    app.manage(tauri::async_runtime::block_on(async move {
        Arrangement::start_at(&home, reference())
    }));
    Ok(())
}
