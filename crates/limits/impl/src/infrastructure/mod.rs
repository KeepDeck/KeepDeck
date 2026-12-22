//! The limits at work: the peaks' file and the reader's calendar behind the
//! domain's ports, the machine run with its handler, and what the app's
//! doors hold of it — one [`LimitPeaks`].

mod calendar;
pub mod doors;
pub mod file;
mod form;
mod handler;
pub mod journal;
pub mod last_windows;
mod links;
pub mod page;
mod readings;
pub mod wire;

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use keepdeck_fsm_runtime::request::{PendingReplies, Requester};
use keepdeck_fsm_runtime::{supervised, Runtime};
use serde::Serialize;
use ts_rs::TS;

use crate::domain::peaks::{update, work, Ask, Event, LaterKnown, State, WindowPeak};
use crate::domain::port::{Calendar, PeakStore};
use calendar::ReadersCalendar;
use file::{PeaksFile, PEAKS_FILE};
use form::{day_named, WindowForm};
use handler::Handler;

/// Where the log says what became of the peaks' file.
const LOG: &str = "limits-peaks";

/// How long whoever hands readings in waits for their peaks to land. Past
/// it the peaks stay owed, and [`LimitPeaks::owes`] says so.
const KEEP_PATIENCE: Duration = Duration::from_secs(5);

/// The time by the clock, in milliseconds since the epoch.
fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_millis() as i64)
}

/// A window's highest reading over the days asked for.
#[derive(Clone, Debug, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "limits/", rename = "WindowPeak")]
pub struct PeakForm {
    #[serde(flatten)]
    pub window: WindowForm,
    pub used_pct: f64,
    /// When it was read, in milliseconds since the epoch, as every instant
    /// here.
    #[ts(type = "number")]
    pub at: i64,
    /// When the window it was read in ends, where the provider says.
    #[ts(type = "number | null")]
    pub resets_at: Option<i64>,
    /// Since when the window's readings are known: days before it may have
    /// seen a higher one.
    #[ts(type = "number")]
    pub covered_since: i64,
}

/// The limits' highest readings over the days asked for.
#[derive(Clone, Debug, Default, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "limits/", rename = "LimitsPeaks")]
pub struct PeaksForm {
    /// Only of limits read in those days.
    pub peaks: Vec<PeakForm>,
    /// Since when any limit's readings are known, null for none: days after
    /// it without a peak had no reading, days before it are not known.
    #[ts(type = "number | null")]
    pub known_since: Option<i64>,
    /// Limits first read after those days: that they are not among the peaks
    /// does not say that they had no reading. Null while more may come to be
    /// known of the time before: what is said of a limit's absence then may
    /// be untrue.
    pub later_known: Option<Vec<LaterKnownForm>>,
}

/// A limit nothing was known of yet in the days asked for.
#[derive(Clone, Debug, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "limits/", rename = "LaterKnown")]
pub struct LaterKnownForm {
    #[serde(flatten)]
    pub window: WindowForm,
    /// Since when its readings are known.
    #[ts(type = "number")]
    pub covered_since: i64,
}

impl From<LaterKnown> for LaterKnownForm {
    fn from(later: LaterKnown) -> LaterKnownForm {
        LaterKnownForm { window: later.window.into(), covered_since: later.since }
    }
}

impl From<WindowPeak> for PeakForm {
    fn from(top: WindowPeak) -> PeakForm {
        PeakForm {
            window: top.window.into(),
            used_pct: top.peak.used_pct,
            at: top.peak.at,
            resets_at: top.peak.resets_at,
            covered_since: top.since,
        }
    }
}

/// The limits' peaks of this run.
pub struct LimitPeaks {
    machine: Requester<State, Event, Ask, ()>,
    calendar: Arc<dyn Calendar>,
}

impl LimitPeaks {
    /// The peaks' machine, reading `store` at once. Call where a tokio
    /// runtime is entered.
    pub fn start(store: Arc<dyn PeakStore>, calendar: Arc<dyn Calendar>) -> LimitPeaks {
        let replies = PendingReplies::default();
        let runtime = Runtime::start(State::default(), update, work, Handler::new(store, replies.clone()));
        LimitPeaks { machine: Requester::new(runtime, replies, Ask), calendar }
    }

    /// [`LimitPeaks::start`] with the peaks kept in `home`'s [`PEAKS_FILE`],
    /// by the reader's calendar.
    pub fn start_at(home: &Path) -> LimitPeaks {
        LimitPeaks::start(Arc::new(PeaksFile::new(home.join(PEAKS_FILE))), Arc::new(ReadersCalendar))
    }

    /// Take in every reading the journal's `lines` hold, and answer once
    /// their peaks are in the file — or stay owed.
    pub async fn keep(&self, lines: &Arc<Vec<String>>) {
        let (lines, calendar) = (Arc::clone(lines), Arc::clone(&self.calendar));
        let read = supervised(move || Ok(journal::readings(&lines, calendar.as_ref()))).await;
        let readings = match read {
            Ok(readings) => readings,
            Err(why) => {
                log::warn!(target: LOG, "the journal's readings were not taken in: {why}");
                return;
            }
        };
        let taken = self.machine.request(|ask| Event::Kept { ask, readings, now: now() });
        let _ = tokio::time::timeout(KEEP_PATIENCE, taken).await;
    }

    /// [`State::owes`], as the machine stands.
    pub fn owes(&self) -> bool {
        self.machine.machine().state().borrow().value.owes()
    }

    /// The peaks from `from` to `to`, both days included and named as
    /// "2026-12-22": [`State::between`]. None for what names no day.
    pub fn between(&self, from: &str, to: &str) -> Option<PeaksForm> {
        let (from, to) = (day_named(from)?, day_named(to)?);
        let state = self.machine.machine().state();
        let peaks = &state.borrow().value;
        Some(PeaksForm {
            peaks: peaks.between(from, to).into_iter().map(PeakForm::from).collect(),
            known_since: peaks.known_since(),
            later_known: peaks.later_known(to).map(|later| later.into_iter().map(LaterKnownForm::from).collect()),
        })
    }
}
