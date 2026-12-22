//! The ledger as the app runs it, on a real file, and what a session spent
//! by it.

#![allow(dead_code)] // Not every test file uses all of it.

use std::path::Path;
use std::sync::Arc;

use keepdeck_usage::domain::booking::Batch;
use keepdeck_usage::domain::bucket::Slot;
use keepdeck_usage::domain::ledger::{Event, Session, State};
use keepdeck_usage::domain::port::Announce;
use keepdeck_usage::infrastructure::ledger::{start, LedgerMachine};
use keepdeck_usage::model::{CallTokens, Place, Tally, TokenCounts};
use keepdeck_usage::UsageCall;

struct Nobody;

impl Announce for Nobody {
    fn booked(&self, _: Session, _: Vec<Slot>) {}
}

pub fn session(id: &str) -> Session {
    Session { agent: "claude".into(), id: id.into() }
}

pub fn place(pane: &str) -> Place {
    Place {
        workspace_id: "ws".into(),
        workspace_name: "Workspace".into(),
        workspace_cwd: "/w".into(),
        pane_id: pane.into(),
        pane_name: "claude".into(),
        worktree: None,
        team: None,
    }
}

pub fn call(id: &str, at: f64, tokens: CallTokens) -> UsageCall {
    UsageCall { id: id.into(), at, provider: "anthropic".into(), model: "claude-opus-5-5".into(), mode: None, tokens, tally: None }
}

pub fn total(at: f64, began: f64, tokens: CallTokens) -> UsageCall {
    UsageCall { tally: Some(Tally { began }), ..call("total", at, tokens) }
}

/// The app's ledger, from one start to its end.
pub struct App(LedgerMachine);

impl App {
    pub async fn start(path: &Path) -> App {
        let app = App(start(path.to_path_buf(), Arc::new(Nobody)));
        app.until(|state| !state.status().loading).await;
        app
    }

    pub async fn until(&self, holds: impl Fn(&State) -> bool) {
        self.0.machine().state().wait_for(|at| holds(&at.value)).await.expect("the machine runs");
    }

    pub fn state(&self) -> State {
        self.0.machine().state().borrow().value.clone()
    }

    pub async fn bound(&self, session: &Session, at: f64) {
        self.0.send(Event::Bound { session: session.clone(), at });
        self.until(|state| state.contents().is_some_and(|contents| contents.sessions.contains_key(session))).await;
    }

    /// Hand the calls over and wait until they are decided.
    pub async fn reported(&self, id: &str, at: f64, calls: Vec<UsageCall>) {
        self.batch(Batch { agent: "claude".into(), session: id.into(), place: place("pane-1"), captured_at: at, calls }).await;
    }

    pub async fn batch(&self, batch: Batch) {
        let (session, at) = (Session { agent: batch.agent.clone(), id: batch.session.clone() }, batch.captured_at);
        self.0.send(Event::Arrived(Arc::new(batch)));
        // Answered behind it: from then on the batch is in the state read.
        self.0.request(|ask| Event::ReadAgain { ask, session, seen: at, now: at }).await;
        self.until(|state| state.status().waiting == 0).await;
    }

    /// What the session spent, and on how many calls.
    pub fn spent(&self, id: &str) -> (TokenCounts, i64) {
        let state = self.state();
        let mut spent = (TokenCounts::default(), 0);
        for bucket in state.contents().unwrap().sessions.get(&session(id)).iter().flat_map(|held| held.buckets.values()) {
            spent.0.add(&bucket.tokens);
            spent.1 += bucket.calls;
        }
        spent
    }

    /// Input, output and calls: enough where nothing else was spent.
    pub fn in_out(&self, id: &str) -> (f64, f64, i64) {
        let (tokens, calls) = self.spent(id);
        (tokens.input.unwrap_or(0.0), tokens.output.unwrap_or(0.0), calls)
    }
}
