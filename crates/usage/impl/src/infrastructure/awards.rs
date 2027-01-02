//! The awards' machine at work, and its files in KeepDeck's home:
//!
//! ```text
//! achievements.json                  {"version":5,"notified":["sessions-1"],"kept":["sessions-1","tokens-1000000"]}
//! achievements.json.last.bak         the same content, written just before it
//! achievements.json.v4.bak           the file as version 4 left it, before it was first written over
//! achievements.json.unreadable.bak   what was not understood
//! ```
//!
//! Release 0.38.9 reads and writes the first of them, whatever its version
//! says, and knows of no other. So both builds can follow each other in any
//! order; one from before the ladder of projects may tell of its awards again.

#[cfg(test)]
mod tests;

use std::collections::BTreeSet;
use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak};
use std::time::Duration;

use keepdeck_calendar::Zone;
use keepdeck_fs::write_atomic;
use keepdeck_fsm_runtime::{supervised, Effects, Events, Runtime};
use serde::Serialize;
use serde_json::{Map, Value};
use tokio::sync::watch;

use super::files::{keep_damaged, keep_way_back, logged, read};
use super::kept_beside;
use super::publisher::{Measurable, Told};
use crate::domain::awards::filed::Filed;
use crate::domain::awards::machine::{update, work, Earning, Effect, Event, Older, State, Which};
use crate::domain::awards::measures::Measurement;
use crate::domain::files::Read;
use crate::domain::port::AwardNotices;

pub const AWARDS_FILE: &str = "achievements.json";

/// How long after a measuring the next one waits, while usage keeps coming.
const REST: Duration = Duration::from_secs(5);

/// The awards of the KeepDeck folder `home`, by what `told` tells of the
/// ledger, as long as the app runs.
pub fn start(home: &Path, told: &Arc<Told>, notices: Arc<dyn AwardNotices>) -> Runtime<State, Event> {
    let awards = Runtime::start(State::started(), update, work, Handler { files: Arc::new(AwardsFiles::in_home(home)), notices });
    tokio::spawn(measure_each(told.measurable(), awards.clone(), Arc::downgrade(told)));
    awards
}

/// The ledger measured whenever it changed, for the machine and for whoever
/// asks how the awards stand: off this thread, and with nothing locked, so
/// neither a booking nor an answer waits for it. It ends with what is told.
async fn measure_each(mut ledger: watch::Receiver<Option<Measurable>>, awards: Runtime<State, Event>, told: Weak<Told>) {
    let mut previous: Option<Box<Measurement>> = None;
    loop {
        // None before anything is loaded: a store that cannot be is no empty
        // one.
        let newest = ledger.borrow_and_update().as_ref().map(|m| (m.ledger.snapshot.contents.clone(), m.delayed));
        if let Some((contents, delayed)) = newest {
            // A failed attempt loses the checkpoint. A later one can always
            // start from its entire ledger.
            let last = previous.take();
            let result = supervised(move || {
                let zone = Zone::reader();
                Ok(match last {
                    Some(mut last) => {
                        last.update(&contents, &zone);
                        last
                    }
                    None => Box::new(Measurement::new(&contents, &zone)),
                })
            })
            .await;
            if let Some(next) = logged(result, "the awards were not measured") {
                let measured = next.measured.clone();
                previous = Some(next);
                awards.send(Event::Measured(Earning { earned: measured.earned(), by_utc: measured.by_utc.clone(), delayed }));
                if let Some(told) = told.upgrade() {
                    told.tell_measured(measured);
                }
            }
            tokio::time::sleep(REST).await;
        }
        if ledger.changed().await.is_err() {
            return;
        }
    }
}

struct Handler {
    files: Arc<AwardsFiles>,
    notices: Arc<dyn AwardNotices>,
}

