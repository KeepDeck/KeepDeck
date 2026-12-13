//! The arrangement's machine: one for the app. It holds what a frame is laid
//! with that only the world can tell it, and how far it has heard the page.
//!
//! The rules it holds:
//!
//! - THE CHROME IS THE PAGE'S. The numbers a frame is laid with are the
//!   page's cascade's; the page measures them and feeds them in. Until it
//!   has, there is no chrome, and no frame.
//! - THE CELL IS THE DISPLAY'S. What a hole's cells are counted with — the
//!   cell, the scale, the scrollbar's track — is what the window's display
//!   says of itself, told as it says it. Until it has, there is no cell. It
//!   is no message of the page's: it carries no number, and `seen` does not
//!   move for it.
//! - THE REFERENCE IS THE WINDOW'S. The least window the app is made comes
//!   with the machine's start and never changes.
//! - A NUMBER NEVER GOES BACK. Each message fed in carries its number; the
//!   machine takes one with a number above the last it took, and `seen`
//!   says which that was. An older message never overwrites a newer one.
//!
//! The chrome and `seen` are decided together: the page waits for a `seen`
//! at least its own message's number, and the frame door lays frames with
//! the chrome of that same state. The cell stands beside them, so that a
//! door reads the chrome, the cell and the reference of one state.

pub mod store;
#[cfg(test)]
mod tests;

use keepdeck_fsm::{stay, to, Next, Owed};
use keepdeck_terminal_api::CellFacts;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::chrome::{Chrome, Reference};

#[derive(Clone, Debug, PartialEq)]
pub struct State {
    /// The page's chrome, as last taken; none before the page fed it.
    pub chrome: Option<Chrome>,
    /// The display's cell, as last taken; none before the display told it.
    pub cell: Option<CellFacts>,
    /// The reference window the machine was started with.
    pub reference: Reference,
    /// The number of the last message taken; 0 before any.
    pub seen: u64,
}

impl State {
    /// The machine as it starts: the `reference` window, no chrome, no cell,
    /// nothing heard.
    pub fn new(reference: Reference) -> State {
        State {
            chrome: None,
            cell: None,
            reference,
            seen: 0,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// The page's `chrome`, in the message numbered `n`.
    Chrome { n: u64, chrome: Chrome },
    /// What the window's display says a hole's cells are counted with.
    Cell(CellFacts),
}

/// The machine asks for nothing to be done.
#[derive(Clone, Debug, PartialEq)]
pub enum Effect {}

pub fn update(state: &State, event: Event) -> Next<State, Effect> {
    match event {
        Event::Chrome { n, chrome } => {
            if n <= state.seen {
                return stay();
            }
            to(State {
                chrome: Some(chrome),
                seen: n,
                ..state.clone()
            })
        }
        Event::Cell(cell) => {
            if state.cell == Some(cell) {
                return stay();
            }
            to(State {
                cell: Some(cell),
                ..state.clone()
            })
        }
    }
}

/// No state needs anything done.
pub fn work(_state: &State) -> Owed<Effect, Event> {
    Owed::nothing()
}

/// A message the page feeds the machine.
#[derive(Clone, Debug, PartialEq, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export, export_to = "arrangement/")]
pub enum Feed {
    /// The page's chrome, as its cascade holds it.
    Chrome { chrome: Chrome },
}

/// What the page hears of the machine: the number of the last message it
/// took.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "arrangement/")]
pub struct Snapshot {
    #[ts(type = "number")]
    pub seen: u64,
}

impl Snapshot {
    /// What the page hears of `state`.
    pub fn of(state: &State) -> Snapshot {
        Snapshot { seen: state.seen }
    }
}
