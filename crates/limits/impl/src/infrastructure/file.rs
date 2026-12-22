//! The peaks on disk, behind [`PeakStore`]: a log of its own in KeepDeck's
//! home. Its lines:
//!
//! ```text
//! {"kind":"covered","agent":"claude","windowMinutes":300.0,"since":1797940800000}
//! {"kind":"highest","agent":"claude","windowMinutes":300.0,"day":"2026-12-22","usedPct":42.3,"at":1797940800000,"resetsAt":null}
//! {"kind":"moved","agent":"codex","windowMinutes":10080.0,"meter":"codex/secondary","to":"codex/primary","at":1797940800000}
//! ```
//!
//! `covered` says since when the window's readings are known; of two the
//! earlier counts. `highest` is its highest reading of a day, which is the day
//! on the reader's calendar when the reading was taken in, whatever zone they
//! are in later. Of two for one window and day the higher counts, so a raise
//! is written as one more line.
//!
//! `moved` says that the limit filed under the window it names is filed under
//! the meter `to` since that reading. Every move is kept. Of several between
//! two meters the latest counts, whichever way it went, and only while the
//! meter it left has no peak read after it.
//!
//! `since`, `at` and `resetsAt` are whole numbers: one with a fraction, `.0`
//! as well, makes a line of another form. Such a line is kept as it stands,
//! and counts for nothing.
//!
//! A field this build does not know is lost when the file is written anew. So
//! whatever tells windows apart in a new way needs a new kind of line, not a
//! new field: an older build would take two limits for one.
//!
//! Days on which only a build up to 0.38.9 ran lack the peaks of windows
//! whose readings were gone when this one ran again, though the window reads
//! as known throughout.

use std::io;
use std::path::PathBuf;

use keepdeck_fs::{jsonl, write_atomic};
use serde::{Deserialize, Serialize};

use super::form::{day_named, day_text, WindowForm};
use super::LOG;
use crate::domain::port::{Contents, Line, PeakStore, StoreError};
use crate::domain::reading::{Filed, LimitWindow, Peak};
use crate::domain::slots::Move;

/// The peaks' file in KeepDeck's home.
pub const PEAKS_FILE: &str = "usage-peaks.jsonl";

#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
enum OnDisk {
    Covered {
        #[serde(flatten)]
        window: WindowForm,
        since: i64,
    },
    Highest {
        #[serde(flatten)]
        window: WindowForm,
        day: String,
        used_pct: f64,
        at: i64,
        resets_at: Option<i64>,
    },
    Moved {
        #[serde(flatten)]
        window: WindowForm,
        to: String,
        at: i64,
    },
}

fn encode(line: &Line) -> io::Result<String> {
    let on_disk = match line.clone() {
        Line::Covered { window, since } => OnDisk::Covered { window: window.into(), since },
        Line::Highest { window, day, peak } => OnDisk::Highest {
            window: window.into(),
            day: day_text(day),
            used_pct: peak.used_pct,
            at: peak.at,
            resets_at: peak.resets_at,
        },
        Line::Moved(Move { from, to, at }) => {
            // Only a limit that names its meter can be seen to move.
            let Filed::Meter(to) = to.filed else { return Err(io::Error::other("a limit moved to no meter")) };
            OnDisk::Moved { window: from.into(), to, at }
        }
    };
    Ok(serde_json::to_string(&on_disk)?)
}

fn decode(line: &str) -> Option<Line> {
    Some(match serde_json::from_str(line).ok()? {
        OnDisk::Covered { window, since } => Line::Covered { window: window.into(), since },
        OnDisk::Highest { window, day, used_pct, at, resets_at } => Line::Highest {
            window: window.into(),
            day: day_named(&day)?,
            peak: Peak { used_pct: used_pct.clamp(0.0, 100.0), at, resets_at },
        },
        OnDisk::Moved { window, to, at } => {
            let from = LimitWindow::from(window);
            Line::Moved(Move { to: LimitWindow { filed: Filed::Meter(to), ..from.clone() }, from, at })
        }
    })
}

/// The peaks stored at `path`.
pub struct PeaksFile {
    path: PathBuf,
}

impl PeaksFile {
    pub fn new(path: impl Into<PathBuf>) -> PeaksFile {
        PeaksFile { path: path.into() }
    }
}

impl From<io::Error> for StoreError {
    fn from(error: io::Error) -> StoreError {
        StoreError { why: error.to_string() }
    }
}

impl PeakStore for PeaksFile {
    fn load(&self) -> Result<Contents, StoreError> {
        let mut contents = Contents::default();
        for line in jsonl::load(&self.path)? {
            match decode(&line) {
                Some(line) => contents.lines.push(line),
                None => contents.foreign.push(line),
            }
        }
        if !contents.foreign.is_empty() {
            log::warn!(target: LOG, "{} lines of {PEAKS_FILE} are of another form; they are kept and count for nothing", contents.foreign.len());
        }
        Ok(contents)
    }

    fn append(&self, lines: &[Line]) -> Result<(), StoreError> {
        let lines = lines.iter().map(encode).collect::<io::Result<Vec<_>>>()?;
        Ok(jsonl::append(&self.path, &lines)?)
    }

