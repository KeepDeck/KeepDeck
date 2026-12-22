//! The readings' journal on disk, `usage-reports.jsonl`, in the form builds
//! up to 0.38.9 wrote and read it: whoever goes back to one finds their
//! readings. One line a reading:
//!
//! ```text
//! {"agent":"codex","windowMinutes":300.0,"meter":"primary","usedPct":42.3,"reportedAt":1797940800000,"flightMs":5,"resetsAt":null,"sourcePaneId":"pane-1"}
//! ```

use std::io;
use std::path::PathBuf;

use keepdeck_fs::{finish_placing, jsonl, keep_copy, kept_names, write_atomic};
use serde::Serialize;
use serde_json::Value;

use super::form::WindowForm;
use crate::domain::port::{Calendar, JournalStore, StoreError};
use crate::domain::reading::{LimitWindow, Peak, Reading};
use crate::domain::readings::kept::{Journal, Line};
use crate::domain::series::Read;

/// The journal's file in KeepDeck's home.
pub const JOURNAL_FILE: &str = "usage-reports.jsonl";

/// What the kept copy is from before.
const BEFORE: &str = "before-limits";

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct OnDisk<'a> {
    #[serde(flatten)]
    window: WindowForm,
    used_pct: f64,
    reported_at: i64,
    /// Left out where the reading's timing was never known.
    #[serde(skip_serializing_if = "Option::is_none")]
    flight_ms: Option<i64>,
    resets_at: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    source_pane_id: Option<&'a str>,
}

fn encode(line: &Line) -> io::Result<String> {
    let Read { used_pct, at, flight_ms, resets_at } = line.read;
    let on_disk = OnDisk {
        window: line.window.clone().into(),
        used_pct,
        reported_at: at,
        flight_ms,
        resets_at,
        source_pane_id: line.pane.as_deref(),
    };
    Ok(serde_json::to_string(&on_disk)?)
}

/// None for a line that is no reading.
fn decode(line: &str) -> Option<Line> {
    let value: Value = serde_json::from_str(line).ok()?;
    let number = |name: &str| value.get(name).and_then(Value::as_f64).filter(|n| n.is_finite());
    let text = |name: &str| value.get(name).and_then(Value::as_str).filter(|text| !text.is_empty());
    let meter = match value.get("meter") {
        None => None,
        // A name that cannot be read is a reading of no known window.
        Some(_) => Some(text("meter").filter(|name| !name.contains('\0'))?.to_string()),
    };
    let window = LimitWindow::from(WindowForm {
        agent: text("agent")?.to_string(),
        window_minutes: number("windowMinutes"),
        scope: text("scope").map(str::to_string),
        meter,
        ordinal: value.get("ordinal").and_then(Value::as_u64),
    });
    let read = Read {
        used_pct: number("usedPct")?.clamp(0.0, 100.0),
        at: number("reportedAt").filter(|at| *at > 0.0)? as i64,
        flight_ms: number("flightMs").filter(|flight| *flight >= 0.0).map(|flight| flight as i64),
        resets_at: number("resetsAt").map(|at| at as i64),
    };
    Some(Line { window, read, pane: text("sourcePaneId").map(str::to_string) })
}

/// The readings, each on its day of `calendar`; one no calendar has a day
/// for is left out.
pub fn on_days(lines: Vec<Line>, calendar: &dyn Calendar) -> Vec<Reading> {
    let reading = |Line { window, read, .. }: Line| {
        let peak = Peak { used_pct: read.used_pct, at: read.at, resets_at: read.resets_at };
        Some(Reading { window, day: calendar.day_of(read.at)?, peak })
    };
    lines.into_iter().filter_map(reading).collect()
}

/// The journal stored at `path`.
pub struct JournalFile {
    path: PathBuf,
}

impl JournalFile {
    pub fn new(path: impl Into<PathBuf>) -> JournalFile {
        JournalFile { path: path.into() }
    }
}

