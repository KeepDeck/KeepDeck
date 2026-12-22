//! The machine of the days an agent reported on at work, and its file in
//! KeepDeck's home, one short line a day, kept for good:
//!
//! ```text
//! activity.json                  {"version":1,"days":[{"day":"2026-12-22","first":1797930000000,"last":1797955200000}]}
//! activity.json.unreadable.bak   what was not understood
//! ```

#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};

use keepdeck_fs::write_atomic;
use keepdeck_fsm_runtime::{supervised, Effects, Events, Runtime};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::files::{keep_damaged, logged, read};
use super::LOG;
use crate::domain::activity::{update, work, Days, Effect, Event, Filed, Reports, State};
use crate::domain::figures::spans::Date;
use crate::domain::files::Read;

pub const ACTIVITY_FILE: &str = "activity.json";

/// A build that raises it keeps this one from writing: whatever else it says
/// of a day is not lost by going back.
const VERSION: u64 = 1;

/// The days of the KeepDeck folder `home`, for as long as a handle is held.
pub fn start(home: &Path) -> Runtime<State, Event> {
    Runtime::start(State::started(), update, work, Handler { file: home.join(ACTIVITY_FILE) })
}

struct Handler {
    file: PathBuf,
}

impl Effects<Effect, Event> for Handler {
    fn run(&mut self, effect: Effect, events: &Events<Event>) {
        let file = self.file.clone();
        match effect {
            Effect::Read { ticket } => events.spawn(async move {
                let read = supervised(move || Ok(read(&file, decode))).await;
                let file = logged(read, "the days of activity were not read").unwrap_or(Read::Refused);
                if file == Read::Held(Filed::Newer) {
                    log::warn!(target: LOG, "the days of activity are those of a newer build, and are not written");
                }
                Some(Event::Read { ticket, file })
            }),
            Effect::KeepDamaged { ticket } => events.spawn(async move {
                let kept = supervised(move || keep_damaged(&file).map_err(|error| error.to_string())).await;
                Some(Event::DamagedKept { ticket, kept_as: logged(kept, "the days of activity are not understood, and no copy of the file could be made") })
            }),
            Effect::Write { ticket, days } => events.spawn(async move {
                let written = supervised(move || encode(&days).and_then(|bytes| write_atomic(&file, &bytes)).map_err(|error| error.to_string())).await;
                Some(Event::Written { ticket, landed: logged(written, "the days of activity were not written").is_some() })
            }),
        }
    }
}

#[derive(Serialize, Deserialize)]
struct OnDisk {
    version: u64,
    days: Vec<DayOnDisk>,
}

#[derive(Serialize, Deserialize)]
struct DayOnDisk {
    day: Date,
    first: i64,
    last: i64,
}

fn decode(bytes: &[u8]) -> Option<Filed> {
    let value: Value = serde_json::from_slice(bytes).ok()?;
    if value.get("version")?.as_u64()? > VERSION {
        return Some(Filed::Newer);
    }
    let OnDisk { version, days } = serde_json::from_value(value).ok()?;
    let days = days.into_iter().map(|DayOnDisk { day: Date(day), first, last }| (day, Reports { first, last }));
    (version == VERSION).then(|| Filed::Days(days.collect()))
}

fn encode(days: &Days) -> std::io::Result<Vec<u8>> {
    let days = days.iter().map(|(day, Reports { first, last })| DayOnDisk { day: Date(*day), first: *first, last: *last });
    Ok(serde_json::to_vec(&OnDisk { version: VERSION, days: days.collect() })?)
}
