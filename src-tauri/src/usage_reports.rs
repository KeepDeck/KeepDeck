//! `usage-reports.jsonl` — the provider window-report journal: the history
//! of `usedPct` readings the exhaustion forecast computes its pace from.
//! Same durability contract as the usage history; schema, retention and
//! deduplication live in the webview's domain. Here are three doors onto the
//! file: a whole read, a flushed append, an atomic rewrite.

use std::path::PathBuf;

use keepdeck_fs::jsonl;

const USAGE_REPORTS_FILE: &str = "usage-reports.jsonl";

fn log_path() -> Result<PathBuf, String> {
    let dir = crate::paths::keepdeck_home().ok_or("no home directory for app state")?;
    Ok(dir.join(USAGE_REPORTS_FILE))
}

#[tauri::command(async)]
pub fn usage_reports_load() -> Result<Vec<String>, String> {
    jsonl::load(&log_path()?).map_err(|error| error.to_string())
}

#[tauri::command(async)]
pub fn usage_reports_append(lines: Vec<String>) -> Result<(), String> {
    jsonl::append(&log_path()?, &lines).map_err(|error| error.to_string())
}

#[tauri::command(async)]
pub fn usage_reports_compact(lines: Vec<String>) -> Result<(), String> {
    let joined = jsonl::join(&lines).map_err(|error| error.to_string())?;
    keepdeck_fs::write_atomic(&log_path()?, joined.as_bytes()).map_err(|error| error.to_string())
}
