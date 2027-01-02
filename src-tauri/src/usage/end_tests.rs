//! What an agent writes as it is stopped, with its pane gone: the app's half.
//!
//! What the page and the app say to each other of it stands in
//! `integration/usageEnd.json`. The page's half (`integration/usageEnd.test.ts`)
//! makes the same of it with claude's own plugin, so neither side is tested
//! against its own idea of the other. Here it is said to the ledger with real
//! processes that write the file, and to the app by the names of its commands.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use keepdeck_fsm_runtime::request::Response;
use keepdeck_lifecycle::domain::ids::PaneId;
use keepdeck_lifecycle::domain::machine::queries::preview;
use keepdeck_lifecycle::domain::machine::Event;
use keepdeck_lifecycle::domain::model::{Answer, Consent, Intent};
use rusqlite::Connection;
use serde::Deserialize;
use serde_json::{json, Value};
use tauri::Manager;
use tokio::sync::Notify;

use super::*;
use crate::lifecycle::testing::owners_until_idle_but;
use crate::session_machine::tests::{rig_told, test_project_id, Rig};
use crate::test_app;

const PATIENCE: Duration = Duration::from_secs(20);

#[derive(Clone, Deserialize)]
struct Said {
    command: String,
    args: Value,
}

#[derive(Deserialize)]
struct Recorded {
    rows: Rows,
    since: Vec<Said>,
    ask: Value,
    read: Read,
    answers: Vec<Said>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Rows {
    as_it_goes: Vec<Value>,
    at_the_end: Value,
    /// When the file was written last, unix ms.
    written: f64,
}

#[derive(Deserialize)]
struct Read {
    #[serde(flatten)]
    said: Said,
    answer: Value,
}

/// The day it is recorded of, unix ms: 2026-03-04.
const DAY: i64 = 1_772_582_400_000;
const DAY_LASTS: i64 = 86_400_000;

impl Recorded {
    /// As it would be of tomorrow, its files in `dir`: a new store counts no
    /// total of a time before it was made.
    fn in_folder(dir: &Path) -> Recorded {
        let tomorrow = "SELECT date('now', '+1 day'), unixepoch('now', '+1 day', 'start of day')";
        let tomorrow = Connection::open_in_memory().unwrap().query_row(tomorrow, [], |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?)));
        let (name, starts) = tomorrow.unwrap();
        let recorded = include_str!("../../../integration/usageEnd.json").replace("/made/up/", &format!("{}/", dir.display())).replace("2026-03-04", &name);
        let mut recorded = serde_json::from_str(&recorded).unwrap();
        each_number(&mut recorded, &|number| match number.as_i64() {
            Some(at) if (DAY..DAY + DAY_LASTS).contains(&at) => (at - DAY + starts * 1000).into(),
            _ => number.clone(),
        });
        serde_json::from_value(recorded).unwrap()
    }

    fn file(&self) -> PathBuf {
        self.read.said.args["tail"]["path"].as_str().unwrap().into()
    }

    /// The file as it was when it was recorded: whoever wrote it, it was
    /// written then.
    fn dated(&self) {
        let written = SystemTime::UNIX_EPOCH + Duration::from_millis(self.rows.written as u64);
        fs::File::options().append(true).open(self.file()).unwrap().set_modified(written).unwrap();
    }
}

fn each_number(value: &mut Value, change: &dyn Fn(&serde_json::Number) -> serde_json::Number) {
    match value {
        Value::Number(number) => *number = change(number),
        Value::Array(values) => values.iter_mut().for_each(|value| each_number(value, change)),
        Value::Object(fields) => fields.values_mut().for_each(|value| each_number(value, change)),
        Value::Null | Value::Bool(_) | Value::String(_) => {}
    }
}

/// As the page reads it, which knows one kind of number.
fn plain(mut value: Value) -> Value {
    each_number(&mut value, &|number| serde_json::Number::from_f64(number.as_f64().unwrap()).unwrap());
    value
}

/// The ends the page is asked to read, as its channel carries them.
#[derive(Default)]
struct Asks {
    waiting: Mutex<Vec<Value>>,
    heard: Notify,
}

