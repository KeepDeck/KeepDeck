//! Running totals on a real file, through an update and restarts: release
//! 0.38.9's own code, and today's after it. Whatever books when, nothing is
//! counted twice, and what is booked too low is told beside it.

use std::path::Path;
use std::time::Duration;

use keepdeck_usage::domain::ledger::{Event, TroubleCode};
use keepdeck_usage::infrastructure::ledger::restore::{restore, NotRestored};
use crate::support::files::*;
use crate::support::{session, App};

/// 95 days on: what happened today is forgotten by then.
const LATER: f64 = TODAY + 95.0 * DAY;

/// A subagent's file comes first in the batch, and restates its call forty
/// seconds later. The call is remembered at its first line, and the total
/// behind it gets that date: only so is it known for a call's.
#[tokio::test(start_paused = true)]
async fn a_date_moved_by_a_later_line_of_a_message_waits() {
    let files = Files::new();
    let app = files.ours().await;
    let eleven = at(11.0);
    let subagent = [spent("sub", eleven, 20.0), spent("sub", eleven + 40_000.0, 20.0)];
    let root = [spent("before", at(9.5), 100.0), counted(at(10.0), 100.0), spent("after", at(10.5), 10.0)];
    app.reported("s", eleven + MINUTE, [subagent.as_slice(), &root].concat()).await;
    assert_eq!(files.booked("s"), 130.0);
    app.ends().await;
    // As a repair does it.
    files.sql().execute("UPDATE account SET level = NULL, unexplained = NULL, before_base = NULL", []).unwrap();
    let app = files.ours().await;
    app.reported("s", at(12.0), vec![counted(at(12.0), 130.0)]).await;
    assert_eq!(files.booked("s"), 130.0, "it holds the three calls");
    app.reported("s", at(13.0), vec![counted(at(13.0), 137.0)]).await;
    assert_eq!(files.booked("s"), 137.0);
}

/// How many writes the store took.
fn writes(files: &Files) -> i64 {
    files.meta("ledger.revision").map_or(0, |revision| revision.parse().unwrap())
}

/// A user's first start of this build: 0.38.9 booked totals, and counted a
/// call of 30 twice that came later than the total that held it. That stays;
/// nothing is added to it.
#[tokio::test(start_paused = true)]
async fn what_the_old_build_counted_twice_stays_and_nothing_is_added_to_it() {
    let files = Files::new();
    files.older(NINE - DAY, Vec::new());
    files.older(at(10.0), vec![("s", vec![spent("a", at(9.5), 60.0)]), ("s", vec![counted(at(10.0), 100.0)]), ("s", vec![spent("theirs", at(9.75), 30.0)])]);
    assert_eq!(files.booked("s"), 130.0);
    let twice = 30.0;
    let app = files.ours().await;
    // Its file is read again first: only that names the total's model, which
    // the old build did not keep.
    app.reported("s", at(10.1), vec![counted(at(10.0), 100.0)]).await;
    app.reported("s", at(10.1), vec![spent("late", at(9.8), 10.0)]).await;
    assert_eq!(files.booked("s"), 100.0 + twice, "the total held it");
    app.reported("s", at(11.0), vec![counted(at(11.0), 120.0)]).await;
    assert_eq!(files.booked("s"), 120.0 + twice);
}

/// The most ordinary first start: a call was made after the last total, and
/// the next total is the first thing read here. That total alone names the
/// model of the one remembered.
#[tokio::test(start_paused = true)]
async fn the_first_total_after_the_old_build_holds_the_calls_it_booked_since() {
    let files = Files::new();
    files.older(NINE - DAY, Vec::new());
    let batches = [spent("a", at(9.5), 60.0), counted(at(10.0), 100.0), spent("b", at(10.05), 5.0)].map(|call| ("s", vec![call]));
    files.older(at(10.1), batches.to_vec());
    assert_eq!(files.booked("s"), 105.0);
    let app = files.ours().await;
    app.reported("s", at(11.0), vec![counted(at(11.0), 110.0)]).await;
    assert_eq!(files.booked("s"), 110.0);
}