impl Effects<Effect, Event> for Handler {
    fn run(&mut self, effect: Effect, events: &Events<Event>) {
        let files = Arc::clone(&self.files);
        match effect {
            Effect::Read { ticket } => events.spawn(async move {
                let read = supervised(move || Ok((files.read(Which::File), files.read(Which::Copy)))).await;
                let (file, copy) = logged(read, "the awards were not read").unwrap_or((Read::Refused, Read::Refused));
                Some(Event::Read { ticket, file, copy })
            }),
            Effect::ReadOlder { ticket } => events.spawn(async move {
                let read = supervised(move || files.older().map_err(|error| error.to_string())).await;
                Some(Event::OlderRead { ticket, older: logged(read, "the awards have copies that were not read") })
            }),
            Effect::KeepDamaged { which, ticket } => events.spawn(async move {
                let kept = supervised(move || keep_damaged(files.path(which)).map_err(|error| error.to_string())).await;
                Some(Event::DamagedKept { which, ticket, kept_as: logged(kept, "the awards are in a file that is not understood, and no copy of it could be made") })
            }),
            Effect::KeepWayBack { ticket, version } => events.spawn(async move {
                let kept = supervised(move || keep_way_back(&files.file, version).map_err(|error| error.to_string())).await;
                Some(Event::WayBackKept { ticket, kept: logged(kept, "the awards were not written: no copy of the file as it was could be made").is_some() })
            }),
            Effect::Write { which, ticket, content } => events.spawn(async move {
                let written = supervised(move || files.write(which, &content).map_err(|error| error.to_string())).await;
                Some(Event::Written { which, ticket, landed: logged(written, "the awards were not written").is_some() })
            }),
            Effect::Ask { attempt, ids } => {
                if !self.notices.won(attempt, &ids) {
                    events.send(Event::Answered { attempt, shown: BTreeSet::new() });
                }
            }
        }
    }
}

struct AwardsFiles {
    file: PathBuf,
    /// What was written last, once more.
    copy: PathBuf,
}

impl AwardsFiles {
    fn in_home(home: &Path) -> AwardsFiles {
        AwardsFiles { file: home.join(AWARDS_FILE), copy: home.join(format!("{AWARDS_FILE}.last.bak")) }
    }

    fn path(&self, which: Which) -> &Path {
        match which {
            Which::File => &self.file,
            Which::Copy => &self.copy,
        }
    }

    fn write(&self, which: Which, content: &Filed) -> io::Result<()> {
        write_atomic(self.path(which), &encode(content)?)
    }

    fn read(&self, which: Which) -> Read<Filed> {
        read(self.path(which), decode)
    }

    /// Beside the file and the copy written with it.
    fn older(&self) -> io::Result<Older> {
        let names = match kept_beside(&self.file) {
            Err(error) if error.kind() == ErrorKind::NotFound => Vec::new(),
            names => names?,
        };
        let mut older = Older::default();
        for path in names.iter().map(|name| self.file.with_file_name(name)).filter(|path| *path != self.copy) {
            older.any = true;
            if is_way_back(&path) {
                older.understood.extend(decode(&fs::read(&path)?));
            }
        }
        Ok(older)
    }
}

/// `achievements.json.v3.bak`, or the second one of a version, `.v3.2.bak`.
fn is_way_back(path: &Path) -> bool {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let numbers = name.strip_prefix(AWARDS_FILE).and_then(|rest| rest.strip_prefix(".v")?.strip_suffix(".bak"));
    numbers.is_some_and(|numbers| numbers.split('.').all(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit())))
}

/// None for what is not of the form: a file has to say of what the user was
/// told.
fn decode(bytes: &[u8]) -> Option<Filed> {
    let Value::Object(mut fields) = serde_json::from_slice(bytes).ok()? else { return None };
    let ids = |value: Value| match value {
        Value::Array(ids) => Some(ids.into_iter().filter_map(|id| if let Value::String(id) = id { Some(id) } else { None }).collect::<BTreeSet<_>>()),
        _ => None,
    };
    let notified = ids(fields.remove("notified")?)?;
    // Files from before 0.32.0 have none.
    let kept = fields.remove("kept").and_then(ids).unwrap_or_default();
    // Only files from before versions have no number of one.
    let version = fields.remove("version").and_then(|version| whole(&version)).unwrap_or(1);
    Some(Filed { version, notified, kept, beside: fields })
}

/// The number, however it is written: `3` or `3.0`.
fn whole(number: &Value) -> Option<u64> {
    let whole = |number: f64| (number.fract() == 0.0 && (1.0..=9e15).contains(&number)).then_some(number as u64);
    number.as_u64().filter(|number| *number > 0).or_else(|| whole(number.as_f64()?))
}

fn encode(filed: &Filed) -> serde_json::Result<Vec<u8>> {
    #[derive(Serialize)]
    struct OnDisk<'a> {
        version: u64,
        notified: &'a BTreeSet<String>,
        kept: &'a BTreeSet<String>,
        #[serde(flatten)]
        beside: &'a Map<String, Value>,
    }
    let Filed { version, notified, kept, beside } = filed;
    serde_json::to_vec(&OnDisk { version: *version, notified, kept, beside })
}