impl Page for Asks {
    fn send(&self, told: UsageTold) {
        if matches!(told, UsageTold::ReadEnd { .. }) {
            self.waiting.lock().unwrap().push(serde_json::to_value(told).unwrap());
            self.heard.notify_one();
        }
    }
}

impl Asks {
    async fn next(&self) -> Value {
        let next = async {
            loop {
                if let Some(ask) = self.waiting.lock().unwrap().pop() {
                    return ask;
                }
                self.heard.notified().await;
            }
        };
        tokio::time::timeout(PATIENCE, next).await.expect("the page is asked")
    }
}

/// The ask as it was recorded, and the attempt it really is.
fn attempt_of(ask: &mut Value) -> u64 {
    std::mem::replace(&mut ask["attempt"], json!(1)).as_u64().unwrap()
}

fn store() -> Connection {
    Connection::open(crate::paths::keepdeck_home().unwrap().join("usage.sqlite")).unwrap()
}

/// The output tokens the store has booked, and whose ends it says are unread,
/// each with the pane that followed it last.
fn stored() -> (f64, Vec<(String, String)>) {
    let store = store();
    let booked = store.query_row("SELECT TOTAL(json_extract(tokens, '$.output')) FROM bucket", [], |row| row.get(0)).unwrap();
    let owed = "SELECT s.session_id, json_extract(e.place, '$.paneId') FROM unread_end e JOIN session s ON s.id = e.session ORDER BY 1";
    let mut owed = store.prepare(owed).unwrap();
    let owed = owed.query_map([], |row| Ok((row.get(0)?, row.get(1)?))).unwrap();
    (booked, owed.map(Result::unwrap).collect())
}

