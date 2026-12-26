//! The limits at work: the peaks' file and the reader's calendar behind the
//! domain's ports, the machines run with their handlers and linked, and what
//! the app holds of it — one [`doors::Limits`].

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

use std::time::{SystemTime, UNIX_EPOCH};

use serde::Serialize;
use ts_rs::TS;

use crate::domain::peaks::{LaterKnown, State, WindowPeak};
use form::{day_named, WindowForm};

/// Where the log says what became of the peaks' file.
const LOG: &str = "limits-peaks";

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

impl PeaksForm {
    /// The peaks from `from` to `to`, both days included and named as
    /// "2026-12-22": [`State::between`]. None for what names no day.
    fn between(peaks: &State, from: &str, to: &str) -> Option<PeaksForm> {
        let (from, to) = (day_named(from)?, day_named(to)?);
        Some(PeaksForm {
            peaks: peaks.between(from, to).into_iter().map(PeakForm::from).collect(),
            known_since: peaks.known_since(),
            later_known: peaks.later_known(to).map(|later| later.into_iter().map(LaterKnownForm::from).collect()),
        })
    }
}