    fn rewrite(&self, contents: &Contents) -> Result<(), StoreError> {
        let mut lines = contents.lines.iter().map(encode).collect::<io::Result<Vec<_>>>()?;
        lines.extend(contents.foreign.iter().cloned());
        Ok(write_atomic(&self.path, jsonl::join(&lines)?.as_bytes())?)
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::domain::reading::Day;

    fn window(filed: Filed) -> LimitWindow {
        LimitWindow { agent: "codex".into(), length_ms: Some(18_000_000), scope: None, filed }
    }

    fn lines() -> Vec<Line> {
        vec![
            Line::Covered { window: window(Filed::Position(0)), since: 100 },
            Line::Highest {
                window: LimitWindow { length_ms: None, scope: Some("m".into()), ..window(Filed::Meter("primary".into())) },
                day: Day { year: 2026, month: 12, day: 2 },
                // Read the quick way, it would come back a hair higher.
                peak: Peak { used_pct: 31.245270191439438, at: 200, resets_at: Some(300) },
            },
            Line::Highest {
                window: window(Filed::Position(1)),
                day: Day { year: 2027, month: 1, day: 31 },
                peak: Peak { used_pct: 100.0 / 3.0, at: 400, resets_at: None },
            },
            Line::Moved(Move {
                from: window(Filed::Meter("secondary".into())),
                to: window(Filed::Meter("primary".into())),
                at: 500,
            }),
        ]
    }

    fn at(home: &tempfile::TempDir) -> PeaksFile {
        PeaksFile::new(home.path().join(PEAKS_FILE))
    }

    #[test]
    fn what_was_written_reads_back_the_same() {
        let home = tempfile::tempdir().unwrap();
        let file = at(&home);
        assert_eq!(file.load(), Ok(Contents::default()), "no file holds nothing");
        file.append(&lines()[..1]).unwrap();
        file.append(&lines()[1..]).unwrap();
        assert_eq!(file.load(), Ok(Contents { lines: lines(), foreign: vec![] }));
    }

    #[test]
    fn lines_written_before_still_read() {
        let home = tempfile::tempdir().unwrap();
        let text = concat!(
            r#"{"kind":"covered","agent":"codex","windowMinutes":300.0,"since":100}"#, "\n",
            r#"{"kind":"highest","agent":"codex","windowMinutes":null,"scope":"m","meter":"primary","day":"2026-12-02","usedPct":31.245270191439438,"at":200,"resetsAt":300}"#, "\n",
            r#"{"kind":"highest","agent":"codex","windowMinutes":300.0,"ordinal":1,"day":"2027-01-31","usedPct":33.333333333333336,"at":400,"resetsAt":null}"#, "\n",
            r#"{"kind":"moved","agent":"codex","windowMinutes":300.0,"meter":"secondary","to":"primary","at":500}"#, "\n",
        );
        fs::write(home.path().join(PEAKS_FILE), text).unwrap();
        assert_eq!(at(&home).load(), Ok(Contents { lines: lines(), foreign: vec![] }));
        at(&home).rewrite(&Contents { lines: lines(), foreign: vec![] }).unwrap();
        assert_eq!(fs::read_to_string(home.path().join(PEAKS_FILE)).unwrap(), text);
    }

    #[test]
    fn a_reset_left_out_is_none() {
        let line = r#"{"kind":"highest","agent":"codex","windowMinutes":300,"ordinal":1,"day":"2027-01-31","usedPct":33.333333333333336,"at":400}"#;
        assert_eq!(decode(line), Some(lines()[2].clone()));
    }

    #[test]
    fn a_use_is_held_to_what_can_be_used_and_an_instant_is_a_whole_number() {
        let line = |used: &str, at: &str| {
            format!(r#"{{"kind":"highest","agent":"codex","windowMinutes":300,"day":"2027-01-31","usedPct":{used},"at":{at}}}"#)
        };
        let used = |text: &str| match decode(&line(text, "400")) {
            Some(Line::Highest { peak, .. }) => peak.used_pct,
            other => panic!("a peak, not {other:?}"),
        };
        assert_eq!((used("140"), used("-3"), used("41.5")), (100.0, 0.0, 41.5));
        assert_eq!(decode(&line("41.5", "400.0")), None);
    }

    #[test]
    fn a_line_of_another_form_is_kept_as_it_stands() {
        let home = tempfile::tempdir().unwrap();
        let foreign: Vec<String> = [
            r#"{"kind":"of a newer build", "x": 1}"#,
            r#"{"kind":"highest","agent":"a","windowMinutes":null,"day":"2026-02-30","usedPct":1,"at":1,"resetsAt":null}"#,
            r#"{"kind":"cov"#,
        ]
        .map(String::from)
        .to_vec();
        fs::write(home.path().join(PEAKS_FILE), foreign.join("\n")).unwrap();
        let mut contents = at(&home).load().unwrap();
        assert_eq!(contents, Contents { lines: vec![], foreign: foreign.clone() });
        contents.lines = lines();
        at(&home).rewrite(&contents).unwrap();
        assert_eq!(at(&home).load(), Ok(Contents { lines: lines(), foreign }));
    }

    #[test]
    fn a_file_that_cannot_be_read_is_not_taken_for_an_empty_one() {
        let home = tempfile::tempdir().unwrap();
        fs::create_dir(home.path().join(PEAKS_FILE)).unwrap();
        assert!(at(&home).load().is_err());
        assert!(at(&home).append(&lines()).is_err());
        assert!(at(&home).rewrite(&Contents::default()).is_err());
    }
}
