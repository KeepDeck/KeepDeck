//! What one of the limits' machines says, turned into another's event.

use std::sync::Arc;
use std::time::Duration;

use keepdeck_fsm_runtime::{supervised, At, Runtime};
use tokio::sync::{mpsc, watch};

use super::journal::on_days;
use super::page::Told;
use super::wire::StandingForm;
use crate::domain::peaks;
use crate::domain::port::Calendar;
use crate::domain::readings;
use crate::domain::readings::kept::Portion;

const LOG: &str = "limits";

/// The least time between two standings sent to the page: each holds every
/// curve, and agents at work report several times a second.
const BETWEEN: Duration = Duration::from_secs(1);

/// A portion of readings on its way to the peaks.
pub struct Handed {
    pub portion: Portion,
    pub now: i64,
}

/// Hand the peaks each portion in its order, each reading on its day. After
/// one that could not be handed over none follows: the peaks would settle
/// that one with the next, and the journal could drop what they never had.
pub async fn hand(
    mut portions: mpsc::UnboundedReceiver<Handed>,
    calendar: Arc<dyn Calendar>,
    peaks: Runtime<peaks::State, peaks::Event>,
) {
    while let Some(Handed { portion, now }) = portions.recv().await {
        let calendar = Arc::clone(&calendar);
        let Portion { number, lines, moves } = portion;
        match supervised(move || Ok(on_days(lines, calendar.as_ref()))).await {
            Ok(readings) => peaks.send(peaks::Event::Handed { portion: number, readings, moves, now }),
            Err(why) => {
                log::error!(target: LOG, "readings did not reach the peaks, so the journal is only added to until the next start: {why}");
                return;
            }
        };
    }
}

/// Tell the readings how far the peaks are settled.
pub async fn settle(
    mut peaks: watch::Receiver<At<peaks::State>>,
    readings: Runtime<readings::State, readings::Event>,
) {
    let mut told = 0;
    loop {
        let settled = peaks.borrow_and_update().value.settled();
        if settled > told {
            told = settled;
            readings.send(readings::Event::Settled { portion: settled });
        }
        if peaks.changed().await.is_err() {
            return;
        }
    }
}

/// Tell the page how the limits stand once they were judged anew, at most
/// once in [`BETWEEN`]. What was judged meanwhile is told after it, the
/// newest alone.
pub async fn publish(mut readings: watch::Receiver<At<readings::State>>, told: Arc<Told>) {
    let mut last = 0;
    loop {
        // Taken under the borrow, told outside it: the machine goes on.
        let standing = {
            let state = &readings.borrow_and_update().value;
            state.standing().filter(|standing| standing.number > last).map(StandingForm::from)
        };
        if let Some(standing) = standing {
            last = standing.number;
            told.standing(standing);
            tokio::time::sleep(BETWEEN).await;
        }
        if readings.changed().await.is_err() {
            log::error!(target: LOG, "the limits' machine is gone; what is shown of them stays as it is");
            return;
        }
    }
}
