//! Running totals on a real file, through releases and restarts: release
//! 0.38.9's own code, today's, and today's where no good copy of the store
//! can be made. Whatever books when, nothing is counted twice, and what is
//! booked too low is told beside it.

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
    files.older(eleven + 2.0 * MINUTE, vec![("t", vec![spent("t", eleven, 1.0)])]);
    let app = files.ours().await;
    app.reported("s", at(12.0), vec![counted(at(12.0), 130.0)]).await;
    assert_eq!(files.booked("s"), 130.0, "it holds the three calls");
    app.reported("s", at(13.0), vec![counted(at(13.0), 137.0)]).await;
    assert_eq!(files.booked("s"), 137.0);
}

/// The second batch would book 40 if the amounts were worked out anew: the
/// total has the date of a call by then.
#[tokio::test(start_paused = true)]
async fn limited_books_the_same_figures() {
    let batches = [
        vec![spent("a", at(10.5), 10.0), counted(at(10.0), 100.0)],
        vec![spent("late", at(9.5), 40.0)],
        vec![spent("later still", at(9.6), 70.0)],
        vec![counted(at(11.0), 145.0), spent("b", at(11.5), 5.0)],
        vec![spent("b", at(11.5), 9.0), counted(at(12.0), 160.0)],
    ];
    let (good, left_as_it_was) = (Files::new(), Files::new());
    let mut booked = Vec::new();
    for (files, limited) in [(&good, false), (&left_as_it_was, true)] {
        files.older(NINE - DAY, Vec::new());
        let app = if limited { files.limited().await } else { files.ours().await };
        for (n, batch) in batches.iter().enumerate() {
            app.reported("s", at(12.0) + n as f64, batch.clone()).await;
            booked.push(files.booked("s"));
        }
    }
    assert_eq!(booked[..5], [110.0, 110.0, 120.0, 150.0, 160.0]);
    assert_eq!(booked[5..], booked[..5]);
    assert_eq!(good.rows(), left_as_it_was.rows());
}

/// The late call books nothing and one of its own is booked beside it: what
/// the store says of the account is no longer true, and the sum does not
/// tell.
#[tokio::test(start_paused = true)]
async fn limited_then_good_makes_the_amounts_again() {
    let files = Files::new();
    let app = files.ours().await;
    app.reported("s", at(10.0), vec![counted(at(10.0), 100.0)]).await;
    app.ends().await;
    let app = files.limited().await;
    app.reported("s", at(10.5), vec![spent("late", at(9.5), 60.0), spent("new", at(10.2), 5.0)]).await;
    assert_eq!((files.booked("s"), files.count_sum()), (105.0, None));
    app.ends().await;
    let app = files.ours().await;
    app.reported("s", at(11.0), vec![spent("later still", at(9.6), 60.0)]).await;
    assert_eq!(files.booked("s"), 125.0, "40 of the 60 were booked with the total");
    app.reported("s", at(12.0), vec![counted(at(12.0), 130.0)]).await;
    assert_eq!(files.booked("s"), 130.0);
}

#[tokio::test(start_paused = true)]
async fn a_limited_run_that_only_changes_an_account_is_noticed() {
    let files = Files::new();
    let app = files.ours().await;
    app.reported("s", at(10.0), vec![counted(at(10.0), 100.0)]).await;
    app.ends().await;
    let app = files.limited().await;
    app.reported("s", at(10.5), vec![spent("late", at(9.5), 60.0)]).await;
    assert_eq!((files.booked("s"), files.count_sum()), (100.0, None));
    app.ends().await;
    let app = files.ours().await;
    app.reported("s", at(11.0), vec![spent("later still", at(9.6), 60.0)]).await;
    assert_eq!(files.booked("s"), 120.0);
}

