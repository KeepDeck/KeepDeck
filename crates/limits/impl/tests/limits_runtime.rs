//! The limits as the app runs them: the three machines linked, on real
//! files, and a page that only listens.

use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use keepdeck_calendar::Zone;
use keepdeck_limits::infrastructure::doors::{Limits, Stores};
use keepdeck_limits::infrastructure::file::{PeaksFile, PEAKS_FILE};
use keepdeck_limits::infrastructure::journal::{JournalFile, JOURNAL_FILE};
use keepdeck_limits::infrastructure::last_windows::{LastFile, LAST_FILE};
use keepdeck_limits::infrastructure::page::Page;
use keepdeck_limits::infrastructure::wire::{AccountStandingForm, ClaimForm, LimitsTold, StandingForm};
use tempfile::TempDir;

const MINUTE: i64 = 60_000;
const HOUR: i64 = 60 * MINUTE;

fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64
}

fn start(home: &TempDir) -> Limits {
    let at = |file: &str| home.path().join(file);
    let stores = Stores {
        journal: Arc::new(JournalFile::new(at(JOURNAL_FILE))),
        last: Arc::new(LastFile::new(at(LAST_FILE))),
        peaks: Arc::new(PeaksFile::new(at(PEAKS_FILE))),
    };
    Limits::start(stores, Arc::new(Zone::named("UTC").unwrap()))
}

fn path(home: &TempDir, file: &str) -> PathBuf {
    home.path().join(file)
}

fn text(home: &TempDir, file: &str) -> String {
    fs::read_to_string(path(home, file)).unwrap_or_default()
}

