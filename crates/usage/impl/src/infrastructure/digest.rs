//! The digest's machine at work, and its file in KeepDeck's home:
//!
//! ```text
//! digest.json                  {"version":2,"week":20801}
//! digest.json.v2.bak           the file as an earlier build left it, before it was first written over
//! digest.json.unreadable.bak   what was not understood
//! ```
//!
//! The week is its Monday, in days since 1 January 1970 of that calendar
//! date: the same week in any zone. Release 0.38.9 reads and writes the first
//! of them, in the same form.

#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use keepdeck_calendar::{Day, Zone};
use keepdeck_fs::write_atomic;
use keepdeck_fsm_runtime::{supervised, Effects, Events, Runtime};
use serde::Serialize;
use serde_json::{Map, Value};

use super::files::{keep_damaged, keep_way_back, logged, read};
use super::now;
use super::publisher::Told;
use crate::domain::digest::{made, moment, questions, update, work, Effect, Event, Filed, State};
use crate::domain::files::Read;
use crate::domain::port::DigestNotices;

pub const DIGEST_FILE: &str = "digest.json";

/// The form of the file. It is another one with every other number.
const VERSION: u64 = 2;

const DAY_MS: i64 = 24 * 60 * 60 * 1_000;

/// The digest of the KeepDeck folder `home`, with the figures of `told`, as
/// long as the app runs.
pub fn start(home: &Path, told: Arc<Told>, notices: Arc<dyn DigestNotices>) -> Runtime<State, Event> {
    let mut late = told.late();
    let digest = Runtime::start(State::started(), update, work, Handler { file: home.join(DIGEST_FILE), told, notices });
    let link = digest.clone();
    tokio::spawn(async move {
        loop {
            // None before anything is loaded.
            let delayed = *late.borrow_and_update();
            if let Some(delayed) = delayed {
                link.send(Event::Ledger { delayed });
            }
            if late.changed().await.is_err() {
                return;
            }
        }
    });
    digest
}

struct Handler {
    file: PathBuf,
    told: Arc<Told>,
    notices: Arc<dyn DigestNotices>,
}

impl Effects<Effect, Event> for Handler {
    fn run(&mut self, effect: Effect, events: &Events<Event>) {
        let file = self.file.clone();
        match effect {
            Effect::Read { ticket } => events.spawn(async move {
                let read = supervised(move || Ok(read(&file, decode))).await;
                Some(Event::Read { ticket, file: logged(read, "the digest's file was not read").unwrap_or(Read::Refused) })
            }),
            Effect::KeepDamaged { ticket } => events.spawn(async move {
                let kept = supervised(move || keep_damaged(&file).map_err(|error| error.to_string())).await;
                Some(Event::DamagedKept { ticket, kept_as: logged(kept, "the digest's file is not understood, and no copy of it could be made") })
            }),
            Effect::KeepWayBack { ticket } => events.spawn(async move {
                let kept = supervised(move || keep_way_back(&file, VERSION).map_err(|error| error.to_string())).await;
                Some(Event::WayBackKept { ticket, kept: logged(kept, "the week told was not written: no copy of the file as it was could be made").is_some() })
            }),
            Effect::Write { ticket, content } => events.spawn(async move {
                let written = supervised(move || encode(&content).and_then(|bytes| write_atomic(&file, &bytes)).map_err(|error| error.to_string())).await;
                Some(Event::Written { ticket, landed: logged(written, "the week told was not written").is_some() })
            }),
            Effect::ReadClock { look } => {
                events.send(Event::Clock { look, at: moment(now() as i64, &Zone::reader()) });
            }
            Effect::Make { ticket, week } => {
                let told = Arc::clone(&self.told);
                events.spawn(async move {
                    // It asks about no window of a limit, the only thing that
                    // is read from the store.
                    let reply = supervised(move || Ok(told.ask(&questions(week), now() as i64, &Zone::reader(), |_| None))).await;
                    let made = logged(reply, "the digest was not made").flatten().and_then(|reply| made(week, reply));
                    Some(Event::Made { ticket, made })
                });
            }
            Effect::Ask { attempt, digest } => {
                if !self.notices.week_over(attempt, &digest) {
                    events.send(Event::Answered { attempt, shown: false });
                }
            }
        }
    }
}

fn decode(bytes: &[u8]) -> Option<Filed> {
    let Value::Object(mut fields) = serde_json::from_slice(bytes).ok()? else { return None };
    if fields.remove("version")?.as_f64()? != VERSION as f64 {
        return None;
    }
    let week = fields.remove("week")?.as_f64().filter(|week| week.fract() == 0.0 && week.abs() < f64::from(i32::MAX))?;
    Some(Filed { week: Day::new(1970, 1, 1)?.plus(week as i32)?, beside: fields })
}

fn encode(filed: &Filed) -> std::io::Result<Vec<u8>> {
    #[derive(Serialize)]
    struct OnDisk<'a> {
        version: u64,
        week: i64,
        #[serde(flatten)]
        beside: &'a Map<String, Value>,
    }
    let Filed { week, beside } = filed;
    let began = week.begins_in_utc().ok_or_else(|| std::io::Error::other(format!("{week} is past the calendar")))?;
    Ok(serde_json::to_vec(&OnDisk { version: VERSION, week: began / DAY_MS, beside })?)
}