/// A total of 100 and a call of 50 after it, 95 days ago.
async fn long_ago(files: &Files) {
    let app = files.ours().await;
    app.reported("s", at(10.0), vec![counted(at(10.0), 100.0)]).await;
    app.reported("s", at(11.0), vec![spent("a", at(11.0), 50.0)]).await;
    assert_eq!(files.booked("s"), 150.0);
    app.ends().await;
}

/// The old build only starts: it deletes, and the sum still agrees.
#[tokio::test(start_paused = true)]
async fn a_limited_run_reads_an_old_file_half_way() {
    let files = Files::new();
    long_ago(&files).await;
    files.older(LATER, Vec::new());
    let app = files.limited().await;
    app.reported("s", LATER + 1.0, vec![counted(at(10.0), 100.0)]).await;
    app.bound(&session("t"), LATER).await;
    app.reported("t", LATER + 2.0, vec![spent("t", LATER + 2.0, 1.0)]).await;
    app.ends().await;
    let app = files.ours().await;
    app.reported("s", LATER + HOUR, vec![counted(LATER + HOUR, 160.0)]).await;
    assert_eq!(files.booked("s"), 150.0, "10 too low; 50 of the 60 were booked");
}

#[tokio::test(start_paused = true)]
async fn an_older_build_books_during_a_limited_run() {
    let files = Files::new();
    files.older(NINE - DAY, Vec::new());
    let app = files.limited().await;
    app.reported("s", at(10.0), vec![counted(at(10.0), 100.0)]).await;
    files.older(at(11.0), vec![("s", vec![counted(at(11.0), 130.0)])]);
    assert_eq!(files.booked("s"), 130.0);
    app.reported("s", at(12.0), vec![counted(at(12.0), 135.0)]).await;
    assert_eq!(files.booked("s"), 135.0);
}

/// How many writes the store took.
fn writes(files: &Files) -> i64 {
    files.meta("ledger.revision").unwrap().parse().unwrap()
}

fn amounts_kept(files: &Files) -> i64 {
    files.sql().query_row("SELECT COUNT(level) FROM account", [], |row| row.get(0)).unwrap()
}

#[tokio::test(start_paused = true)]
async fn a_limited_run_writes_no_recount() {
    let files = Files::new();
    let app = files.ours().await;
    app.reported("s", at(10.0), vec![counted(at(10.0), 100.0)]).await;
    app.ends().await;
    files.older(at(10.1), vec![("t", vec![spent("t", at(10.1), 1.0)])]);
    let before = writes(&files);
    assert_eq!((files.count_sum().as_deref(), amounts_kept(&files)), (Some("1"), 1));
    files.limited().await.ends().await;
    assert_eq!((files.count_sum().as_deref(), amounts_kept(&files), writes(&files)), (Some("1"), 1, before));
    let app = files.limited().await;
    app.reported("s", at(10.5), vec![spent("a", at(10.5), 5.0)]).await;
    app.ends().await;
    assert_eq!((files.count_sum(), amounts_kept(&files)), (None, 1));
    let before = writes(&files);
    files.ours().await.ends().await;
    let after = writes(&files);
    assert!(after > before && files.count_sum().as_deref() == Some("3") && amounts_kept(&files) == 0, "a recount");
    files.ours().await.ends().await;
    assert_eq!(writes(&files), after, "and no second");
}

#[tokio::test(start_paused = true)]
async fn limited_counts_what_is_set_aside() {
    let files = Files::new();
    files.ours().await.ends().await;
    files.sql().execute("INSERT INTO set_aside (at, reason, raw) VALUES (1, 'batch', '{}')", []).unwrap();
    let app = files.limited_without("account").await;
    assert_eq!(app.state().status().held_back, 1);
}

