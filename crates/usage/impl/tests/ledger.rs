//! What the ledger counts, from the calls handed to it to the figures read
//! off it, over real files and restarts. The app's own way there and back,
//! from an agent's file to the page, is the host scenarios' to show
//! (`usageKept.host.test.ts`).

mod support;

use keepdeck_usage::model::CallTokens;
use std::path::PathBuf;
use support::{call, session, total, App};

const MINUTE: f64 = 60_000.0;
/// After the store is made, by any clock it is made at.
const BOUND: f64 = 4_000_000_000_000.0;
const AT: f64 = BOUND + MINUTE;

fn store(dir: &tempfile::TempDir) -> PathBuf {
    dir.path().join("usage.sqlite")
}

fn tokens(input: f64, output: f64) -> CallTokens {
    CallTokens { input, output, ..CallTokens::default() }
}

/// The app with one session bound in it.
async fn with_session(path: &std::path::Path) -> App {
    let app = App::start(path).await;
    app.bound(&session("s"), BOUND).await;
    app
}

#[tokio::test(start_paused = true)]
async fn a_file_read_whole_again_counts_only_for_what_it_did_not_hold_before() {
    let dir = tempfile::tempdir().unwrap();
    let app = with_session(&store(&dir)).await;
    let first = call("a", AT, tokens(100.0, 20.0));
    app.reported("s", AT, vec![first.clone()]).await;
    app.reported("s", AT + MINUTE, vec![first, call("b", AT + 1.0, tokens(5.0, 3.0))]).await;
    assert_eq!(app.in_out("s"), (105.0, 23.0, 2));
}

#[tokio::test(start_paused = true)]
async fn a_call_restated_larger_adds_only_what_it_grew_by() {
    let dir = tempfile::tempdir().unwrap();
    let app = with_session(&store(&dir)).await;
    app.reported("s", AT, vec![call("a", AT, tokens(100.0, 20.0))]).await;
    app.reported("s", AT, vec![call("a", AT, tokens(100.0, 65.0))]).await;
    assert_eq!(app.in_out("s"), (100.0, 65.0, 1));
}

/// Nobody hands a closed agent's calls in again: only what was kept can
/// answer here.
#[tokio::test(start_paused = true)]
async fn what_a_closed_agent_spent_is_there_after_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let path = store(&dir);
    let app = with_session(&path).await;
    let a = call("a", AT, CallTokens { reasoning: 8.0, ..tokens(100.0, 20.0) });
    let b = call("b", AT + 1.0, CallTokens { cache_read: 40.0, cache_write_1h: 50.0, output: 2.0, ..CallTokens::default() });
    let all = CallTokens { input: 130.0, cache_read: 40.0, cache_write_1h: 60.0, output: 26.0, reasoning: 8.0, ..CallTokens::default() };
    app.reported("s", AT, vec![a, b]).await;
    app.reported("s", AT + 2.0, vec![total(AT + 2.0, BOUND, all)]).await;
    let before = app.spent("s");
    assert_eq!((before.0.total, before.1), (Some(all.counts().billed()), 2));
    drop(app);
    let next = App::start(&path).await;
    assert_eq!(next.spent("s"), before);
}

#[tokio::test(start_paused = true)]
async fn what_a_running_total_holds_beside_its_calls_counts_once_also_after_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let path = store(&dir);
    let app = with_session(&path).await;
    let whole = |at, input, output| total(at, BOUND, tokens(input, output));
    let (a, first) = (call("a", AT, tokens(100.0, 20.0)), whole(AT + 1.0, 130.0, 24.0));
    app.reported("s", AT, vec![a.clone()]).await;
    app.reported("s", AT + 1.0, vec![first.clone()]).await;
    assert_eq!(app.in_out("s"), (130.0, 24.0, 1));
    drop(app);
    // Its file is read again whole, with one more call and a total that
    // holds it and 6 in that no call shows.
    let next = with_session(&path).await;
    next.reported("s", AT + 3.0, vec![a, first, call("b", AT + 2.0, tokens(10.0, 1.0)), whole(AT + 3.0, 146.0, 25.0)]).await;
    assert_eq!(next.in_out("s"), (146.0, 25.0, 2));
}

#[tokio::test(start_paused = true)]
async fn hour_long_writes_count_once_whether_or_not_a_total_tells_them_apart() {
    let dir = tempfile::tempdir().unwrap();
    let app = with_session(&store(&dir)).await;
    let writes = |five: f64, hour: f64, output: f64| CallTokens { cache_write: five, cache_write_1h: hour, output, ..CallTokens::default() };
    app.reported("s", AT, vec![call("a", AT, writes(10.0, 50.0, 1.0))]).await;
    app.reported("s", AT + 1.0, vec![total(AT + 1.0, BOUND, writes(60.0, 0.0, 1.0))]).await;
    app.reported("s", AT + 2.0, vec![call("b", AT + 2.0, writes(0.0, 5.0, 1.0))]).await;
    // Now it tells them apart, and holds 30 hour-long ones no call shows.
    app.reported("s", AT + 3.0, vec![total(AT + 3.0, BOUND, writes(10.0, 85.0, 2.0))]).await;
    let (spent, calls) = app.spent("s");
    assert_eq!((spent.cache_write, spent.cache_write_1h, spent.output, calls), (Some(10.0), Some(85.0), Some(2.0), 2));
}

#[tokio::test(start_paused = true)]
async fn calls_older_than_the_conversation_are_not_its_own() {
    let dir = tempfile::tempdir().unwrap();
    let app = with_session(&store(&dir)).await;
    let source = |id, before| call(id, BOUND - before, tokens(1_000.0, 0.0));
    app.reported("s", AT, vec![source("old-1", 60.0 * MINUTE), source("old-2", 59.0 * MINUTE), call("new", AT, tokens(5.0, 3.0))]).await;
    assert_eq!(app.in_out("s"), (5.0, 3.0, 1));
}

/// Both calls are made after the binding, and the app ends before either is
/// booked: what the binding wrote at once is all the next start has.
#[tokio::test(start_paused = true)]
async fn calls_made_before_a_sessions_first_booking_are_not_lost_with_the_app() {
    let dir = tempfile::tempdir().unwrap();
    let path = store(&dir);
    drop(with_session(&path).await);
    let next = App::start(&path).await;
    // The pane is bound again, later than the calls.
    next.bound(&session("s"), AT + 10.0 * MINUTE).await;
    next.reported("s", AT + 10.0 * MINUTE, vec![call("a", AT, tokens(1.0, 1.0)), call("b", AT + 1.0, tokens(2.0, 2.0))]).await;
    assert_eq!(next.in_out("s"), (3.0, 3.0, 2));
}