/// A limit of the rule: a total lacks a call made before it, and it is the
/// remembered one when amounts are worked out anew. The next total holds the
/// call, which is then booked again, once, and nothing beside it.
#[tokio::test(start_paused = true)]
async fn a_total_of_the_old_build_that_lacks_a_call_books_too_high_by_that_call() {
    let files = Files::new();
    files.older(NINE - DAY, Vec::new());
    files.older(at(10.0), vec![("s", vec![spent("a", at(9.5), 100.0), spent("b", at(9.8), 50.0), counted(at(10.0), 100.0)])]);
    assert_eq!(files.booked("s"), 150.0);
    let app = files.ours().await;
    app.reported("s", at(11.0), vec![counted(at(11.0), 150.0)]).await;
    assert_eq!(files.booked("s"), 150.0 + 50.0);
    app.reported("s", at(12.0), vec![counted(at(12.0), 160.0)]).await;
    assert_eq!(files.booked("s"), 160.0 + 50.0);
}

/// The figures of ten o'clock cannot be read, and what the total booked there
/// is asked for: they are set aside, and the batch goes on.
#[tokio::test(start_paused = true)]
async fn a_damaged_bucket_holds_up_nothing_once_it_is_set_aside() {
    let files = Files::new();
    files.older(NINE - DAY, Vec::new());
    files.older(at(10.0), vec![("s", vec![counted(at(10.0), 100.0)])]);
    files.sql().execute("UPDATE bucket SET tokens = 'torn'", []).unwrap();
    let app = files.ours().await;
    app.reported("s", at(11.0), vec![counted(at(11.0), 130.0)]).await;
    assert_eq!((files.booked("s"), app.state().status().held_back), (30.0, 1));
}

/// The old build deleted what it knew of a call and a total for their age;
/// the total is read again, and the app is killed once it was.
#[tokio::test(start_paused = true)]
async fn an_old_total_read_half_way_books_nothing_twice() {
    let files = Files::new();
    files.older(NINE - DAY, Vec::new());
    files.older(at(11.0), vec![("s", vec![counted(at(10.0), 100.0)]), ("s", vec![spent("a", at(11.0), 50.0)])]);
    assert_eq!(files.booked("s"), 150.0);
    files.older(LATER, Vec::new());
    let app = files.ours().await;
    app.reported("s", LATER + 1.0, vec![counted(at(10.0), 100.0)]).await;
    app.ends().await;
    let app = files.ours().await;
    let whole = vec![counted(at(10.0), 100.0), spent("a", at(11.0), 50.0), counted(LATER + HOUR, 160.0)];
    app.reported("s", LATER + HOUR, whole).await;
    assert_eq!(files.booked("s"), 150.0, "10 too low; the 50 were booked");
}

/// A row nobody can name is not passed over: its old totals would be booked
/// again. The copy made before the store was changed brings all back.
#[tokio::test(start_paused = true)]
async fn a_total_whose_key_is_damaged_stops_the_load_and_the_copy_brings_all_back() {
    let files = Files::new();
    files.older(NINE - DAY, Vec::new());
    files.older(at(10.0), vec![("s", vec![spent("a", at(9.5), 60.0), counted(at(10.0), 100.0)])]);
    let sound = files.rows();
    files.ours().await.ends().await;
    files.sql().execute("UPDATE tally SET key = substr(key, 1, 15)", []).unwrap();
    let damaged = (files.rows(), writes(&files));
    let app = App::begins(&files.path());
    app.send(Event::Bound { session: session("s"), at: NINE });
    app.until(|state| state.status().trouble.is_some_and(|trouble| trouble.code == TroubleCode::Refused)).await;
    assert!(app.state().contents().is_none());
    assert_eq!((files.rows(), writes(&files)), damaged);
    drop(app);
    // It lets go of the store a moment after it is told to stop.
    while let Err(why) = restore(files.0.path(), Path::new("usage.sqlite.v4.bak")).outcome {
        assert_eq!(why, NotRestored::InUse);
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let app = files.ours().await;
    assert_eq!(files.rows(), sound);
    app.reported("s", at(11.0), vec![counted(at(11.0), 110.0)]).await;
    assert_eq!(files.booked("s"), 110.0);
}