/// A user's first start of this build: 0.38.9 booked totals, and counted a
/// call of 30 twice that came later than the total that held it. That stays;
/// nothing is added to it.
#[tokio::test(start_paused = true)]
async fn back_and_forward_with_the_old_build() {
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
    // Back: its file is read again there, a newer call at its end.
    app.ends().await;
    files.older(at(11.5), vec![("s", vec![counted(at(10.0), 100.0), counted(at(11.0), 120.0), spent("b", at(11.5), 7.0)])]);
    let booked = files.booked("s");
    let app = files.ours().await;
    app.reported("s", at(12.0), vec![counted(at(12.0), 130.0)]).await;
    assert_eq!(files.booked("s") - booked, 3.0, "it holds the 7");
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

/// The older build leaves the account as it was, and it still looks right:
/// its level is not below the total.
#[tokio::test(start_paused = true)]
async fn what_the_old_build_booked_meanwhile_is_in_the_amounts() {
    let files = Files::new();
    let app = files.ours().await;
    app.reported("s", at(10.0), vec![counted(at(10.0), 100.0)]).await;
    app.ends().await;
    files.older(at(10.5), vec![("s", vec![spent("a", at(10.5), 50.0)])]);
    let app = files.ours().await;
    app.reported("s", at(11.0), vec![counted(at(11.0), 150.0)]).await;
    assert_eq!(files.booked("s"), 150.0, "it holds the call that build booked");
    app.ends().await;
    files.older(at(12.0), vec![("s", vec![counted(at(12.0), 170.0)])]);
    let app = files.ours().await;
    app.reported("s", at(12.5), vec![spent("late", at(9.5), 25.0)]).await;
    assert_eq!(files.booked("s"), 170.0, "a total held it");
    app.reported("s", at(13.0), vec![counted(at(13.0), 175.0)]).await;
    assert_eq!(files.booked("s"), 175.0);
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

/// The figures of ten o'clock cannot be read, and what the total booked
/// there is asked for. A good start sets them aside; one that can set nothing
/// aside leaves them where they are.
#[tokio::test(start_paused = true)]
async fn a_damaged_bucket_is_waited_for_only_while_it_is_there() {
    for (limited, booked) in [(false, 30.0), (true, 0.0)] {
        let files = Files::new();
        let app = files.ours().await;
        app.reported("s", at(10.0), vec![counted(at(10.0), 100.0)]).await;
        app.ends().await;
        files.sql().execute_batch("UPDATE bucket SET tokens = 'torn'; DELETE FROM meta WHERE key = 'ledger.count_sum'").unwrap();
        let app = if limited { files.limited().await } else { files.ours().await };
        app.reported("s", at(11.0), vec![counted(at(11.0), 130.0)]).await;
        assert_eq!((files.booked("s"), app.state().status().held_back), (booked, u64::from(!limited)), "limited: {limited}");
    }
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

/// Once the older build books only elsewhere, once here too.
#[tokio::test(start_paused = true)]
async fn an_old_total_read_half_way_then_the_old_build_ran() {
    for here in [None, Some(spent("theirs", LATER + 2.0, 7.0))] {
        let files = Files::new();
        long_ago(&files).await;
        files.older(LATER, Vec::new());
        // It is killed once it read the total.
        let app = files.ours().await;
        app.reported("s", LATER + 1.0, vec![counted(at(10.0), 100.0)]).await;
        app.ends().await;
        let theirs = here.as_ref().map_or(0.0, |call| call.tokens.output);
        let elsewhere = ("t", vec![spent("t", LATER + 2.0, 1.0)]);
        files.older(LATER + 2.0, [Some(elsewhere), here.map(|call| ("s", vec![call]))].into_iter().flatten().collect());
        assert_eq!(files.booked("s"), 150.0 + theirs);
        let app = files.ours().await;
        let whole = vec![counted(at(10.0), 100.0), spent("a", at(11.0), 50.0), counted(LATER + HOUR, 160.0 + theirs)];
        app.reported("s", LATER + HOUR, whole).await;
        assert_eq!(files.booked("s"), 150.0 + theirs, "10 too low; the 50 were booked");
    }
}
