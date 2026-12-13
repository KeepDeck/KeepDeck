//! The arrangement at work: its machine run on the runtime, the messages the
//! page feeds it numbered in the order they are sent, the cell the window's
//! display tells it, and the frames and a tile's first size from the state
//! it published — what the glue holds of it, one [`Arrangement`]; and the
//! teams' shapes on disk, [`store`].

pub mod store;

use std::sync::{Mutex, PoisonError};

use keepdeck_fsm_runtime::{At, Effects, Events, Runtime};
use keepdeck_terminal_api::CellFacts;
use tokio::sync::watch;

use crate::domain::chrome::Reference;
use crate::domain::frame::{framed, FrameAsk, FrameRefusal, Framed};
use crate::domain::machine::{update, work, Effect, Event, Feed, State};
use crate::domain::tile::{first_size, FirstSize, TileAsk, TileRefusal};

/// The arrangement of this run: its machine, and the number of the last
/// message fed to it.
pub struct Arrangement {
    machine: Runtime<State, Event>,
    /// Held while a message is numbered and sent, so the numbers reach the
    /// machine in the order they were given.
    fed: Mutex<u64>,
}

impl Arrangement {
    /// The machine, started with the `reference` window. Call where a tokio
    /// runtime is entered.
    pub fn start(reference: Reference) -> Arrangement {
        Arrangement {
            machine: Runtime::start(State::new(reference), update, work, Handler),
            fed: Mutex::new(0),
        }
    }

    /// Feed the machine `feed`, numbered after the last message fed: the
    /// answer is its number, which the machine's `seen` reaches once it is
    /// taken. The numbers live as long as the app does.
    pub fn feed(&self, feed: Feed) -> u64 {
        let mut fed = self.fed.lock().unwrap_or_else(PoisonError::into_inner);
        let n = *fed + 1;
        let event = match feed {
            Feed::Chrome { chrome } => Event::Chrome { n, chrome },
        };
        self.machine.send(event);
        *fed = n;
        n
    }

    /// Tell the machine what the window's display says a hole's cells are
    /// counted with: no message of the page's, so not numbered.
    pub fn cell(&self, cell: CellFacts) {
        self.machine.send(Event::Cell(cell));
    }

    /// The stream of the machine's states: the latest, then each change.
    pub fn state(&self) -> watch::Receiver<At<State>> {
        self.machine.state()
    }

    /// The frames of `asks`, laid with the chrome of the state last
    /// published, under its version. Answered at once: the machine is not
    /// waited for.
    pub fn frame(&self, asks: &[FrameAsk]) -> Result<Framed, FrameRefusal> {
        let (chrome, version) = {
            let states = self.machine.state();
            let at = states.borrow();
            (at.value.chrome, at.version)
        };
        framed(chrome.as_ref(), version, asks)
    }

    /// The first size of the tile `ask` names, with the chrome and the cell
    /// of the state last published, the window settled for the
    /// `settled`-th time, if it is. Answered at once: the machine is not
    /// waited for.
    pub fn tile(&self, ask: &TileAsk, settled: Option<u32>) -> Result<FirstSize, TileRefusal> {
        let (chrome, cell) = {
            let states = self.machine.state();
            let at = states.borrow();
            (at.value.chrome, at.value.cell)
        };
        first_size(ask, settled, chrome.as_ref(), cell.as_ref())
    }
}

/// The machine's handler: the machine asks it for nothing.
struct Handler;

impl Effects<Effect, Event> for Handler {
    fn run(&mut self, effect: Effect, _events: &Events<Event>) {
        match effect {}
    }
}
