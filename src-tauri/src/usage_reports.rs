//! `usage-reports.jsonl` — the provider window-report journal: the history
//! of `usedPct` readings the exhaustion forecast computes its pace from.
//! Same durability contract as the usage history; schema, retention and
//! deduplication live in the webview's domain. Here are three doors onto the
//! file — a whole read, a flushed append, an atomic rewrite — and one onto
//! the peaks kept of its readings (`keepdeck-limits`), which outlive them.
//!
//! The journal is the peaks' source: what it holds is taken in before the
//! page has it, for the page may drop old lines as its first act, and none
//! may be dropped while a peak is not in the peaks' own file yet.

use std::path::PathBuf;
use std::sync::Arc;

use keepdeck_fs::jsonl;
use keepdeck_limits::infrastructure::{LimitPeaks, PeaksForm};
use tauri::State;

const USAGE_REPORTS_FILE: &str = "usage-reports.jsonl";

fn log_path() -> Result<PathBuf, String> {
    let dir = crate::paths::keepdeck_home().ok_or("no home directory for app state")?;
    Ok(dir.join(USAGE_REPORTS_FILE))
}

/// The limits' peaks of this run — none with no KeepDeck home to hold them,
/// which a running app always has: it leaves before setup without one.
pub struct LimitsState {
    peaks: Option<LimitPeaks>,
}

impl LimitsState {
    /// Call where a tokio runtime is entered.
    pub fn start() -> LimitsState {
        LimitsState { peaks: crate::paths::keepdeck_home().map(|home| LimitPeaks::start_at(&home)) }
    }
}

#[tauri::command]
pub async fn usage_reports_load(limits: State<'_, LimitsState>) -> Result<Vec<String>, String> {
    let path = log_path()?;
    let read = keepdeck_fsm_runtime::supervised(move || jsonl::load(&path).map_err(|error| error.to_string()));
    let lines = Arc::new(read.await?);
    if let Some(peaks) = &limits.peaks {
        peaks.keep(&lines).await;
    }
    Ok(Arc::unwrap_or_clone(lines))
}

#[tauri::command(async)]
pub fn usage_reports_append(lines: Vec<String>) -> Result<(), String> {
    jsonl::append(&log_path()?, &lines).map_err(|error| error.to_string())
}

#[tauri::command(async)]
pub fn usage_reports_compact(limits: State<LimitsState>, lines: Vec<String>) -> Result<(), String> {
    if limits.peaks.as_ref().is_some_and(LimitPeaks::owes) {
        return Err("peaks-owed".into());
    }
    let joined = jsonl::join(&lines).map_err(|error| error.to_string())?;
    keepdeck_fs::write_atomic(&log_path()?, joined.as_bytes()).map_err(|error| error.to_string())
}

/// Every limit window's highest reading from `from` to `to`, days of the
/// reader's calendar named as "2026-12-22" and both included; null for what
/// names no day.
#[tauri::command]
pub fn limits_peaks(limits: State<LimitsState>, from: String, to: String) -> Option<PeaksForm> {
    limits.peaks.as_ref().map_or_else(|| Some(PeaksForm::default()), |peaks| peaks.between(&from, &to))
}
