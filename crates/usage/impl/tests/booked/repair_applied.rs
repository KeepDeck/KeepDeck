//! What release 0.38.9 counted twice, taken out of the figures and put back,
//! on stores its own code made: everything the user can decide, up to the
//! file on the disk.

use std::collections::BTreeMap;

use keepdeck_usage::domain::bucket::{Bucket, Slot};
use keepdeck_usage::domain::ledger::repairs::{Answer, Job};
use keepdeck_usage::domain::ledger::{Event, Session};
use keepdeck_usage::domain::repair::decided::{Decision, Offer, Outcome, Pick};
use keepdeck_usage::domain::repair::Why;
use keepdeck_usage::infrastructure::ledger::restore::restore;
use crate::support::claude_file::*;
use crate::support::files::*;
use crate::support::{session, App};

/// The session looked through by this file: the minute each line's quarter
/// hour begins, and its output.
async fn offered(app: &App, told: &[Line]) -> Vec<(i64, f64)> {
    app.files_read(vec![file(told)], EVENING).await;
    let listed = app.state().repairs().unwrap();
    listed.offered.iter().map(|row| ((row.quarter - quarter(0)) * 15, row.tokens.output.unwrap())).collect()
}

fn offers(app: &App) -> Vec<Offer> {
    let offered = app.state().repairs().unwrap().offered.into_iter();
    offered.map(|row| Offer { session: row.session, model: row.model, quarter: row.quarter, tokens: row.tokens }).collect()
}

async fn decided(app: &App, job: Job) -> Outcome {
    match app.asked(job, EVENING).await {
        Answer::Decided(outcome) => {
            assert_eq!(outcome.not_done, []);
            outcome
        }
        other => panic!("{other:?}"),
    }
}

/// All that is offered leaves the figures. The name of the copy made first.
async fn apply(app: &App, told: &[Line]) -> String {
    let job = Job::Apply { picks: offers(app).into_iter().map(Pick::Offered).collect(), files: BTreeMap::from([(session("s"), vec![file(told)])]) };
    decided(app, job).await.copy.expect("a copy is made first")
}

/// Today's build, and whose files it asks for.
async fn asked(files: &Files) -> (App, Option<Session>) {
    let app = files.ours().await;
    let suspect = app.page_reads(EVENING).await;
    (app, suspect)
}

async fn suspected(files: &Files) -> App {
    let (app, suspect) = asked(files).await;
    assert_eq!(suspect, Some(session("s")));
    app
}

fn buckets(app: &App) -> BTreeMap<Slot, Bucket> {
    app.state().contents().unwrap().sessions[&session("s")].buckets.clone()
}

/// Both lines are of one quarter hour, and the second shows only once the
/// first was taken out.
#[tokio::test(start_paused = true)]
async fn two_lines_of_a_quarter_hour_are_applied_and_put_back_each_by_itself() {
    let (files, told) = two_side_by_side();
    let app = suspected(&files).await;
    let mut copies = Vec::new();
    for (line, left) in [(20.0, 230.0), (30.0, 200.0)] {
        assert_eq!(offered(&app, &told).await, [(60, line)]);
        copies.push(apply(&app, &told).await);
        assert_eq!(files.booked("s"), left);
    }
    assert_eq!(copies, ["usage.sqlite.before-repair.bak", "usage.sqlite.before-repair.2.bak"]);
    assert_eq!(offered(&app, &told).await, []);
    assert_eq!(decided(&app, Job::Undo(vec![1])).await.done, [1]);
    assert_eq!(files.booked("s"), 220.0);
    let decisions: Vec<_> = app.state().repairs().unwrap().decided.iter().map(|row| (row.id, row.decision)).collect();
    assert_eq!(decisions, [(2, Decision::Applied), (1, Decision::Undone)]);
    assert_eq!(offered(&app, &told).await, []);
}

/// THE CASE THAT IS NOT SEEN. Two processes at the same time: one made the
/// call of 30, the other that of 20 and the total, which holds only its own.
/// The first one went on after its total, or its start is in no row: the file
/// is the same. 20 were counted twice and 50 are offered, and taken out. What
/// makes it good again is Undo, and the copy. Should this ever change, whoever
/// changed it is to know that they did.
fn too_much_is_offered() -> (Files, Vec<Line>) {
    let files = booked(vec![first_total(), vec![call("b", 50.0, 30.0), call("c", 60.0, 20.0), total(20.0, 100.0)], vec![total(70.0, 160.0)]]);
    let mut told = usual();
    told.splice(5.., [Said(50.0), Said(60.0), Dated(70.0), Total(160.0, 60.0), Dated(71.0)]);
    (files, told)
}

