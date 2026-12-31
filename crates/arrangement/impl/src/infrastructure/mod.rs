//! The arrangement at work: its machine run on the runtime with its
//! [`handler`], the messages the page feeds it numbered in the order they
//! are sent, the cell the window's display tells it, the forks' arrivals
//! and the intents it answers, and the frames, a tile's first size, the
//! tracks a press rides and the zones of a tile moved from the state it
//! published — what the glue holds of it, one [`Arrangement`]; and the
//! teams' shapes on disk, [`store`].

mod handler;
mod store;
#[cfg(test)]
mod tests;

use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};

use keepdeck_fsm::Next;
use keepdeck_fsm_runtime::request::{PendingReplies, Requester, Response};
use keepdeck_fsm_runtime::{At, Runtime};
use keepdeck_lifecycle_api::{PaneId, TeamId};
use keepdeck_terminal_api::{CellFacts, StageArea};
use tokio::sync::watch;

use crate::domain::chrome::Reference;
use crate::domain::frame::{framed, FrameAsk, FrameRefusal, Framed};
use crate::domain::gesture::{self, PressAsk, Pressed, TrackRefusal};
use crate::domain::machine::store::ShapeStore;
use crate::domain::machine::{
    update, work, Answered, Arrival, AskId, Event, Feed, Intent, Outcome, State,
};
use crate::domain::tile::{first_size, FirstSize, TileAsk, TileRefusal};
use crate::domain::zones::{self, Zones, ZonesAsk, ZonesRefusal};
use handler::Handler;
use store::FileShapeStore;

/// Where the log says why the shapes' store gave no answer, or refused, and
/// which row of the shapes' file it dropped.
const LOG: &str = "arrangement";

/// The arrangement of this run: its machine, the number of the last message
/// fed to it, and the askers of its answers.
pub struct Arrangement {
    machine: Runtime<Arc<State>, Event>,
    /// Held while a message is numbered and sent, so the numbers reach the
    /// machine in the order they were given.
    fed: Mutex<u64>,
    /// The intents asked, answered with their outcome.
    intents: Requester<Arc<State>, Event, AskId, Outcome>,
    /// The forks' arrivals, answered once they are on disk, or why not.
    arrivals: Requester<Arc<State>, Event, AskId, Arrival>,
}

impl Arrangement {
    /// The machine, started with the `reference` window, its teams' shapes
    /// kept in `store`. Call where a tokio runtime is entered.
    pub fn start(store: Arc<dyn ShapeStore>, reference: Reference) -> Arrangement {
        let answers = PendingReplies::default();
        let arrived = PendingReplies::default();
        let handler = Handler::new(store, answers.clone(), arrived.clone());
        let machine = Runtime::start(
            Arc::new(State::new(reference)),
            |state, event| {
                let next = update(state, event);
                Next {
                    state: next.state.map(Arc::new),
                    effects: next.effects,
                }
            },
            |state| work(state),
            handler,
        );
        Arrangement {
            intents: Requester::new(machine.clone(), answers, AskId),
            arrivals: Requester::new(machine.clone(), arrived, AskId),
            machine,
            fed: Mutex::new(0),
        }
    }

    /// [`Arrangement::start`] with the teams' shapes kept in `home`.
    pub fn start_at(home: &Path, reference: Reference) -> Arrangement {
        Arrangement::start(Arc::new(FileShapeStore::at_home(home)), reference)
    }

    /// Feed the machine `feed`, numbered after the last message fed: the
    /// answer is its number, which the machine's `seen` reaches once it is
    /// taken. The numbers live as long as the app does.
    pub fn feed(&self, feed: Feed) -> u64 {
        let mut fed = self.fed.lock().unwrap_or_else(PoisonError::into_inner);
        let n = *fed + 1;
        let event = match feed {
            Feed::Chrome { chrome } => Event::Chrome { n, chrome },
            Feed::Deck { loaded, rosters } => Event::Deck { n, loaded, rosters },
            Feed::Roster(roster) => Event::Roster { n, roster },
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

    /// Tell the machine the fork `pane` lands in `team` after its source
    /// `after` — none, when the source it named did not read: answered once
    /// the arrival is on disk, or at once with why not.
    pub async fn arrive(
        &self,
        team: TeamId,
        pane: PaneId,
        after: Option<PaneId>,
    ) -> Response<Arrival> {
        self.arrivals
            .request(|ask| Event::Arrived {
                ask,
                team,
                pane,
                after,
            })
            .await
    }

    /// Ask `intent` of `team`'s arrangement: answered with its outcome and
    /// the version of the state published once it came. The runtime
    /// publishes the state an event moves to before it carries out that
    /// event's effects — the answer among them — so that version is the
    /// change's or a later one: the scale [`Arrangement::frame`] says its
    /// `rev` on, and a frame of that version shows what the outcome made.
    pub async fn ask(&self, team: TeamId, intent: Intent) -> Response<Answered> {
        let asked = self
            .intents
            .request(|ask| Event::Asked { ask, team, intent });
        match asked.await {
            Response::Replied(outcome) => Response::Replied(Answered {
                // Read and let go at once: the machine publishes under it.
                rev: self.machine.state().borrow().version,
                outcome,
            }),
            Response::NotSent => Response::NotSent,
            Response::Unanswered => Response::Unanswered,
        }
    }

    /// The stream of the machine's states: the latest, then each change.
    pub fn state(&self) -> watch::Receiver<At<Arc<State>>> {
        self.machine.state()
    }

    /// The frames of `asks`, laid from the state last published — its
    /// chrome, and each team's shape reconciled with the members asked —
    /// under its version; asked at the stage's `area`, each tile with its
    /// cells there, counted with the cell the state holds. Answered at
    /// once: the machine is not waited for.
    pub fn frame(
        &self,
        asks: &[FrameAsk],
        area: Option<StageArea>,
    ) -> Result<Framed, FrameRefusal> {
        let (state, version) = self.published();
        framed(&state, version, asks, area)
    }

    /// The first size of the tile `ask` names, from the state last
    /// published — its chrome, its cell and the team's shape — the window
    /// settled for the `settled`-th time, if it is. Answered at once: the
    /// machine is not waited for.
    pub fn tile(&self, ask: &TileAsk, settled: Option<u32>) -> Result<FirstSize, TileRefusal> {
        let (state, _) = self.published();
        first_size(ask, settled, &state)
    }

    /// What the press `ask` names rides — a divider's track, or a corner's
    /// two — laid from the state last published — its chrome, its cell and
    /// the team's shape reconciled with the members asked — under its
    /// version, the scale the frames' `rev` is said on. Answered at once:
    /// the machine is not waited for.
    pub fn track(&self, ask: &PressAsk) -> Result<Pressed, TrackRefusal> {
        let (state, version) = self.published();
        gesture::pressed(&state, version, ask)
    }

    /// The zones of the tile `ask` names to move by its header, laid from
    /// the state last published — its chrome, its cell and the team's shape
    /// reconciled with the members asked — with the picture they are laid
    /// in. Answered at once: the machine is not waited for.
    pub fn zones(&self, ask: &ZonesAsk) -> Result<Zones, ZonesRefusal> {
        let (state, _) = self.published();
        zones::zones(&state, ask)
    }

    /// Keep a reference to one published state and its version so layout
    /// can run after releasing the watch borrow.
    fn published(&self) -> (Arc<State>, u64) {
        let states = self.machine.state();
        let at = states.borrow();
        (Arc::clone(&at.value), at.version)
    }
}
