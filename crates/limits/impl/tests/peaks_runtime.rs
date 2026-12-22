//! The peaks' machine as the app runs it, on a real file, through starts and
//! a journal that forgets.

use std::fs;
use std::sync::Arc;

use keepdeck_calendar::Zone;
use keepdeck_limits::infrastructure::file::{PeaksFile, PEAKS_FILE};
use keepdeck_limits::infrastructure::LimitPeaks;
use tempfile::TempDir;

const HOUR: i64 = 3_600_000;
/// Monday, 2026-12-14T00:00:00Z.
const MONDAY: i64 = 1_797_206_400_000;

fn start(home: &TempDir, zone: &str) -> LimitPeaks {
    LimitPeaks::start(Arc::new(PeaksFile::new(home.path().join(PEAKS_FILE))), Arc::new(Zone::named(zone).unwrap()))
}

fn journal(readings: &[(i64, f64)]) -> Arc<Vec<String>> {
    let line = |(at, used): &(i64, f64)| format!(r#"{{"agent":"claude","windowMinutes":300,"usedPct":{used},"reportedAt":{at},"resetsAt":null}}"#);
    Arc::new(readings.iter().map(line).collect())
}

fn tops(peaks: &LimitPeaks, from: &str, to: &str) -> Vec<(f64, i64)> {
    peaks.between(from, to).unwrap().iter().map(|top| (top.used_pct, top.covered_since)).collect()
}

fn lines(home: &TempDir) -> usize {
    fs::read_to_string(home.path().join(PEAKS_FILE)).unwrap().lines().count()
}

#[tokio::test]
async fn a_peak_outlives_its_readings() {
    let home = tempfile::tempdir().unwrap();
    let monday = MONDAY + 9 * HOUR;
    let peaks = start(&home, "UTC");
    peaks.keep(&journal(&[(monday, 30.0), (monday + HOUR, 97.5), (monday + 2 * HOUR, 12.0)])).await;
    assert!(!peaks.owes(), "in the file before the caller goes on");
    drop(peaks);
    // Sunday: the journal kept nothing of Monday.
    let sunday = monday + 6 * 24 * HOUR;
    let peaks = start(&home, "UTC");
    peaks.keep(&journal(&[(sunday, 20.0)])).await;
    assert_eq!(tops(&peaks, "2026-12-14", "2026-12-20"), [(97.5, monday)]);
    assert_eq!(tops(&peaks, "2026-12-15", "2026-12-20"), [(20.0, monday)]);
    assert_eq!(lines(&home), 3, "since when, Monday, Sunday");
}

#[tokio::test]
async fn two_readings_around_midnight_belong_to_two_days() {
    // Each midnight in UTC: an ordinary one, and the ends of the days the
    // clocks go forward and back.
    for (zone, midnight, before, after) in [
        ("Europe/Berlin", "2026-12-14T23:00:00Z", "2026-12-14", "2026-12-15"),
        ("Europe/Berlin", "2026-03-29T22:00:00Z", "2026-03-29", "2026-03-30"),
        ("Europe/Berlin", "2026-10-25T23:00:00Z", "2026-10-25", "2026-10-26"),
        ("America/New_York", "2026-12-15T05:00:00Z", "2026-12-14", "2026-12-15"),
        ("America/New_York", "2026-03-09T04:00:00Z", "2026-03-08", "2026-03-09"),
        ("America/New_York", "2026-11-02T05:00:00Z", "2026-11-01", "2026-11-02"),
    ] {
        let home = tempfile::tempdir().unwrap();
        let at = instant(midnight);
        let peaks = start(&home, zone);
        peaks.keep(&journal(&[(at - 1, 80.0), (at, 10.0)])).await;
        let pct = |day: &str| tops(&peaks, day, day).iter().map(|top| top.0).collect::<Vec<_>>();
        assert_eq!((pct(before), pct(after)), (vec![80.0], vec![10.0]), "{zone} {midnight}");
    }
}

/// Whole hours of a UTC day, counted from the day's own midnight.
fn instant(utc: &str) -> i64 {
    let number = |range: std::ops::Range<usize>| utc[range].parse::<i64>().unwrap();
    let day = keepdeck_calendar::Day::new(number(0..4) as i16, number(5..7) as i8, number(8..10) as i8).unwrap();
    day.begins(&Zone::named("UTC").unwrap()).unwrap() + number(11..13) * HOUR
}

#[tokio::test]
async fn a_file_that_cannot_be_read_holds_nobody_up_and_stays_owed() {
    let home = tempfile::tempdir().unwrap();
    fs::create_dir(home.path().join(PEAKS_FILE)).unwrap();
    let peaks = start(&home, "UTC");
    peaks.keep(&journal(&[(MONDAY, 30.0)])).await;
    assert!(peaks.owes());
    assert_eq!(tops(&peaks, "2026-12-14", "2026-12-14"), [(30.0, MONDAY)]);
}

#[tokio::test]
async fn what_names_no_day_is_no_answer() {
    let home = tempfile::tempdir().unwrap();
    let peaks = start(&home, "UTC");
    assert_eq!(peaks.between("2026-02-30", "2026-03-01"), None);
    assert_eq!(peaks.between("monday", "2026-03-01"), None);
    assert_eq!(peaks.between("2026-03-01", "2026-03-02"), Some(vec![]));
}