async fn until_stored(booked: f64, owed: &[(&str, &str)]) {
    let should = (booked, owed.iter().map(|(session, pane)| (session.to_string(), pane.to_string())).collect::<Vec<_>>());
    let began = std::time::Instant::now();
    while stored() != should {
        assert!(began.elapsed() < PATIENCE, "the store has {:?} and not {should:?}", stored());
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// The sessions, the lifecycle and the ledger as the app links them, on
/// stores of their own.
struct App {
    rig: Rig,
    usage: UsageState,
    asks: Arc<Asks>,
    recorded: Recorded,
    dir: tempfile::TempDir,
}

impl App {
    async fn start() -> App {
        let dir = tempfile::tempdir().unwrap();
        let usage = UsageState::start(None);
        let rig = rig_told(|_| usage.on_pane_over()).await;
        let asks = Arc::new(Asks::default());
        let app = App { rig, usage, asks: asks.clone(), recorded: Recorded::in_folder(dir.path()), dir };
        app.ledger().subscribe(asks);
        app.ledger().page_reads();
        app
    }

    fn ledger(&self) -> &Usage {
        self.usage.usage.as_ref().unwrap()
    }

    /// The page asks from when a file is to be read, for `pane`.
    async fn follows(&self, said: &Said, pane: &str) {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Since {
            agent: String,
            session_id: String,
            seen: f64,
            place: Place,
            file: String,
        }
        let Since { agent, session_id, seen, place, file } = serde_json::from_value(said.args.clone()).unwrap();
        let place = Place { pane_id: pane.into(), ..place };
        assert!(self.ledger().since(agent, session_id, seen, place, file).await.is_some());
    }

    /// The tail of `pane` reports the first so many calls.
    fn reports(&self, pane: &str, calls: usize) {
        let calls = &self.recorded.answers[0].args["answer"]["calls"].as_array().unwrap()[..calls];
        let mut place = self.recorded.since[0].args["place"].clone();
        place["paneId"] = json!(pane);
        let report = json!({ "agent": "claude", "named": "s-1", "held": "s-1", "place": place, "at": self.recorded.rows.written, "calls": calls });
        self.ledger().book(serde_json::from_value(report).unwrap());
    }

    /// An agent that writes its last row only once it is asked to stop.
    async fn agent_up(&self) {
        let line = |row: &Value| format!("{row}\n");
        let (first, last) = (self.dir.path().join("first"), self.dir.path().join("last"));
        fs::write(&first, self.recorded.rows.as_it_goes.iter().map(line).collect::<String>()).unwrap();
        fs::write(&last, line(&self.recorded.rows.at_the_end)).unwrap();
        let file = self.recorded.file();
        let script = format!(
            "cat '{first}' > '{file}'; trap \"cat '{last}' >> '{file}'; exit\" TERM; echo READY; while :; do sleep 0.05; done",
            first = first.display(),
            last = last.display(),
            file = file.display(),
        );
        let permit = self.rig.permit(1).await;
        self.rig.open_ready(permit, 1, &script).await;
    }

    /// Closed as its dialog would, and carried out as the page does it: the
    /// pane's plan first, then its row, and its process stopped.
    async fn closes(&self, pane: u64) {
        let close = |consent| Intent::CloseAgent { project: test_project_id(), pane: PaneId(pane), consent };
        let lifecycle = self.rig.lifecycle();
        let offer = preview(&lifecycle.machine().state().borrow().value, &close(Consent::default()));
        let intent = close(Consent { stops: offer.stops, ..Consent::default() });
        let response = lifecycle.request(|ask| Event::Intent { ask, intent }).await;
        assert!(matches!(response, Response::Replied(Answer::Accepted { .. })), "{response:?}");
        owners_until_idle_but(&self.rig.lifecycle, &[]).await;
    }

    /// The agent is up, its first call is booked, and it went on to another
    /// conversation since.
    async fn at_work(&self) {
        self.agent_up().await;
        self.follows(&self.recorded.since[0], "pane-1").await;
        self.reports("pane-1", 1);
        self.follows(&self.recorded.since[1], "pane-1").await;
        until_stored(40.0, &[("s-1", "pane-1"), ("s-2", "pane-1")]).await;
    }

    fn answers(&self, attempt: u64, which: usize) {
        self.ledger().end_read(attempt, end_read(self.recorded.answers[which].args["answer"].clone()));
    }
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn what_an_agent_writes_as_its_pane_is_closed_is_booked() {
    let app = App::start().await;
    app.at_work().await;
    app.closes(1).await;

    let mut ask = app.asks.next().await;
    let attempt = attempt_of(&mut ask);
    assert_eq!(plain(ask), plain(app.recorded.ask.clone()));
    app.recorded.dated();
    let read = crate::session_tail::usage_read_end(serde_json::from_value(app.recorded.read.said.args["tail"].clone()).unwrap()).await.unwrap();
    assert_eq!(plain(serde_json::to_value(read).unwrap()), plain(app.recorded.read.answer.clone()));
    assert_eq!(stored().0, 40.0, "nobody had read it yet");
    app.answers(attempt, 0);
    until_stored(130.0, &[("s-2", "pane-1")]).await;

    let mut ask = app.asks.next().await;
    assert_eq!(ask["session"]["id"], "s-2", "the conversation it had gone on to is over with it");
    app.answers(attempt_of(&mut ask), 1);
    until_stored(130.0, &[]).await;
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_session_opened_again_as_its_pane_is_closed_is_booked_once() {
    let app = App::start().await;
    app.at_work().await;
    app.closes(1).await;
    let attempt = attempt_of(&mut app.asks.next().await);

    // Another pane goes on with it, and its tail reads all that is there.
    app.follows(&app.recorded.since[0], "pane-2").await;
    let permit = app.rig.permit(2).await;
    app.rig.open_ready(permit, 2, "trap 'exit' TERM; echo READY; while :; do sleep 0.05; done").await;
    app.reports("pane-2", 2);
    app.answers(attempt, 0);
    app.answers(attempt_of(&mut app.asks.next().await), 1);
    until_stored(130.0, &[("s-1", "pane-2")]).await;

    app.closes(2).await;
    let mut ask = app.asks.next().await;
    assert_eq!(ask["session"]["id"], "s-1");
    app.answers(attempt_of(&mut ask), 0);
    until_stored(130.0, &[]).await;
}

/// Nothing is done on the way out, and no page answers any more. That the next
/// start reads what is owed is tested where its minute can be passed.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn an_app_that_goes_leaves_the_ends_of_its_agents_to_the_next_start() {
    let App { rig, usage, dir, .. } = {
        let app = App::start().await;
        app.at_work().await;
        app
    };
    let sessions = rig.sessions.clone();
    tokio::task::spawn_blocking(move || sessions.shutdown()).await.unwrap();
    tokio::task::block_in_place(|| usage.settle());
    drop((rig, usage));
    let last = fs::read_to_string(dir.path().join("s-1.jsonl")).unwrap();
    assert!(last.contains("cost-state"), "it had the time to write its last row");

    let again = UsageState::start(None);
    tokio::task::block_in_place(|| again.settle());
    until_stored(40.0, &[("s-1", "pane-1"), ("s-2", "pane-1")]).await;
}

/// The page calls the app by names: one that is wrong, or of a command that
/// is not registered, would leave every end unread and nobody would hear.
#[test]
fn the_app_has_every_command_the_page_reads_an_end_by() {
    test_app::meet(
        |home| crate::tests::mock_app(home, test_app::screens),
        |app, window| {
            let dir = tempfile::tempdir().unwrap();
            let recorded = Recorded::in_folder(dir.path());
            let invoke = |said: &Said| -> Value {
                let (tell, told) = std::sync::mpsc::channel();
                let request = tauri::webview::InvokeRequest {
                    cmd: said.command.clone(),
                    callback: tauri::ipc::CallbackFn(0),
                    error: tauri::ipc::CallbackFn(1),
                    url: "tauri://localhost".parse().unwrap(),
                    body: tauri::ipc::InvokeBody::Json(said.args.clone()),
                    headers: Default::default(),
                    invoke_key: tauri::test::INVOKE_KEY.to_string(),
                };
                let answer = Box::new(move |_, _, response, _, _| {
                    let _ = tell.send(response);
                });
                window.as_ref().clone().on_message(request, answer);
                match told.recv_timeout(PATIENCE).unwrap_or_else(|_| panic!("{} is not answered", said.command)) {
                    tauri::ipc::InvokeResponse::Ok(answer) => plain(answer.deserialize().unwrap()),
                    tauri::ipc::InvokeResponse::Err(why) => panic!("{}: {:?}", said.command, why.0),
                }
            };
            let wait = |stored: (f64, &[(&str, &str)])| tauri::async_runtime::block_on(until_stored(stored.0, stored.1));
            let state = app.state::<UsageState>();
            let asks = Arc::new(Asks::default());
            state.usage.as_ref().unwrap().subscribe(asks.clone());
            let over = state.on_pane_over();
            let next = || {
                let mut ask = tauri::async_runtime::block_on(asks.next());
                (attempt_of(&mut ask), plain(ask))
            };
            let answers = |which: usize, attempt: u64| {
                let mut said = recorded.answers[which].clone();
                said.args["attempt"] = json!(attempt);
                assert_eq!(invoke(&said), Value::Null);
            };

            invoke(&Said { command: "usage_page_reads".into(), args: json!({}) });
            assert_eq!(invoke(&recorded.since[0]), plain(recorded.since[0].args["seen"].clone()));
            invoke(&recorded.since[1]);
            over(PaneId(1), true);
            let (attempt, ask) = next();
            assert_eq!(ask, plain(recorded.ask.clone()));

            let rows = recorded.rows.as_it_goes.iter().chain([&recorded.rows.at_the_end]);
            fs::write(recorded.file(), rows.map(|row| format!("{row}\n")).collect::<String>()).unwrap();
            recorded.dated();
            assert_eq!(invoke(&recorded.read.said), plain(recorded.read.answer.clone()));
            answers(0, attempt);
            wait((130.0, &[("s-2", "pane-1")]));

            answers(1, next().0);
            wait((130.0, &[]));

            invoke(&recorded.since[1]);
            over(PaneId(1), true);
            answers(2, next().0);
            // Heard behind it.
            invoke(&recorded.since[0]);
            wait((130.0, &[("s-1", "pane-1"), ("s-2", "pane-1")]));
        },
    );
}
