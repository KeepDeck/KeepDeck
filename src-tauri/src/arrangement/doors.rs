//! The arrangement's doors for the page, thin: each decodes, calls the
//! arrangement and encodes its answer — no rule in their bodies. The feed
//! and the ask wait for the machine's answer, so they are async: an async
//! door decodes its call on a task of its own, and two calls may reach the
//! machine in either order — the page sends each message of its feed once
//! the last was answered, so they reach it in the order sent.

use std::sync::Arc;

use keepdeck_arrangement::domain::frame::{FrameAsk, FrameRefusal, Framed};
use keepdeck_arrangement::domain::gesture::{PressAsk, Pressed, TrackRefusal};
use keepdeck_arrangement::domain::machine::{Answered, Intent, Snapshot};
use keepdeck_arrangement::domain::tile::{FirstSize, TileAsk, TileRefusal};
use keepdeck_arrangement::domain::zones::{Zones, ZonesAsk, ZonesRefusal};
use keepdeck_arrangement::infrastructure::Arrangement;
use keepdeck_fsm_runtime::request::Response;
use keepdeck_lifecycle_api::TeamId;
use keepdeck_terminal_api::StageArea;
use keepdeck_window::infrastructure::WindowFrame;
use serde::Serialize;
use tauri::ipc::Channel;
use tauri::State;

use super::feed::{Fed, Feed, Message};

/// The machine gave no answer: it never heard the call, or went without
/// answering it. The page reads any failed call as no answer, so this says
/// nothing more.
#[derive(Debug, Serialize)]
pub struct NoAnswer;

/// The machine's answer to a call, or [`NoAnswer`].
fn answered<A>(response: Response<A>) -> Result<A, NoAnswer> {
    match response {
        Response::Replied(answer) => Ok(answer),
        Response::NotSent | Response::Unanswered => Err(NoAnswer),
    }
}

/// The page's `message`: one fed to the machine, answered with its number
/// — the machine took it once its snapshot's `seen` reaches that number —
/// or a fork's arrival, answered once it is on disk, or at once with why
/// not.
#[tauri::command]
pub async fn arrangement_feed(
    arrangement: State<'_, Arrangement>,
    message: Feed,
) -> Result<Fed, NoAnswer> {
    match message.message() {
        Message::Fed(feed) => Ok(Fed::Numbered {
            n: arrangement.feed(feed),
        }),
        Message::Arrived { team, pane, after } => {
            let arrival = answered(arrangement.arrive(team, pane, after).await)?;
            Ok(Fed::Arrived { arrival })
        }
    }
}

/// The page asks `intent` of `team`'s arrangement: answered with its
/// outcome, a refusal with its code included, and the version of the state
/// it was answered in — the one the frame door's `rev` is said on.
#[tauri::command]
pub async fn arrangement_ask(
    arrangement: State<'_, Arrangement>,
    team: TeamId,
    intent: Intent,
) -> Result<Answered, NoAnswer> {
    answered(arrangement.ask(team, intent).await)
}

/// The page's channel for the machine's snapshot: told it as it stands, then
/// each change. A page gone is no failure: the telling stops, and the next
/// page subscribes anew.
#[tauri::command]
pub fn arrangement_subscribe(arrangement: State<'_, Arrangement>, on_snapshot: Channel<Snapshot>) {
    let mut states = arrangement.state();
    tauri::async_runtime::spawn(async move {
        let mut previous = None;
        loop {
            // Read and let go at once: the machine publishes under it.
            let (state, version) = {
                let at = states.borrow_and_update();
                (Arc::clone(&at.value), at.version)
            };
            if let Some(snapshot) = Snapshot::changed(&state, version, previous.as_deref()) {
                if on_snapshot.send(snapshot).is_err() {
                    return;
                }
            }
            previous = Some(state);
            if states.changed().await.is_err() {
                return;
            }
        }
    });
}

/// The frames of `asks`, in their order, laid from the state the machine
/// last published — asked at the stage's `area`, each tile with its cells
/// there — or the code why none is given.
#[tauri::command]
pub fn arrangement_frame(
    arrangement: State<'_, Arrangement>,
    asks: Vec<FrameAsk>,
    area: Option<StageArea>,
) -> Result<Framed, FrameRefusal> {
    arrangement.frame(&asks, area)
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

/// What the press `ask` names rides — a divider's track, or a corner's two
/// — laid from the state the machine last published, or the code why none
/// is given.
#[tauri::command]
pub fn arrangement_track(
    arrangement: State<'_, Arrangement>,
    ask: PressAsk,
) -> Result<Pressed, TrackRefusal> {
    arrangement.track(&ask)
}

/// The zones of the tile `ask` names to move by its header — where on each
/// other tile a release swaps or stands it beside, and what each lays —
/// laid from the state the machine last published, or the code why none
/// are given.
#[tauri::command]
pub fn arrangement_zones(
    arrangement: State<'_, Arrangement>,
    ask: ZonesAsk,
) -> Result<Zones, ZonesRefusal> {
    arrangement.zones(&ask)
}
