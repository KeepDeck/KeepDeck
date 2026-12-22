//! Release 0.38.9's own code and today's on one store: brought forward, back
//! and forward again, and both at once. Nothing is lost or counted twice.

mod support;

use std::path::Path;

use keepdeck_usage::domain::ledger::Event;
use keepdeck_usage::domain::places::teams::{Binding, DeckRead, KnownTeams, ReadJournal};
use keepdeck_usage::infrastructure::doors::Usage;
use keepdeck_usage::infrastructure::ledger::restore::{restore, NotRestored};
use keepdeck_usage::model::{CallTokens, InferredBy, TeamPlace};
use keepdeck_usage_0_38_9 as older;
use rusqlite::Connection;
use support::{call, place, session, App};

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

fn count_sums(path: &Path) -> (i64, i64) {
    let conn = Connection::open(path).unwrap();
    let kept: String = conn.query_row("SELECT value FROM meta WHERE key = 'ledger.count_sum'", [], |r| r.get(0)).unwrap();
    (kept.parse().unwrap(), conn.query_row("SELECT SUM(count) FROM bucket", [], |r| r.get(0)).unwrap())
}

#[tokio::test(start_paused = true)]
async fn a_store_goes_forward_back_and_forward_again() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("usage.sqlite");
    let mut then = older_opens(&path);
    older_books(&mut then, "a", AT, 100.0);
    drop(then);

    let app = App::start(&path).await;
    assert_eq!(shows(&app), (100.0, 1));
    app.reported("s", AT + 2.0, vec![call("a", AT, tokens(100.0)), call("b", AT + 1.0, tokens(10.0))]).await;
    assert_eq!(shows(&app), (110.0, 2));
    drop(app);

    let mut then = older_opens(&path);
    assert_eq!(older_shows(&then), (110.0, 2), "it opens what we wrote and shows the same");
    older_books(&mut then, "c", AT + 2.0, 1.0);
    assert_eq!(older_shows(&then), (111.0, 3));
    drop(then);

    let app = App::start(&path).await;
    assert_eq!(shows(&app), (111.0, 3));
    app.reported("s", AT + 4.0, vec![call("c", AT + 2.0, tokens(1.0)), call("d", AT + 3.0, tokens(1_000.0))]).await;
    assert_eq!(shows(&app), (1_111.0, 4));
    let (kept, booked) = count_sums(&path);
    assert_eq!((kept, booked), (4, 4), "that another build had booked was noticed and settled");
    let copy = dir.path().join("usage.sqlite.v4.bak");
    assert_eq!(older_shows(&older_opens(&copy)), (100.0, 1), "the copy is the store as that build left it");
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
    assert_eq!(older_shows(&older_opens(&restored.aside.unwrap())), (110.0, 2));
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

/// The team of each of the session's buckets, by name; none of one that
/// names none.
fn teams(app: &App) -> Vec<Option<(String, Option<InferredBy>)>> {
    let state = app.state();
    let named = |team: &Option<TeamPlace>| match team {
        Some(TeamPlace::Member { name, inferred, .. }) => Some((name.clone(), *inferred)),
        Some(TeamPlace::None) | None => None,
    };
    state.contents().unwrap().sessions[&session("s")].buckets.values().map(|bucket| named(&bucket.place.team)).collect()
}

const QUARTER: f64 = 900_000.0;

#[tokio::test(start_paused = true)]
async fn a_store_whose_old_usage_got_its_teams_goes_back_and_forward_again() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("usage.sqlite");
    let mut then = older_opens(&path);
    older_books(&mut then, "a", AT, 100.0);
    drop(then);
    let app = App::start(&path).await;
    teams_known(&app);
    is_filled(&app).await;
    let filled = Some(("statistics".to_string(), Some(InferredBy::Journal)));
    assert_eq!((teams(&app), shows(&app)), (vec![filled.clone()], (100.0, 1)));
    app.ends().await;

    let mut then = older_opens(&path);
    assert_eq!(older_shows(&then), (100.0, 1), "it reads a team that says from what it is known");
    older_books(&mut then, "b", AT + QUARTER, 10.0);
    assert_eq!(older_shows(&then), (110.0, 2));
    drop(then);

    let app = App::start(&path).await;
    teams_known(&app);
    app.reported("s", AT + 2.0 * QUARTER, vec![call("c", AT + 2.0 * QUARTER, tokens(1.0))]).await;
    assert_eq!((teams(&app), shows(&app)), (vec![filled, None, None], (111.0, 3)), "done once is done");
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
    let copy = dir.path().join("usage.sqlite.v4.bak");
    assert!(!copy.exists());
    teams_known(&app);
    is_filled(&app).await;
    app.ends().await;
    let place = |path: &Path| -> String { Connection::open(path).unwrap().query_row("SELECT place FROM bucket", [], |r| r.get(0)).unwrap() };
    assert!(place(&path).contains("statistics"));
    assert!(!place(&copy).contains("statistics"), "the store as it was before");
    assert_eq!(older_shows(&older_opens(&copy)), (100.0, 1));
}

#[tokio::test(start_paused = true)]
async fn both_builds_book_at_once() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("usage.sqlite");
    let app = App::start(&path).await;
    app.bound(&session("s"), BOUND).await;
    let mut then = older_opens(&path);
    for turn in 0..5 {
        let at = AT + f64::from(turn) * 10.0;
        app.reported("s", at, vec![call(&format!("ours-{turn}"), at, tokens(10.0))]).await;
        older_books(&mut then, &format!("theirs-{turn}"), at + 1.0, 1.0);
    }
    app.reported("s", AT + 100.0, vec![call("last", AT + 100.0, tokens(1_000.0))]).await;
    assert_eq!((shows(&app), older_shows(&then)), ((1_055.0, 11), (1_055.0, 11)));
}
