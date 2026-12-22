//! How a window and a day are written, on disk and on the wire alike: a
//! window by the names the readings' journal gives its parts, a day as
//! "2026-12-22".

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::domain::reading::{Day, Filed, LimitWindow};

const MINUTE_MS: f64 = 60_000.0;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct WindowForm {
    pub agent: String,
    /// None for a plan's limit, which names no length.
    pub window_minutes: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub scope: Option<String>,
    /// The provider's own name for the limit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub meter: Option<String>,
    /// For a window naming no meter: its place among those like it, left out
    /// for the first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional, type = "number")]
    pub ordinal: Option<u64>,
}

impl From<LimitWindow> for WindowForm {
    fn from(window: LimitWindow) -> WindowForm {
        let (meter, ordinal) = match window.filed {
            Filed::Meter(meter) => (Some(meter), None),
            Filed::Position(place) => (None, (place != 0).then_some(place)),
        };
        WindowForm {
            agent: window.agent,
            window_minutes: window.length_ms.map(|length| length as f64 / MINUTE_MS),
            scope: window.scope,
            meter,
            ordinal,
        }
    }
}

impl From<WindowForm> for LimitWindow {
    fn from(form: WindowForm) -> LimitWindow {
        LimitWindow {
            agent: form.agent,
            length_ms: form.window_minutes.map(|minutes| (minutes * MINUTE_MS).round() as i64),
            scope: form.scope,
            filed: form.meter.map_or(Filed::Position(form.ordinal.unwrap_or(0)), Filed::Meter),
        }
    }
}

pub fn day_text(day: Day) -> String {
    format!("{:04}-{:02}-{:02}", day.year, day.month, day.day)
}

/// The day `text` names; none when it is no date of the calendar.
pub fn day_named(text: &str) -> Option<Day> {
    let mut parts = text.splitn(3, '-').map(|part| part.parse::<i16>().ok());
    let (year, month, day) = (parts.next()??, parts.next()??, parts.next()??);
    let date = keepdeck_calendar::Day::new(year, month.try_into().ok()?, day.try_into().ok()?)?;
    super::calendar::day(date)
}
