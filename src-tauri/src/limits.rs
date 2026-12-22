//! The providers' limits' doors for the page: what is known of them told
//! down one channel, and what only the page can see or do handed over — its
//! plugins' sources, its agents, what their sessions said. The limits —
//! their machines, their files in the KeepDeck home, every rule — are
//! `keepdeck-limits`.

use std::sync::Arc;

use keepdeck_limits::infrastructure::doors::Limits;
use keepdeck_limits::infrastructure::page::Page;
use keepdeck_limits::infrastructure::wire::{AccountForm, ClaimForm, LimitsTold};
use keepdeck_limits::infrastructure::PeaksForm;
use tauri::ipc::Channel;
use tauri::State;

/// The limits of this run — none with no KeepDeck home to hold them, which a
/// running app always has: it leaves before setup without one.
pub struct LimitsState {
    limits: Option<Limits>,
}

impl LimitsState {
    /// Call where a tokio runtime is entered.
    pub fn start() -> LimitsState {
        LimitsState { limits: crate::paths::keepdeck_home().map(|home| Limits::start_at(&home)) }
    }
}

/// The page's end of the limits' channel. A page gone is no failure: the
/// next page subscribes anew.
struct PageChannel(Channel<LimitsTold>);

impl Page for PageChannel {
    fn send(&self, told: LimitsTold) {
        let _ = self.0.send(told);
    }
}

/// The page's channel for the limits. It tells of its sources, of who runs
/// and whether it is hidden after this: what a page before it told is
/// forgotten.
#[tauri::command]
pub fn limits_subscribe(state: State<LimitsState>, on_limits: Channel<LimitsTold>) {
    if let Some(limits) = &state.limits {
        limits.subscribe(Arc::new(PageChannel(on_limits)));
    }
}

/// The agent has a source of its limits, a first one or another; or none any
/// more.
#[tauri::command]
pub fn limits_source(state: State<LimitsState>, agent: String, declared: bool) {
    match &state.limits {
        Some(limits) if declared => limits.declared(agent),
        Some(limits) => limits.gone(agent),
        None => {}
    }
}

/// The agent's first process started, or its last one ended.
#[tauri::command]
pub fn limits_agent_runs(state: State<LimitsState>, agent: String, runs: bool) {
    if let Some(limits) = &state.limits {
        limits.runs(agent, runs);
    }
}

#[tauri::command]
pub fn limits_page_hidden(state: State<LimitsState>, hidden: bool) {
    if let Some(limits) = &state.limits {
        limits.hidden(hidden);
    }
}

/// What a pane's session said of its agent's account.
#[tauri::command]
pub fn limits_claim(state: State<LimitsState>, claim: ClaimForm) {
    if let Some(limits) = &state.limits {
        limits.claimed(claim);
    }
}

/// The pane has a new session, its process ended, or it was closed.
#[tauri::command]
pub fn limits_pane_anew(state: State<LimitsState>, pane: String) {
    if let Some(limits) = &state.limits {
        limits.anew(pane);
    }
}

/// The read asked for by this attempt ended: with an account, or without.
#[tauri::command]
pub fn limits_read_ended(state: State<LimitsState>, attempt: u64, account: Option<AccountForm>) {
    if let Some(limits) = &state.limits {
        limits.read(attempt, account);
    }
}

/// Whether anything took the notice asked for by this attempt.
#[tauri::command]
pub fn limits_announced(state: State<LimitsState>, attempt: u64, shown: bool) {
    if let Some(limits) = &state.limits {
        limits.announced(attempt, shown);
    }
}

/// Every limit window's highest reading from `from` to `to`, days of the
/// reader's calendar named as "2026-12-22" and both included, and since when
/// any are known; null for what names no day.
#[tauri::command]
pub fn limits_peaks(state: State<LimitsState>, from: String, to: String) -> Option<PeaksForm> {
    state.limits.as_ref().map_or_else(|| Some(PeaksForm::default()), |limits| limits.between(&from, &to))
}
