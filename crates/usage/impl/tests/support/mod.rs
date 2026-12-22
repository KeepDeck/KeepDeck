//! The ledger as the app runs it, on a real file, and what a session spent
//! by it.

#![allow(dead_code)] // Not every test file uses all of it.

pub mod claude_file;
pub mod files;
pub mod rows;

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use keepdeck_usage::domain::booking::Batch;
use keepdeck_usage::domain::ledger::ends::{EndAnswer, UnreadEnd};
use keepdeck_usage::domain::ledger::repairs::{Answer, Job};
use keepdeck_usage::domain::ledger::{work, Effect, Event, Session, State};
use keepdeck_usage::domain::port::SessionFiles;
use keepdeck_usage::domain::repair::SessionFile;
use keepdeck_usage::infrastructure::ledger::{start, LedgerMachine};
use keepdeck_usage::model::{CallTokens, Place, Tally, TokenCounts};
use keepdeck_usage::UsageCall;
use keepdeck_fsm::Work;
use keepdeck_fsm_runtime::request::Response;
use tokio::sync::watch;
use tokio::time::timeout;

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
    UsageCall { tally: Some(Tally { began, ..Tally::default() }), ..call("total", at, tokens) }
}

/// The page: what it was asked to read and did not answer yet.
#[derive(Default)]
struct Page(watch::Sender<Option<(u64, Asked)>>);

#[derive(Clone, Debug, PartialEq)]
pub enum Asked {
    Files(Session),
    End { session: Session, file: Option<String>, from: f64 },
}

impl SessionFiles for Page {
    fn read(&self, attempt: u64, session: &Session) {
        self.0.send_replace(Some((attempt, Asked::Files(session.clone()))));
    }

    fn read_end(&self, attempt: u64, session: &Session, file: Option<&str>, from: f64) {
        let end = Asked::End { session: session.clone(), file: file.map(Into::into), from };
        self.0.send_replace(Some((attempt, end)));
    }
}

/// The app's ledger, from one start to its end, and its page.
pub struct App(LedgerMachine, Arc<Page>);

impl App {
    /// It starts, whatever becomes of its store.
    pub fn begins(path: &Path) -> App {
        let page = Arc::new(Page::default());
        App(start(path.to_path_buf(), page.clone()), page)
    }

    pub async fn start(path: &Path) -> App {
        let app = App::begins(path);
        app.until(|state| !state.status().loading).await;
        app
    }

    /// By the paused clock, which runs only while nobody works: longer than
    /// all the machine waits for, and no time at all when nothing comes.
    pub async fn until(&self, holds: impl Fn(&State) -> bool) {
        let mut states = self.0.machine().state();
        let held = timeout(Duration::from_secs(24 * 60 * 60), states.wait_for(|at| holds(&at.value))).await;
        held.expect("it never comes").expect("the machine runs");
    }

    pub fn send(&self, event: Event) {
        self.0.send(event);
    }

    /// The app ends once nothing is left to do but what the page has to: what
    /// comes next opens the store as it was left.
    pub async fn ends(self) {
        self.until(|state| work(state).into_iter().all(|work| matches!(work, Work::Run(Effect::ReadFiles { .. } | Effect::ReadEnd { .. })))).await;
    }

    /// All it was told is in the store.
    pub async fn is_settled(&self) {
        self.until(State::is_settled).await;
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
        self.0.send(Event::Arrived(Box::new(batch)));
        // Answered behind it: from then on the batch is in the state read.
        self.follows(&session, at).await;
        self.until(|state| state.status().waiting == 0).await;
    }

    /// `pane-1` begins to follow the file of the session.
    pub async fn follows(&self, session: &Session, now: f64) {
        let end = Arc::new(UnreadEnd { place: place("pane-1"), file: Some(format!("/{}.jsonl", session.id)) });
        self.0.request(|ask| Event::ReadAgain { ask, session: session.clone(), seen: now, now, end }).await;
    }

    /// The page can read files, at `now`: whose it is asked for, and none
    /// where nothing is to be looked through.
    pub async fn page_reads(&self, now: f64) -> Option<Session> {
        self.0.send(Event::PageReads { now });
        tokio::select! {
            (_, session) = self.is_asked_for_files(now) => Some(session),
            () = self.until(|state| state.repairs().is_some_and(|listed| !listed.checking)) => None,
        }
    }

    /// What the page is to answer now.
    pub async fn is_asked(&self) -> (u64, Asked) {
        let mut asked = self.1 .0.subscribe();
        let ask = asked.wait_for(Option::is_some).await.expect("the page is there");
        ask.clone().expect("it was waited for")
    }

    /// The end of a file is asked for, and this is what it has.
    pub async fn end_read(&self, answer: EndAnswer, now: f64) -> Asked {
        let asked = timeout(Duration::from_secs(24 * 60 * 60), self.is_asked()).await;
        let (attempt, ask) = asked.expect("the page is asked");
        self.1 .0.send_replace(None);
        self.0.send(Event::EndRead { attempt, answer, now });
        let is_it = |work: &Work<_, _>| matches!(work, Work::Run(Effect::ReadEnd { attempt: asked, .. }) if *asked == attempt);
        self.until(|state| !work(state).into_iter().any(|work| is_it(&work))).await;
        ask
    }

    /// Whose files the page is to read. Of the ends it is asked for before
    /// that, there is nothing more.
    async fn is_asked_for_files(&self, now: f64) -> (u64, Session) {
        loop {
            if let (attempt, Asked::Files(session)) = self.is_asked().await {
                return (attempt, session);
            }
            self.end_read(EndAnswer::Read { calls: Vec::new(), whole: true }, now).await;
        }
    }

    /// Whether the page has something to answer.
    pub fn asks_the_page(&self) -> bool {
        self.1 .0.borrow().is_some()
    }

    /// The page answers with these files, and they are looked through.
    pub async fn files_read(&self, files: Vec<SessionFile>, now: f64) {
        let asked = timeout(Duration::from_secs(24 * 60 * 60), self.is_asked_for_files(now)).await;
        let (attempt, _) = asked.expect("the page is asked");
        self.1 .0.send_replace(None);
        self.0.send(Event::FilesRead { attempt, files, now });
        self.until(|state| state.repairs().is_some_and(|listed| !listed.checking)).await;
    }

    /// Something about double counts is decided, answered as the page hears it.
    pub async fn asked(&self, job: Job, now: f64) -> Answer {
        match self.0.request(|ask| Event::Repair { ask, job: Arc::new(job), now }).await {
            Response::Replied(answer) => answer,
            other => panic!("no answer: {other:?}"),
        }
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