fn line(agent: &str, at: i64, used_pct: f64) -> String {
    format!(r#"{{"agent":"{agent}","windowMinutes":300,"usedPct":{used_pct},"reportedAt":{at},"resetsAt":null}}"#)
}

fn claim(agent: &str, at: i64, used_pct: f64) -> ClaimForm {
    let window = format!(r#"{{"usedPct":{used_pct},"resetsAt":null,"windowMinutes":300}}"#);
    let account = format!(r#"{{"kind":"reported","windows":[{window}],"reportedAt":{at}}}"#);
    let text = format!(r#"{{"agent":"{agent}","pane":"p","account":{account},"witness":{{"kind":"notNeeded"}},"replay":false,"takenAt":null}}"#);
    serde_json::from_str(&text).unwrap()
}

#[derive(Default)]
struct Listens(Mutex<Vec<LimitsTold>>);

impl Page for Listens {
    fn send(&self, told: LimitsTold) {
        self.0.lock().unwrap().push(told);
    }
}

impl Listens {
    fn standing(&self) -> Option<StandingForm> {
        self.0.lock().unwrap().iter().rev().find_map(|told| match told {
            LimitsTold::Standing { standing } => standing.clone(),
            _ => None,
        })
    }

    fn standings(&self) -> usize {
        self.0.lock().unwrap().iter().filter(|told| matches!(told, LimitsTold::Standing { .. })).count()
    }

    /// The use the page is told of the agent's one window.
    fn used(&self, agent: &str) -> Option<f64> {
        let standing = self.standing()?;
        let found = standing.agents.into_iter().find(|each| each.agent == agent)?;
        let AccountStandingForm::Reported { windows, .. } = found.account else { return None };
        windows.first().map(|window| window.used_pct)
    }
}

/// Wait for a fact that stays true.
async fn until(what: &str, holds: impl Fn() -> bool) {
    for _ in 0..500 {
        if holds() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("never came: {what}");
}

/// Since when the agent's peaks are known, asked over all the days there may
/// be readings of.
fn since(limits: &Limits, agent: &str) -> Option<i64> {
    let peaks = limits.between("2000-01-01", "2100-01-01").unwrap().peaks;
    peaks.iter().find(|peak| peak.window.agent == agent).map(|peak| peak.covered_since)
}

#[tokio::test]
async fn a_reading_reaches_the_page_the_journal_and_the_peaks_and_outlives_the_run() {
    let home = tempfile::tempdir().unwrap();
    let (page, at) = (Arc::new(Listens::default()), now() - MINUTE);
    let limits = start(&home);
    limits.subscribe(page.clone());
    limits.claimed(claim("codex", at, 41.5));
    until("the page is told", || page.used("codex") == Some(41.5)).await;
    until("the journal has it", || text(&home, JOURNAL_FILE).contains(r#""usedPct":41.5"#)).await;
    until("the peaks have it", || text(&home, PEAKS_FILE).contains(r#""usedPct":41.5"#)).await;
    until("the last accounts have it", || text(&home, LAST_FILE).contains(r#""usedPct":41.5"#)).await;
    drop(limits);
    let (limits, page) = (start(&home), Arc::new(Listens::default()));
    limits.subscribe(page.clone());
    until("the next run shows it", || page.used("codex") == Some(41.5)).await;
    until("its peaks are known", || since(&limits, "codex") == Some(at)).await;
    assert_eq!(text(&home, JOURNAL_FILE).lines().count(), 1, "an echo is not written again");
}

#[tokio::test]
async fn a_limit_is_known_since_its_first_line_though_the_peaks_file_was_there_before_it() {
    let home = tempfile::tempdir().unwrap();
    let (long_ago, week_ago) = (now() - 90 * 24 * HOUR, now() - 7 * 24 * HOUR);
    // The peaks' file knows codex alone, and longer than the journal does.
    let covered = format!(r#"{{"kind":"covered","agent":"codex","windowMinutes":300.0,"since":{long_ago}}}"#);
    fs::write(path(&home, PEAKS_FILE), format!("{covered}\n")).unwrap();
    let lines = [line("claude", week_ago, 90.0), line("codex", week_ago, 50.0), line("claude", now() - HOUR, 10.0)];
    fs::write(path(&home, JOURNAL_FILE), lines.join("\n") + "\n").unwrap();
    let limits = start(&home);
    // Taken in before anything was read: nothing ran since the start.
    limits.claimed(claim("claude", now() - MINUTE, 12.0));
    until("both files are read", || since(&limits, "codex") == Some(long_ago)).await;
    until("the readings are handed in", || since(&limits, "claude").is_some()).await;
    assert_eq!(since(&limits, "claude"), Some(week_ago));
    until("the old lines left the journal", || !text(&home, JOURNAL_FILE).contains(&week_ago.to_string())).await;
    assert!(text(&home, PEAKS_FILE).contains(r#""usedPct":90.0"#), "their peak is kept");
    let copy = text(&home, "usage-reports.jsonl.before-limits.bak");
    assert_eq!(copy.lines().take(3).collect::<Vec<_>>(), lines, "and so is the journal as it was");
    assert!(text(&home, JOURNAL_FILE).contains(r#""usedPct":12.0"#));
}

#[tokio::test]
async fn while_the_peaks_cannot_be_written_the_journal_keeps_its_old_lines() {
    let home = tempfile::tempdir().unwrap();
    let old = line("claude", now() - 7 * 24 * HOUR, 90.0);
    fs::write(path(&home, JOURNAL_FILE), format!("{old}\n")).unwrap();
    fs::create_dir(path(&home, PEAKS_FILE)).unwrap();
    let limits = start(&home);
    limits.claimed(claim("claude", now() - MINUTE, 12.0));
    until("the reading is added", || text(&home, JOURNAL_FILE).contains(r#""usedPct":12.0"#)).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(text(&home, JOURNAL_FILE).starts_with(&old));
    drop(limits);
    fs::remove_dir(path(&home, PEAKS_FILE)).unwrap();
    let limits = start(&home);
    until("the next run has the peak", || since(&limits, "claude").is_some()).await;
    until("and drops the line", || !text(&home, JOURNAL_FILE).contains(r#""usedPct":90"#)).await;
    assert!(text(&home, PEAKS_FILE).contains(r#""usedPct":90.0"#));
}

#[tokio::test]
async fn a_journal_that_cannot_be_read_stays_as_it_is() {
    let home = tempfile::tempdir().unwrap();
    fs::create_dir(path(&home, JOURNAL_FILE)).unwrap();
    let page = Arc::new(Listens::default());
    let limits = start(&home);
    limits.subscribe(page.clone());
    limits.claimed(claim("codex", now() - MINUTE, 41.5));
    until("the limits are said all the same", || page.used("codex") == Some(41.5)).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(path(&home, JOURNAL_FILE).is_dir());
    assert_eq!(since(&limits, "codex"), None, "the peaks hear of nothing yet");
}

#[tokio::test]
async fn a_page_that_comes_is_told_how_all_stands_and_asked_for_its_reads() {
    let home = tempfile::tempdir().unwrap();
    let limits = start(&home);
    limits.claimed(claim("codex", now() - MINUTE, 41.5));
    let first = Arc::new(Listens::default());
    limits.subscribe(first.clone());
    until("it is told", || first.used("codex") == Some(41.5)).await;
    let second = Arc::new(Listens::default());
    limits.subscribe(second.clone());
    assert_eq!(second.used("codex"), Some(41.5), "at once");
    limits.declared("codex".into());
    let asked = |page: &Listens| page.0.lock().unwrap().iter().any(|told| matches!(told, LimitsTold::Read { .. }));
    until("it is asked for a read", || asked(&second)).await;
    assert!(!asked(&first), "the one before it hears no more");
}

#[tokio::test]
async fn of_many_reports_in_a_second_the_page_is_told_the_last() {
    let home = tempfile::tempdir().unwrap();
    let (limits, page) = (start(&home), Arc::new(Listens::default()));
    limits.subscribe(page.clone());
    let begun = std::time::Instant::now();
    for step in 0..30 {
        limits.claimed(claim("codex", now() - MINUTE + step, 10.0 + step as f64));
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    until("the last is told", || page.used("codex") == Some(39.0)).await;
    // One at the subscription, one at once, and one for each second after.
    let most = 3 + begun.elapsed().as_secs() as usize;
    assert!(page.standings() <= most, "{} of at most {most}", page.standings());
}
