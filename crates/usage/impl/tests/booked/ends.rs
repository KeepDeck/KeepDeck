//! What an agent wrote as it went, on a real store: owed over the end of the
//! app, read by the next one, and booked once.

use keepdeck_usage::domain::ledger::ends::EndAnswer;
use keepdeck_usage::domain::ledger::Event;
use keepdeck_usage::UsageCall;
use rusqlite::Connection;
use std::path::Path;
use crate::support::claude_file::output as tokens;
use crate::support::files::Files;
use crate::support::{call, session, total, App, Asked};

/// Ahead of the day a store is made: it counts no total from before that.
const AT: f64 = 4_000_000_000_000.0;
const LATER: f64 = AT + 3_600_000.0;

/// The sessions whose ends the store holds.
fn kept(path: &Path) -> Vec<String> {
    let store = Connection::open(path).unwrap();
    let mut rows = store.prepare("SELECT s.session_id FROM unread_end e JOIN session s ON s.id = e.session ORDER BY 1").unwrap();
    let rows = rows.query_map([], |row| row.get(0)).unwrap();
    rows.map(Result::unwrap).collect()
}

fn whole(calls: Vec<UsageCall>) -> EndAnswer {
    EndAnswer::Read { calls, whole: true }
}

fn whose(asked: Asked) -> String {
    match asked {
        Asked::End { session, .. } => session.id,
        Asked::Files(_) => panic!("nobody asks for proof here"),
    }
}

fn output(app: &App, id: &str) -> f64 {
    app.in_out(id).1
}

/// Nothing is done on the way out: no page answers, and the app ends as soon
/// as it has kept what it was told.
#[tokio::test(start_paused = true)]
async fn an_end_followed_just_before_the_app_goes_is_read_by_the_next_one() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("usage.sqlite");
    let app = App::start(&path).await;
    app.follows(&session("s"), AT).await;
    app.is_settled().await;
    app.send(Event::PaneOver { pane: "pane-1".into(), seen: true, now: AT });
    drop(app);
    assert_eq!(kept(&path), ["s"]);

    let app = App::start(&path).await;
    app.send(Event::PageReads { now: LATER });
    let asked = app.end_read(whole(vec![total(AT + 1.0, AT, tokens(30.0))]), LATER).await;
    assert_eq!(asked, Asked::End { session: session("s"), file: Some("/s.jsonl".into()), from: AT });
    app.is_settled().await;
    assert_eq!(output(&app, "s"), 30.0);
    drop(app);
    assert_eq!(kept(&path), [""; 0]);
}

#[tokio::test(start_paused = true)]
async fn a_store_of_an_older_build_owes_the_end_of_every_session_with_usage_and_owes_it_once() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("usage.sqlite");
    let app = App::start(&path).await;
    for (id, at) in [("b", AT + 1.0), ("a", AT + 2.0), ("c", AT)] {
        app.bound(&session(id), AT - 1.0).await;
        app.reported(id, at, vec![call(id, at, tokens(1.0))]).await;
    }
    app.bound(&session("unused"), AT).await;
    app.ends().await;
    Connection::open(&path).unwrap().execute_batch("DROP TABLE unread_end").unwrap();

    let app = App::start(&path).await;
    app.is_settled().await;
    assert_eq!(kept(&path), ["a", "b", "c"]);
    app.send(Event::PageReads { now: LATER });
    // The app ends after the second of three.
    let mut read = Vec::new();
    for _ in 0..2 {
        read.push(whose(app.end_read(whole(Vec::new()), LATER).await));
    }
    app.is_settled().await;
    drop(app);
    assert_eq!((read, kept(&path)), (vec!["c".to_string(), "b".into()], vec!["a".to_string()]), "the longest unused first");
    let app = App::start(&path).await;
    app.send(Event::PageReads { now: LATER });
    assert_eq!(app.end_read(whole(Vec::new()), LATER).await, Asked::End { session: session("a"), file: None, from: AT - 1.0 });
    app.ends().await;
    assert_eq!(kept(&path), [""; 0]);
    App::start(&path).await.ends().await;
    assert_eq!(kept(&path), [""; 0], "the table is filled when it is made, and never again");
}

/// As a crash between the two leaves it.
#[tokio::test(start_paused = true)]
async fn an_end_that_is_booked_and_still_owed_is_read_again_and_booked_once() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("usage.sqlite");
    let app = App::start(&path).await;
    app.bound(&session("s"), AT - 1.0).await;
    app.reported("s", AT, vec![total(AT, AT - 1.0, tokens(30.0))]).await;
    app.ends().await;
    let app = App::start(&path).await;
    app.send(Event::PageReads { now: LATER });
    app.end_read(whole(vec![total(AT, AT - 1.0, tokens(30.0)), call("last", AT + 1.0, tokens(5.0))]), LATER).await;
    app.is_settled().await;
    let once = output(&app, "s");
    app.ends().await;
    let store = Connection::open(&path).unwrap();
    store.execute("INSERT INTO unread_end (session, place) SELECT session, place FROM bucket LIMIT 1", []).unwrap();
    drop(store);
    let app = App::start(&path).await;
    app.send(Event::PageReads { now: LATER });
    app.end_read(whole(vec![total(AT, AT - 1.0, tokens(30.0)), call("last", AT + 1.0, tokens(5.0))]), LATER).await;
    app.is_settled().await;
    assert_eq!((once, output(&app, "s")), (35.0, 35.0));
    drop(app);
    assert_eq!(kept(&path), [""; 0]);
}

#[tokio::test(start_paused = true)]
async fn an_app_whose_store_is_left_as_it_was_waits_for_no_end_to_be_kept() {
    let files = Files::new();
    files.ours().await.ends().await;
    let app = files.limited().await;
    app.follows(&session("s"), AT).await;
    app.is_settled().await;
    app.ends().await;
    assert_eq!(kept(&files.path()), [""; 0]);
}
