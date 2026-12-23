//! A store release 0.38.9's own code made, brought to today's schema: nothing
//! is lost or counted twice, and one copy from before it is there to go back
//! to.

use std::path::Path;

use keepdeck_usage::domain::booking::Batch;
use keepdeck_usage::domain::ledger::Event;
use keepdeck_usage::domain::places::teams::{Binding, DeckRead, KnownTeams, ReadJournal};
use keepdeck_usage::infrastructure::doors::Usage;
use keepdeck_usage::infrastructure::ledger::restore::{restore, NotRestored};
use keepdeck_usage::model::CallTokens;
use keepdeck_usage_0_38_9 as older;
use rusqlite::Connection;
use crate::support::{call, place, session, App};

const BOUND: f64 = 4_000_000_000_000.0;
const AT: f64 = BOUND + 60_000.0;

fn tokens(output: f64) -> CallTokens {
    CallTokens { output, ..CallTokens::default() }
}

/// 0.38.9 books one call.
fn older_books(store: &mut older::UsageStore, id: &str, at: f64, output: f64) {
    older_books_since(store, BOUND, id, at, output);
}

/// The same, the session first seen at `first_seen`.
fn older_books_since(store: &mut older::UsageStore, first_seen: f64, id: &str, at: f64, output: f64) {
    let batch = older::CallBatch {
        agent: "claude".into(),
        session_id: "s".into(),
        first_seen,
        place: older::Place {
            workspace_id: "ws".into(),
            workspace_name: "Workspace".into(),
            workspace_cwd: "/w".into(),
            pane_id: "pane-1".into(),
            pane_name: "claude".into(),
            worktree: None,
            team: None,
        },
        calls: vec![older::UsageCall {
            id: id.into(),
            at,
            provider: "anthropic".into(),
            model: "claude-opus-5-5".into(),
            mode: None,
            tokens: older::model::CallTokens { output, ..older::model::CallTokens::default() },
            tally: None,
        }],
    };
    assert_eq!(store.book(&batch, at).unwrap().len(), 1);
}

fn older_opens(path: &Path) -> older::UsageStore {
    older::UsageStore::open(path, BOUND).unwrap()
}

/// What 0.38.9 shows: output tokens and calls.
fn older_shows(store: &older::UsageStore) -> (f64, u32) {
    let rows = store.ledger(AT).unwrap().rows;
    (rows.iter().filter_map(|row| row.tokens.output).sum(), rows.iter().map(|row| row.calls).sum())
}

fn shows(app: &App) -> (f64, u32) {
    let (_, output, calls) = app.in_out("s");
    (output, calls as u32)
}

/// Output tokens booked in the store at `path`, whoever made it.
fn holds(path: &Path) -> f64 {
    Connection::open(path).unwrap().query_row("SELECT SUM(json_extract(tokens, '$.output')) FROM bucket", [], |r| r.get(0)).unwrap()
}

fn backups(dir: &Path) -> Vec<String> {
    let mut names: Vec<_> = std::fs::read_dir(dir).unwrap().map(|file| file.unwrap().file_name().into_string().unwrap()).filter(|name| name.ends_with(".bak")).collect();
    names.sort();
    names
}

#[tokio::test(start_paused = true)]
async fn a_store_of_the_older_build_goes_on_and_a_copy_of_it_is_kept() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("usage.sqlite");
    let mut then = older_opens(&path);
    older_books(&mut then, "a", AT, 100.0);
    drop(then);
    let app = App::start(&path).await;
    assert_eq!(shows(&app), (100.0, 1));
    app.reported("s", AT + 2.0, vec![call("a", AT, tokens(100.0)), call("b", AT + 1.0, tokens(10.0))]).await;
    assert_eq!(shows(&app), (110.0, 2));
    app.ends().await;
    assert_eq!(shows(&App::start(&path).await), (110.0, 2));
    assert_eq!(older_shows(&older_opens(&dir.path().join("usage.sqlite.v4.bak"))), (100.0, 1), "the copy is the store as that build left it");
}

/// One is as large as the store.
#[tokio::test]
async fn of_the_copies_from_before_a_change_only_the_last_one_is_left() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("usage.sqlite");
    older_books(&mut older_opens(&path), "a", AT, 100.0);
    for name in ["usage.sqlite.v2.bak", "usage.sqlite.v3.bak", "usage.sqlite.before-repair.bak"] {
        std::fs::write(dir.path().join(name), "of before").unwrap();
    }
    let app = App::start(&path).await;
    // It is done beside everything else: nothing waits for it.
    let left = async {
        while backups(dir.path()).len() > 2 {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    };
    tokio::time::timeout(std::time::Duration::from_secs(60), left).await.expect("they go");
    assert_eq!(backups(dir.path()), ["usage.sqlite.before-repair.bak", "usage.sqlite.v4.bak"]);
    drop(app);
}

