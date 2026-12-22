//! The usage ledger's doors for the page: how it stands told down a channel,
//! its figures answered when asked for, and what the page's agents did handed
//! over. The ledger — its machine, its
//! store in the KeepDeck home, every rule — is `keepdeck-usage`.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;

use keepdeck_lifecycle_api::PaneId;
use keepdeck_usage::domain::figures::ask::{Question, Reply};
use keepdeck_usage::domain::model::Place;
use keepdeck_usage::domain::places::teams::KnownTeams;
use keepdeck_usage::domain::port::PriceList;
use keepdeck_usage::domain::repair::decided::{Offer, Pick};
use keepdeck_usage::domain::repair::SessionFile;
use keepdeck_usage::infrastructure::doors::Usage;
use keepdeck_usage::infrastructure::ledger::restore::{backups, Backup};
use keepdeck_usage::infrastructure::publisher::Page;
use keepdeck_usage::infrastructure::wire::{end_read, readable, BackupForm, NotNowForm, RepairForm, SessionFilesForm, UsageTold};
use tauri::ipc::Channel;
use tauri::State;

/// The usage of this run — none with no KeepDeck home to hold it, which a
/// running app always has: it leaves before setup without one.
pub struct UsageState {
    usage: Option<Usage>,
}

impl UsageState {
    /// Call where a tokio runtime is entered. Without a list of the makers'
    /// prices nothing is asked of the network.
    pub fn start(prices: Option<Arc<dyn PriceList>>) -> UsageState {
        UsageState { usage: crate::paths::keepdeck_home().map(|home| Usage::start_in(&home, prices)) }
    }
}

/// How long the app's way out may wait for the ledger: what it has gathered
/// is due within a quarter second, and booked in a few milliseconds.
const SETTLE: Duration = Duration::from_millis(500);

impl UsageState {
    /// What to call when the process of a pane is over, with whether it was
    /// seen to end and nobody goes on writing for it.
    pub fn on_pane_over(&self) -> impl Fn(PaneId, bool) + Send + 'static {
        let tell = self.usage.as_ref().map(Usage::on_pane_over);
        move |pane, seen| {
            if let Some(tell) = &tell {
                tell(pane.to_string(), seen);
            }
        }
    }

    /// The app is going: what the ledger was handed is booked first, unless
    /// it takes longer than a quit may. With nothing to book, no wait at all.
    pub fn settle(&self) {
        if let Some(usage) = &self.usage {
            tauri::async_runtime::block_on(usage.settled(SETTLE));
        }
    }
}

/// The page's end of the ledger's channel. A page gone is no failure: the
/// next page subscribes anew.
struct PageChannel(Channel<UsageTold>);

impl Page for PageChannel {
    fn send(&self, told: UsageTold) {
        let _ = self.0.send(told);
    }
}

/// The page's channel for the ledger: how it stands and what was counted
/// twice, now and with every change, and what the page is asked for. Off the
/// main thread, for it waits while a change is being told.
#[tauri::command(async)]
pub fn usage_subscribe(state: State<'_, UsageState>, on_usage: Channel<UsageTold>) {
    if let Some(usage) = &state.usage {
        usage.subscribe(Arc::new(PageChannel(on_usage)));
    }
}

/// The figures of Statistics, as many questions as a screen has in one: all
/// answered from one state of the ledger. None while it is not loaded. Off
/// the main thread, for every row of the ledger is counted.
#[tauri::command(async)]
pub fn usage_ask(state: State<'_, UsageState>, questions: Vec<Question>) -> Option<Reply> {
    state.usage.as_ref()?.ask(&questions)
}

/// The page can show notices now, or by other settings than before.
#[tauri::command]
pub fn usage_page_listens(state: State<UsageState>) {
    if let Some(usage) = &state.usage {
        usage.page_listens();
    }
}

/// The page showed these of the awards this attempt asked it to tell of.
#[tauri::command]
pub fn usage_awards_shown(state: State<UsageState>, attempt: u64, ids: BTreeSet<String>) {
    if let Some(usage) = &state.usage {
        usage.awards_shown(attempt, ids);
    }
}

/// Whether anything took the digest this attempt asked it to tell of.
#[tauri::command]
pub fn usage_digest_shown(state: State<UsageState>, attempt: u64, shown: bool) {
    if let Some(usage) = &state.usage {
        usage.digest_shown(attempt, shown);
    }
}

/// An agent reported at these times (unix ms), whether or not it used
/// anything.
#[tauri::command]
pub fn usage_reported(state: State<UsageState>, at: Vec<f64>) {
    if let Some(usage) = &state.usage {
        usage.reported(&at);
    }
}

/// The deck accepted a session for a pane, at `at` (unix ms).
#[tauri::command]
pub fn usage_bound(state: State<UsageState>, agent: String, session_id: String, at: f64) {
    if let Some(usage) = &state.usage {
        usage.bound(agent, session_id, at);
    }
}

/// What the deck and its session journal knew of teams at the page's start.
/// Off the main thread, for it is every session the journal holds.
#[tauri::command(async)]
pub fn usage_teams_known(state: State<'_, UsageState>, known: KnownTeams) {
    if let Some(usage) = &state.usage {
        usage.teams_known(known);
    }
}

