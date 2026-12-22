//! The awards' machine at work, and its files in KeepDeck's home:
//!
//! ```text
//! achievements.json                  {"version":4,"notified":["sessions-1"],"kept":["sessions-1","tokens-1000000"]}
//! achievements.json.last.bak         the same content, written just before it
//! achievements.json.v3.bak           the file as version 3 left it, before it was first written over
//! achievements.json.unreadable.bak   what was not understood
//! ```
//!
//! Release 0.38.9 reads and writes the first of them, whatever its version
//! says, and knows of no other. So both builds can follow each other in any
//! order.

#[cfg(test)]
mod tests;

use std::collections::BTreeSet;
use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use keepdeck_fs::{keep_copy, kept_names, write_atomic};
use keepdeck_fsm_runtime::{supervised, Effects, Events, Runtime};
use serde::Serialize;
use serde_json::{Map, Value};

use super::{kept_beside, LOG};
use crate::domain::awards::filed::Filed;
use crate::domain::awards::machine::{update, work, Effect, Event, Older, State, Which};
use crate::domain::files::Read;
use crate::domain::port::AwardNotices;

pub const AWARDS_FILE: &str = "achievements.json";

/// The awards of the KeepDeck folder `home`, for as long as a handle is held.
pub fn start(home: &Path, notices: Arc<dyn AwardNotices>) -> Runtime<State, Event> {
    Runtime::start(State::started(), update, work, Handler { files: Arc::new(AwardsFiles::in_home(home)), notices })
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
                let (file, copy) = logged(read, "were not read").unwrap_or((Read::Refused, Read::Refused));
                Some(Event::Read { ticket, file, copy })
            }),
            Effect::ReadOlder { ticket } => events.spawn(async move {
                let read = supervised(move || files.older().map_err(|error| error.to_string())).await;
                Some(Event::OlderRead { ticket, older: logged(read, "have copies that were not read") })
            }),
            Effect::KeepDamaged { which, ticket } => events.spawn(async move {
                let kept = supervised(move || files.keep_damaged(which).map_err(|error| error.to_string())).await;
                Some(Event::DamagedKept { which, ticket, kept_as: logged(kept, "are in a file that is not understood, and no copy of it could be made") })
            }),
            Effect::KeepWayBack { ticket, version } => events.spawn(async move {
                let kept = supervised(move || files.keep_way_back(version).map_err(|error| error.to_string())).await;
                Some(Event::WayBackKept { ticket, kept: logged(kept, "were not written: no copy of the file as it was could be made").is_some() })
            }),
            Effect::Write { which, ticket, content } => events.spawn(async move {
                let written = supervised(move || files.write(which, &content).map_err(|error| error.to_string())).await;
                Some(Event::Written { which, ticket, landed: logged(written, "were not written").is_some() })
            }),
            Effect::Ask { attempt, ids } => {
                if !self.notices.won(attempt, &ids) {
                    events.send(Event::Answered { attempt, shown: BTreeSet::new() });
                }
            }
        }
    }
}

fn logged<T>(done: Result<T, String>, what: &str) -> Option<T> {
    done.inspect_err(|why| log::warn!(target: LOG, "the awards {what}: {why}")).ok()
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
        let path = self.path(which);
        match fs::read(path) {
            Ok(bytes) => decode(&bytes).map_or(Read::NotUnderstood, Read::Held),
            Err(error) if error.kind() == ErrorKind::NotFound => Read::Missing,
            Err(error) => {
                log::warn!(target: LOG, "{} cannot be read: {error}", path.display());
                Read::Refused
            }
        }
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

    /// Its name.
    fn keep_damaged(&self, which: Which) -> io::Result<String> {
        let kept = keep_copy(self.path(which), "unreadable")?;
        Ok(kept.file_name().unwrap_or_default().to_string_lossy().into_owned())
    }

    /// One from that version is enough: whatever the file came to hold since
    /// was won, and is in every file written from now on.
    fn keep_way_back(&self, version: u64) -> io::Result<()> {
        let label = format!("v{version}");
        for name in kept_names(&self.file, &label).take(1) {
            if name.try_exists()? {
                return Ok(());
            }
        }
        keep_copy(&self.file, &label).map(|_| ())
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