impl JournalStore for JournalFile {
    fn load(&self) -> Result<Journal, StoreError> {
        let text = jsonl::load(&self.path)?;
        let lines: Vec<Line> = text.iter().filter_map(|line| decode(line)).collect();
        let torn = lines.len() < text.len();
        Ok(Journal { lines, torn })
    }

    fn append(&self, lines: &[Line]) -> Result<(), StoreError> {
        let lines = lines.iter().map(encode).collect::<io::Result<Vec<_>>>()?;
        Ok(jsonl::append(&self.path, &lines)?)
    }

    fn rewrite(&self, lines: &[Line]) -> Result<(), StoreError> {
        let lines = lines.iter().map(encode).collect::<io::Result<Vec<_>>>()?;
        Ok(write_atomic(&self.path, jsonl::join(&lines)?.as_bytes())?)
    }

    /// Asked at every start, it copies once: a name is given to a whole copy
    /// only, so whatever stands under it is one.
    fn keep_copy(&self) -> Result<(), StoreError> {
        if let Some(name) = kept_names(&self.path, BEFORE).next().filter(|name| name.is_file()) {
            // The copy is there, whatever comes of that.
            let _ = finish_placing(&name);
            return Ok(());
        }
        keep_copy(&self.path, BEFORE)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use keepdeck_calendar::Zone;

    use super::*;
    use crate::domain::reading::{Day, Filed};

    fn read(line: &str) -> Option<Reading> {
        on_days(vec![decode(line)?], &Zone::named("UTC").unwrap()).pop()
    }

    /// 2026-12-22T12:00:00Z.
    const NOON: i64 = 1_797_940_800_000;

    #[test]
    fn a_line_is_one_reading_of_one_window() {
        let line = format!(
            r#"{{"agent":"codex","windowMinutes":300,"scope":"m","usedPct":42.3,"reportedAt":{NOON},"flightMs":5,"resetsAt":{NOON},"meter":"primary","sourcePaneId":"pane-1"}}"#
        );
        assert_eq!(
            read(&line),
            Some(Reading {
                window: LimitWindow {
                    agent: "codex".into(),
                    length_ms: Some(18_000_000),
                    scope: Some("m".into()),
                    filed: Filed::Meter("primary".into()),
                },
                day: Day { year: 2026, month: 12, day: 22 },
                peak: Peak { used_pct: 42.3, at: NOON, resets_at: Some(NOON) },
            })
        );
        let bare = read(&format!(r#"{{"agent":"kimi","windowMinutes":null,"usedPct":120,"reportedAt":{NOON},"resetsAt":null}}"#)).unwrap();
        assert_eq!((bare.window.length_ms, bare.window.filed), (None, Filed::Position(0)));
        assert_eq!(bare.peak.used_pct, 100.0);
        let second = read(&format!(r#"{{"agent":"kimi","usedPct":1,"reportedAt":{NOON},"ordinal":1}}"#)).unwrap();
        assert_eq!(second.window.filed, Filed::Position(1));
    }

    #[test]
    fn a_line_that_is_no_reading_is_left_out() {
        for line in [
            "torn {".to_string(),
            "[1]".into(),
            format!(r#"{{"agent":"","usedPct":1,"reportedAt":{NOON}}}"#),
            format!(r#"{{"agent":"a","reportedAt":{NOON}}}"#),
            r#"{"agent":"a","usedPct":1,"reportedAt":0}"#.into(),
            format!(r#"{{"agent":"a","usedPct":1,"reportedAt":{NOON},"meter":""}}"#),
            format!(r#"{{"agent":"a","usedPct":1,"reportedAt":{NOON},"meter":7}}"#),
        ] {
            assert_eq!(read(&line), None, "{line}");
        }
    }

    /// Lines as 0.38.9 wrote them: with and without what it left out.
    const WRITTEN_BEFORE: &str = concat!(
        r#"{"agent":"codex","windowMinutes":300,"usedPct":42.3,"reportedAt":1797940800000,"flightMs":5,"resetsAt":1797944400000,"sourcePaneId":"pane-1","meter":"primary"}"#, "\n",
        r#"{"agent":"kimi","windowMinutes":null,"scope":"m","usedPct":7,"reportedAt":1797940800001,"resetsAt":null,"ordinal":1}"#, "\n",
    );

    fn held() -> Vec<Line> {
        let window = |agent: &str, filed| LimitWindow { agent: agent.into(), length_ms: None, scope: None, filed };
        vec![
            Line {
                window: LimitWindow { length_ms: Some(18_000_000), ..window("codex", Filed::Meter("primary".into())) },
                read: Read { used_pct: 42.3, at: NOON, flight_ms: Some(5), resets_at: Some(NOON + 3_600_000) },
                pane: Some("pane-1".into()),
            },
            Line {
                window: LimitWindow { scope: Some("m".into()), ..window("kimi", Filed::Position(1)) },
                read: Read { used_pct: 7.0, at: NOON + 1, flight_ms: None, resets_at: None },
                pane: None,
            },
        ]
    }

    fn at(home: &tempfile::TempDir) -> JournalFile {
        JournalFile::new(home.path().join(JOURNAL_FILE))
    }

    #[test]
    fn a_journal_written_before_reads_and_goes_on_in_the_same_form() {
        let home = tempfile::tempdir().unwrap();
        let path = home.path().join(JOURNAL_FILE);
        std::fs::write(&path, WRITTEN_BEFORE).unwrap();
        assert_eq!(at(&home).load(), Ok(Journal { lines: held(), torn: false }));
        let values = |text: &str| text.lines().map(|line| serde_json::from_str(line).unwrap()).collect::<Vec<Value>>();
        // A whole number may be written 300.0, which JavaScript reads as 300.
        let numbers = |mut lines: Vec<Value>| {
            for field in lines.iter_mut().filter_map(Value::as_object_mut).flat_map(|line| line.values_mut()) {
                if let Some(number) = field.as_f64() {
                    *field = number.into();
                }
            }
            lines
        };
        at(&home).rewrite(&held()).unwrap();
        assert_eq!(numbers(values(&std::fs::read_to_string(&path).unwrap())), numbers(values(WRITTEN_BEFORE)));
        at(&home).append(&held()[..1]).unwrap();
        assert_eq!(at(&home).load().unwrap().lines.len(), 3);
    }

    #[test]
    fn a_torn_line_is_told_of_and_no_journal_holds_nothing() {
        let home = tempfile::tempdir().unwrap();
        assert_eq!(at(&home).load(), Ok(Journal::default()));
        std::fs::write(home.path().join(JOURNAL_FILE), format!("{WRITTEN_BEFORE}{{\"agent\":\"co")).unwrap();
        assert_eq!(at(&home).load(), Ok(Journal { lines: held(), torn: true }));
    }

    #[test]
    fn a_journal_that_cannot_be_read_is_not_taken_for_an_empty_one() {
        let home = tempfile::tempdir().unwrap();
        std::fs::create_dir(home.path().join(JOURNAL_FILE)).unwrap();
        assert!(at(&home).load().is_err());
        assert!(at(&home).keep_copy().is_err());
    }

    #[test]
    fn the_copy_is_of_the_journal_before_it_was_first_written_anew() {
        let home = tempfile::tempdir().unwrap();
        let path = home.path().join(JOURNAL_FILE);
        std::fs::write(&path, WRITTEN_BEFORE).unwrap();
        at(&home).keep_copy().unwrap();
        at(&home).rewrite(&held()[..1]).unwrap();
        // The start that made it was killed before its second name was gone.
        let copy = home.path().join("usage-reports.jsonl.before-limits.bak");
        std::fs::copy(&copy, keepdeck_fs::building(&copy)).unwrap();
        at(&home).keep_copy().unwrap();
        let mut files: Vec<_> = std::fs::read_dir(home.path()).unwrap().map(|entry| entry.unwrap().file_name()).collect();
        files.sort();
        assert_eq!(files, [JOURNAL_FILE, "usage-reports.jsonl.before-limits.bak"], "one copy, however many starts");
        assert_eq!(std::fs::read_to_string(home.path().join(&files[1])).unwrap(), WRITTEN_BEFORE);
    }
}