/// Calls the panes reported, handed over in the order they came: they are
/// booked in the ledger's own time, and told down its channel. Read off the
/// main thread, for a file read again is thousands of them; the page keeps
/// the order, it hands nothing more over before this has answered.
#[tauri::command(async)]
pub fn usage_book_calls(state: State<'_, UsageState>, reports: Vec<serde_json::Value>) {
    if let Some(usage) = &state.usage {
        for report in readable(reports) {
            usage.book(report);
        }
    }
}

/// From when (unix ms) `file` of the session must be read again, which the
/// pane of `place` follows from now on; none when that cannot be told.
#[tauri::command]
pub async fn usage_since(
    state: State<'_, UsageState>,
    agent: String,
    session_id: String,
    seen: f64,
    place: Place,
    file: String,
) -> Result<Option<f64>, ()> {
    Ok(match &state.usage {
        Some(usage) => usage.since(agent, session_id, seen, place, file).await,
        None => None,
    })
}

/// The page can read the files of sessions now, and answers whenever it is
/// asked for some.
#[tauri::command]
pub fn usage_page_reads(state: State<UsageState>) {
    if let Some(usage) = &state.usage {
        usage.page_reads();
    }
}

/// What the files say of the session this attempt asked for; none where they
/// cannot be read. Off the main thread, for they can be tens of thousands of
/// rows.
#[tauri::command(async)]
pub fn usage_files_read(state: State<'_, UsageState>, attempt: u64, files: Vec<SessionFile>) {
    if let Some(usage) = &state.usage {
        usage.files_read(attempt, files);
    }
}

/// What the end of a file has that this attempt asked for. Off the main
/// thread, for a session never booked is thousands of calls.
#[tauri::command(async)]
pub fn usage_end_answered(state: State<'_, UsageState>, attempt: u64, answer: serde_json::Value) {
    if let Some(usage) = &state.usage {
        usage.end_read(attempt, end_read(answer));
    }
}

/// Take the chosen lines out of the figures, a copy of the history first.
#[tauri::command]
pub async fn usage_repair_apply(state: State<'_, UsageState>, picks: Vec<Pick>, files: Vec<SessionFilesForm>) -> Result<RepairForm, ()> {
    let Some(usage) = &state.usage else { return Ok(no_ledger()) };
    Ok(usage.apply(picks, files.into_iter().map(|of| (of.session, of.files)).collect()).await)
}

/// Leave the lines as they are for good.
#[tauri::command]
pub async fn usage_repair_keep(state: State<'_, UsageState>, offers: Vec<Offer>) -> Result<RepairForm, ()> {
    let Some(usage) = &state.usage else { return Ok(no_ledger()) };
    Ok(usage.keep(offers).await)
}

/// Put back what was taken out, by the numbers of the decisions.
#[tauri::command]
pub async fn usage_repair_undo(state: State<'_, UsageState>, ids: Vec<i64>) -> Result<RepairForm, ()> {
    let Some(usage) = &state.usage else { return Ok(no_ledger()) };
    Ok(usage.undo(ids).await)
}

fn no_ledger() -> RepairForm {
    RepairForm::NotNow { why: NotNowForm::Stopped }
}

/// The copies the history can go back to, each with the command that does it.
#[tauri::command(async)]
pub fn usage_backups() -> Result<Vec<BackupForm>, String> {
    let Some(home) = crate::paths::keepdeck_home() else { return Ok(Vec::new()) };
    let program = std::env::current_exe().map_err(|error| error.to_string())?;
    let backups = backups(&home).map_err(|error| error.to_string())?;
    let form = |Backup { name, bytes, at, kind }| BackupForm { command: crate::usage_restore::command(&home, &program, &name), name, bytes, at, kind };
    Ok(backups.into_iter().map(form).collect())
}

/// Where the totals of an agent's session were saved, if they were: claude
/// deletes its own files after a while. `usage-totals/<session>.jsonl` holds
/// them as they stood there, with the starts and the dated rows around them,
/// and nothing of the conversation. The app only ever reads it.
#[tauri::command]
pub fn usage_saved_totals(session_id: String) -> Option<String> {
    if !keepdeck_fs::is_safe_segment(&session_id) {
        return None;
    }
    let saved = crate::paths::keepdeck_home()?.join("usage-totals").join(format!("{session_id}.jsonl"));
    saved.is_file().then(|| saved.to_string_lossy().into_owned())
}

#[cfg(test)]
mod end_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_totals_are_found_by_the_session_and_nowhere_else() {
        let folder = crate::paths::keepdeck_home().unwrap().join("usage-totals");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("s.jsonl"), "").unwrap();
        std::fs::write(folder.with_file_name("beside.jsonl"), "").unwrap();
        assert_eq!(usage_saved_totals("s".into()), Some(folder.join("s.jsonl").to_string_lossy().into_owned()));
        for id in ["t", "../beside", ""] {
            assert_eq!(usage_saved_totals(id.into()), None, "{id:?}");
        }
    }
}
