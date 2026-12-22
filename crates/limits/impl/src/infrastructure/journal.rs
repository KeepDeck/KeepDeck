//! The readings in the journal the page keeps (`usage-reports.jsonl`), as
//! the page itself reads them: `decodeWindowReport`,
//! `src/domain/usage/reportJournal.ts`.

use serde_json::Value;

use crate::domain::port::Calendar;
use crate::domain::reading::{LimitWindow, Peak, Reading};
use super::form::WindowForm;

/// The readings `lines` hold, each on its day of `calendar`. A line that is
/// no reading is left out.
pub fn readings(lines: &[String], calendar: &dyn Calendar) -> Vec<Reading> {
    lines.iter().filter_map(|line| reading(line, calendar)).collect()
}

fn reading(line: &str, calendar: &dyn Calendar) -> Option<Reading> {
    let value: Value = serde_json::from_str(line).ok()?;
    let number = |name: &str| value.get(name).and_then(Value::as_f64).filter(|n| n.is_finite());
    let text = |name: &str| value.get(name).and_then(Value::as_str).filter(|text| !text.is_empty());
    let meter = match value.get("meter") {
        None => None,
        // A name that cannot be read is a reading of no known window.
        Some(_) => Some(text("meter").filter(|name| !name.contains('\0'))?.to_string()),
    };
    let at = number("reportedAt").filter(|at| *at > 0.0)? as i64;
    let window = LimitWindow::from(WindowForm {
        agent: text("agent")?.to_string(),
        window_minutes: number("windowMinutes"),
        scope: text("scope").map(str::to_string),
        meter,
        ordinal: value.get("ordinal").and_then(Value::as_u64),
    });
    let peak = Peak {
        used_pct: number("usedPct")?.clamp(0.0, 100.0),
        at,
        resets_at: number("resetsAt").map(|at| at as i64),
    };
    Some(Reading { window, day: calendar.day_of(at)?, peak })
}

#[cfg(test)]
mod tests {
    use keepdeck_calendar::Zone;

    use super::*;
    use crate::domain::reading::{Day, Filed};

    fn read(line: &str) -> Option<Reading> {
        reading(line, &Zone::named("UTC").unwrap())
    }

    /// 2026-12-22T12:00:00Z.
    const NOON: i64 = 1_797_940_800_000;

    #[test]
    fn a_line_is_read_as_the_page_reads_it() {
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
}