/// The disk has no room for the copy, say: the folders stand where it is
/// built.
#[tokio::test(start_paused = true)]
async fn a_store_that_cannot_be_copied_is_left_as_it_is_and_tried_again_while_the_app_runs() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("usage.sqlite");
    older_books(&mut older_opens(&path), "a", AT, 100.0);
    let in_the_way: Vec<_> = (1..=9).map(|n| dir.path().join(if n == 1 { "usage.sqlite.v4.bak.tmp".into() } else { format!("usage.sqlite.v4.{n}.bak.tmp") })).collect();
    in_the_way.iter().for_each(|folder| std::fs::create_dir(folder).unwrap());
    let before = std::fs::read(&path).unwrap();
    let app = App::begins(&path);
    app.until(|state| state.status().trouble.is_some()).await;
    app.send(Event::Arrived(Box::new(Batch { agent: "claude".into(), session: "s".into(), place: place("pane-1"), captured_at: AT + 2.0, calls: vec![call("b", AT + 1.0, tokens(10.0))] })));
    tokio::time::sleep(std::time::Duration::from_secs(3_600)).await;
    assert_eq!((app.state().status().waiting, app.state().contents().is_none()), (1, true));
    assert!(std::fs::read(&path).unwrap() == before, "not a byte of it is changed");
    in_the_way.iter().for_each(|folder| std::fs::remove_dir(folder).unwrap());
    app.until(|state| state.contents().is_some() && state.status().waiting == 0).await;
    assert_eq!((shows(&app), app.state().status().trouble), ((110.0, 2), None));
}

/// The door asks the real clock.
#[tokio::test]
async fn a_call_the_older_build_booked_ahead_of_the_clock_does_not_say_how_far_a_file_was_read() {
    let dir = tempfile::tempdir().unwrap();
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as f64;
    let (hour, first_seen) = (3_600_000.0, now - 7_200_000.0);
    let mut then = older::UsageStore::open(&dir.path().join("usage.sqlite"), first_seen).unwrap();
    older_books_since(&mut then, first_seen, "read", now - hour, 1.0);
    older_books_since(&mut then, first_seen, "ahead", now + 24.0 * hour, 10.0);
    drop(then);
    let usage = Usage::start_in(dir.path(), None);
    assert_eq!(usage.since("claude".into(), "s".into(), now, place("pane-1"), "/s.jsonl".into()).await, Some(first_seen));
}

#[tokio::test(start_paused = true)]
async fn what_a_restore_puts_back_is_the_older_builds_own_store() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("usage.sqlite");
    let mut then = older_opens(&path);
    older_books(&mut then, "a", AT, 100.0);
    drop(then);
    let app = App::start(&path).await;
    app.reported("s", AT + 2.0, vec![call("b", AT + 1.0, tokens(10.0))]).await;
    drop(app);
    // It lets go of the store a moment after it is told to stop.
    let backup = Path::new("usage.sqlite.v4.bak");
    let restored = loop {
        match restore(dir.path(), backup).outcome {
            Err(NotRestored::InUse) => tokio::time::sleep(std::time::Duration::from_millis(10)).await,
            done => break done.unwrap(),
        }
    };
    assert_eq!(restored.since, Some(1));
    assert_eq!(keepdeck_sqlite::compare(&dir.path().join(backup), &path), Ok(None));
    assert_eq!(older_shows(&older_opens(&path)), (100.0, 1));
    assert_eq!(holds(&restored.aside.unwrap()), 110.0);
}

/// The journal bound the session to a team.
fn teams_known(app: &App) {
    let binding = Binding { agent: "claude".into(), session: "s".into(), workspace_id: "ws".into(), branch: None, at: Some(BOUND), team: Some("statistics".into()) };
    let journal = Some(ReadJournal { bindings: vec![binding], foreign: false });
    app.send(Event::TeamsKnown(Box::new(KnownTeams { deck: DeckRead::Loaded, workspaces: Default::default(), journal })));
}

async fn is_filled(app: &App) {
    app.until(|state| state.contents().is_some_and(|contents| contents.teams_filled)).await;
}

/// A store that never was an older build's has no copy, and one may have been
/// deleted.
#[tokio::test(start_paused = true)]
async fn a_copy_is_there_before_old_usage_gets_its_teams() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("usage.sqlite");
    let app = App::start(&path).await;
    app.bound(&session("s"), BOUND).await;
    app.reported("s", AT, vec![call("a", AT, tokens(100.0))]).await;
    let copy = dir.path().join("usage.sqlite.v5.bak");
    assert!(!copy.exists());
    teams_known(&app);
    is_filled(&app).await;
    app.ends().await;
    let place = |path: &Path| -> String { Connection::open(path).unwrap().query_row("SELECT place FROM bucket", [], |r| r.get(0)).unwrap() };
    assert!(place(&path).contains("statistics"));
    assert!(!place(&copy).contains("statistics"), "the store as it was before");
    assert_eq!(holds(&copy), 100.0);
}
