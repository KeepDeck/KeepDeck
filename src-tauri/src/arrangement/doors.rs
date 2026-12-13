//! The arrangement's doors for the page, thin: each decodes, calls the
//! arrangement and encodes its answer — no rule in their bodies. Sync, as
//! the page's messages must reach the machine in the order it sends them.

use keepdeck_arrangement::domain::frame::{FrameAsk, FrameRefusal, Framed};
use keepdeck_arrangement::domain::machine::{Feed, Snapshot};
use keepdeck_arrangement::domain::tile::{FirstSize, TileAsk, TileRefusal};
use keepdeck_arrangement::infrastructure::Arrangement;
use keepdeck_window::infrastructure::WindowFrame;
use tauri::ipc::Channel;
use tauri::State;

/// The page's `message` fed to the machine, answered with its number: the
/// machine took it once its snapshot's `seen` reaches that number.
#[tauri::command]
pub fn arrangement_feed(arrangement: State<'_, Arrangement>, message: Feed) -> u64 {
    arrangement.feed(message)
}

/// The page's channel for the machine's snapshot: told it as it stands, then
/// each change. A page gone is no failure: the telling stops, and the next
/// page subscribes anew.
#[tauri::command]
pub fn arrangement_subscribe(arrangement: State<'_, Arrangement>, on_snapshot: Channel<Snapshot>) {
    let mut states = arrangement.state();
    tauri::async_runtime::spawn(async move {
        loop {
            // Read and let go at once: the machine publishes under it.
            let snapshot = Snapshot::of(&states.borrow_and_update().value);
            if on_snapshot.send(snapshot).is_err() || states.changed().await.is_err() {
                return;
            }
        }
    });
}

/// The frames of `asks`, in their order, laid from the state the machine
/// last published — or the code why none is given.
#[tauri::command]
pub fn arrangement_frame(
    arrangement: State<'_, Arrangement>,
    asks: Vec<FrameAsk>,
) -> Result<Framed, FrameRefusal> {
    arrangement.frame(&asks)
}

/// The first size of the tile `ask` names, from the state the machine last
/// published and the window's phase as its machine publishes it now: the
/// settled window's number while it is settled — or the code why none is
/// given.
#[tauri::command]
pub fn arrangement_tile(
    arrangement: State<'_, Arrangement>,
    window: State<'_, WindowFrame>,
    ask: TileAsk,
) -> Result<FirstSize, TileRefusal> {
    // Read and let go at once: the machine publishes under it.
    let phase = window.state().borrow().value.phase();
    arrangement.tile(&ask, phase.settled.then_some(phase.n))
}