#[tokio::test(start_paused = true)]
async fn undo_brings_everything_back_without_the_file_and_the_calls() {
    let (files, told) = too_much_is_offered();
    let app = suspected(&files).await;
    assert_eq!(offered(&app, &told).await, [(60, 50.0)]);
    let before = buckets(&app);
    apply(&app, &told).await;
    assert_eq!(files.booked("s"), 160.0);
    app.ends().await;
    files.sql().execute("DELETE FROM call", []).unwrap();

    let app = files.ours().await;
    assert_eq!(decided(&app, Job::Undo(vec![1])).await.done, [1]);
    assert_eq!((buckets(&app), files.booked("s")), (before, 210.0));
    app.ends().await;
    let (_, suspect) = asked(&files).await;
    assert_eq!(suspect, None, "it is not offered as if it were new");
}

#[tokio::test(start_paused = true)]
async fn the_copy_holds_every_row_as_it_was_before_the_change() {
    let (files, told) = too_much_is_offered();
    let app = suspected(&files).await;
    // Booked a moment ago, and still in the log alone.
    app.reported("s", EVENING, vec![call("new", 90.0, 3.0)]).await;
    offered(&app, &told).await;
    let before = files.rows();
    let copy = apply(&app, &told).await;
    assert_ne!(files.rows(), before);
    let restored = Files::new();
    restore(restored.0.path(), &files.0.path().join(copy)).outcome.unwrap();
    assert_eq!(restored.rows(), before);
}

#[tokio::test(start_paused = true)]
async fn what_comes_after_is_booked_as_if_nothing_had_been_counted_twice() {
    let files = booked(usual_batches());
    let app = suspected(&files).await;
    offered(&app, &usual()).await;
    apply(&app, &usual()).await;
    let mut calls = Vec::new();
    for (more, spent, why) in [
        (vec![], 170.0, "what was spent"),
        (usual_batches().concat(), 170.0, "the whole file is read again"),
        (vec![total(80.0, 180.0)], 180.0, "a total books what it grew by"),
        (vec![call("late", 50.0, 15.0)], 180.0, "a late call is in the totals"),
        (vec![call("next", 90.0, 5.0)], 185.0, "a new one is not"),
    ] {
        calls.extend(more.clone());
        app.reported("s", EVENING, more).await;
        assert_eq!(files.booked("s"), spent, "{why}");
    }
    app.ends().await;
    let app = files.ours().await;
    app.reported("s", EVENING, calls).await;
    assert_eq!(files.booked("s"), 185.0, "nor does a new start book any of it again");
}

/// 30 of the 50 may be those of a lost process, which no total holds.
#[tokio::test(start_paused = true)]
async fn what_was_left_out_of_a_line_is_not_offered_afterwards() {
    let (files, told) = a_lost_process();
    let app = suspected(&files).await;
    assert_eq!(offered(&app, &told).await, [(45, 20.0)]);
    apply(&app, &told).await;
    assert_eq!((files.booked("s"), offered(&app, &told).await), (190.0, vec![]));
    assert_eq!(app.state().repairs().unwrap().unchecked[0].why, [Why::MayBeLost]);
}

/// The user goes back to 0.38.9, which counts the call at 75 twice, and then
/// forward again.
#[tokio::test(start_paused = true)]
async fn only_what_an_older_build_counts_twice_since_a_decision_is_offered() {
    for (keeps, spent) in [(false, 220.0), (true, 250.0)] {
        let files = booked(usual_batches());
        let app = suspected(&files).await;
        assert_eq!(offered(&app, &usual()).await, [(60, 30.0)]);
        if keeps {
            decided(&app, Job::Keep(offers(&app))).await;
        } else {
            apply(&app, &usual()).await;
        }
        app.ends().await;
        files.older(EVENING, vec![("s", vec![call("c", 75.0, 20.0), total(60.0, 170.0)])]);
        files.older(EVENING, vec![("s", vec![total(80.0, 200.0)])]);
        assert_eq!(files.booked("s"), spent, "200 were spent");
        let told = [usual(), vec![Said(75.0), Dated(80.0), Total(200.0, 65.0), Dated(81.0)]].concat();
        let app = suspected(&files).await;
        assert_eq!(offered(&app, &told).await, [(75, 20.0)], "kept: {keeps}");
    }
}

/// Where no copy of the store as it was before this build can be made, its
/// buckets are not touched either.
#[tokio::test(start_paused = true)]
async fn a_store_left_as_it_was_is_not_repaired() {
    let files = booked(usual_batches());
    let app = files.limited_without("correction").await;
    let before = files.rows();
    let picks = vec![Pick::Decided { id: 1 }];
    app.send(Event::PageReads { now: EVENING });
    for job in [Job::Apply { picks, files: BTreeMap::new() }, Job::Keep(Vec::new()), Job::Undo(vec![1])] {
        assert!(matches!(app.asked(job, EVENING).await, Answer::NotNow(_)));
    }
    assert!(!app.asks_the_page());
    assert_eq!(files.rows(), before);
    assert!(!files.0.path().join("usage.sqlite.before-repair.bak").exists());
}
