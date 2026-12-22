//! What release 0.38.9 counted twice, on stores its own code made, and what
//! is not offered because file and store do not prove it. Minutes are those
//! after nine, when the deck first saw the session and its count began.
//!
//! In most histories a total of 100 stands at minute 20. The next process
//! makes the call `b` at 40, then the old total is read again beside it, and
//! the total at 60 books `b` once more.

mod support;

use keepdeck_usage::domain::booking::{Kept, SessionCall};
use keepdeck_usage::domain::bucket::BUCKET_MS;
use keepdeck_usage::domain::key::Key;
use keepdeck_usage::domain::repair::{check, Checked, FileRow, FileStart, FileTotal, Left, SessionFile, Stored, Why};
use keepdeck_usage::model::{CallTokens, Tally, TokenCounts};
use keepdeck_usage::UsageCall;
use support::files::*;
use support::session;

/// When everything is read and checked.
const EVENING: f64 = TODAY + 23.0 * HOUR;

fn minute(minute: f64) -> f64 {
    NINE + minute * MINUTE
}

/// By the minute it begins.
fn quarter(begins: i64) -> i64 {
    (NINE / BUCKET_MS) as i64 + begins / 15
}

fn output(output: f64) -> CallTokens {
    CallTokens { output, ..CallTokens::default() }
}

fn call(id: &str, at: f64, spent: f64) -> UsageCall {
    support::call(id, minute(at), output(spent))
}

fn total_of(began: f64, at: f64, tokens: CallTokens) -> UsageCall {
    UsageCall { tally: Some(Tally { began }), ..support::call(&format!("{began}:opus"), minute(at), tokens) }
}

fn total(at: f64, held: f64) -> UsageCall {
    total_of(NINE, at, output(held))
}

/// A line of claude's file, by its minute.
#[derive(Clone)]
enum Line {
    Start(&'static str, f64),
    /// A message.
    Said(f64),
    /// Any other line with a date.
    Dated(f64),
    /// What the count held of each model, and how many minutes its processes
    /// ran by then.
    Total(Vec<CallTokens>, f64),
}

use Line::{Dated, Said, Start};

#[allow(non_snake_case)] // It stands among the other lines.
fn Total(held: f64, ran: f64) -> Line {
    Line::Total(vec![output(held)], ran)
}

impl Line {
    fn date(&self) -> Option<f64> {
        match self {
            Start(_, at) | Said(at) | Dated(at) => Some(minute(*at)),
            Line::Total(..) => None,
        }
    }
}

fn file_of(began: f64, lines: &[Line]) -> SessionFile {
    let row = |(n, line): (usize, &Line)| match line {
        Said(_) | Dated(_) => None,
        Start(name, at) => Some(FileRow::Start(FileStart { at: Some(minute(*at)), name: (*name).into() })),
        Line::Total(held, ran) => {
            // A message is no date to book by.
            let booked_at = lines[..n].iter().rev().filter(|line| !matches!(line, Said(_))).find_map(Line::date).unwrap();
            Some(FileRow::Total(FileTotal {
                began,
                counts: held.iter().map(|held| UsageCall { at: booked_at, ..total_of(began, 0.0, *held) }).collect(),
                behind: lines[..n].iter().rev().find_map(Line::date),
                next: lines[n..].iter().find_map(Line::date),
                running: Some(ran * MINUTE),
            }))
        }
    };
    SessionFile { rows: lines.iter().enumerate().filter_map(row).collect() }
}

fn file(lines: &[Line]) -> SessionFile {
    file_of(NINE, lines)
}

/// The file of the usual history.
fn usual() -> Vec<Line> {
    vec![
        Start("startup", 0.0),
        Said(10.0),
        Dated(20.0),
        Total(100.0, 20.0),
        Start("resume", 30.0),
        Said(40.0),
        Dated(60.0),
        Total(170.0, 50.0),
        Start("resume", 65.0),
    ]
}

/// What 0.38.9 is handed of it.
fn usual_batches() -> Vec<Vec<UsageCall>> {
    vec![first_total(), vec![call("b", 40.0, 30.0), total(20.0, 100.0)], vec![total(60.0, 170.0)]]
}

fn first_total() -> Vec<UsageCall> {
    vec![call("a", 10.0, 100.0), total(20.0, 100.0)]
}

/// A store of 0.38.9 that booked the batches, each after a start of its own.
fn booked(batches: Vec<Vec<UsageCall>>) -> Files {
    let files = Files::new();
    files.older(NINE - DAY, Vec::new());
    for batch in batches {
        files.older(EVENING, vec![("s", batch)]);
    }
    files
}

fn calls_of(files: &Files, id: &str) -> Vec<SessionCall> {
    let conn = files.sql();
    let mut calls = conn.prepare("SELECT c.key, c.at, c.model, c.tokens FROM call c JOIN session s ON s.id = c.session WHERE s.session_id = ?1").unwrap();
    let calls = calls.query_map([id], |row| Ok((row.get::<_, [u8; 16]>(0)?, row.get(1)?, row.get(2)?, row.get::<_, String>(3)?))).unwrap();
    calls
        .map(|call| {
            let (key, at, model, tokens) = call.unwrap();
            SessionCall { key: Key::from(key), at, model, tokens: serde_json::from_str(&tokens).map_or(Kept::Unreadable, Kept::Whole) }
        })
        .collect()
}

/// Today's build starts on the store and checks a session.
async fn checked_of(files: &Files, id: &str, told: &[SessionFile], left: &[Left], now: f64) -> Checked {
    let app = files.ours().await;
    let state = app.state();
    let (session, calls) = (session(id), calls_of(files, id));
    let held = state.contents().unwrap().held(&session).unwrap();
    check(&Stored { session: &session, held: &held, calls: &calls, left }, told, now)
}

async fn checked(files: &Files, lines: &[Line]) -> Checked {
    checked_of(files, "s", &[file(lines)], &[], EVENING).await
}

/// The minute each line's quarter hour begins, and its output.
fn lines(checked: &Checked) -> Vec<(i64, f64)> {
    checked.lines.iter().map(|line| ((line.quarter - quarter(0)) * 15, line.tokens.output.unwrap_or(0.0))).collect()
}

/// Why each excess is not offered, where nothing is.
fn refused(checked: &Checked) -> Vec<Why> {
    assert_eq!(checked.lines, []);
    checked.refused.iter().map(|refused| refused.why).collect()
}

fn opus(quarter: i64, tokens: f64) -> Left {
    Left { model: "anthropic/claude-opus-5-5".into(), quarter, tokens: TokenCounts { output: Some(tokens), ..TokenCounts::default() } }
}

/// The store is as 0.38.9 left it: it does not know the model of its totals
/// yet, the file does.
#[tokio::test(start_paused = true)]
async fn a_double_count_is_offered_to_the_token() {
    let files = booked(usual_batches());
    assert_eq!(files.booked("s"), 200.0, "170 were spent");
    let found = checked(&files, &usual()).await;
    assert_eq!((lines(&found), &found.refused[..]), (vec![(60, 30.0)], &[][..]));
    let run = found.lines[0].run;
    assert_eq!((run.first_at, run.last_at, run.calls), (minute(40.0), minute(40.0), 1));
    assert_eq!(found.lines[0].model, "anthropic/claude-opus-5-5");
}

#[tokio::test(start_paused = true)]
async fn every_kind_is_offered_as_it_was_counted_twice() {
    let spent = CallTokens { input: 1.0, output: 30.0, cache_read: 500.0, cache_write: 7.0, cache_write_1h: 20.0, reasoning: 5.0 };
    let held = |hidden: f64| CallTokens { output: 130.0 + hidden, ..spent };
    let files = booked(vec![
        first_total(),
        vec![support::call("b", minute(40.0), spent), total(20.0, 100.0)],
        vec![total_of(NINE, 60.0, held(40.0))],
    ]);
    let mut told = usual();
    told[7] = Line::Total(vec![held(40.0)], 50.0);
    let found = checked(&files, &told).await;
    assert_eq!(found.lines.len(), 1, "{found:?}");
    assert_eq!(found.lines[0].tokens, spent.counts());
}

/// A third process makes a call at 80, counted twice at 100.
fn twice(second_call: f64, last_total: f64, ran: f64) -> (Vec<Vec<UsageCall>>, Vec<Line>) {
    let batches = [usual_batches(), vec![vec![call("d", second_call, 20.0), total(60.0, 170.0)], vec![total(last_total, 200.0)]]].concat();
    let told = [usual(), vec![Said(second_call), Dated(last_total), Total(200.0, 50.0 + ran), Start("resume", last_total + 5.0)]].concat();
    (batches, told)
}

#[tokio::test(start_paused = true)]
async fn two_double_counts_in_one_session_are_two_lines() {
    let (batches, told) = twice(80.0, 100.0, 35.0);
    assert_eq!(lines(&checked(&booked(batches), &told).await), [(60, 30.0), (90, 20.0)]);
}

/// The call at 72 lies in the quarter hour of the first line.
#[tokio::test(start_paused = true)]
async fn a_run_may_lie_in_the_quarter_hour_of_another_line() {
    let (batches, told) = twice(72.0, 100.0, 35.0);
    assert_eq!(lines(&checked(&booked(batches), &told).await), [(60, 30.0), (90, 20.0)]);
}

/// Two calls of 30, one of them counted twice: which one, nobody can say.
fn one_of_two_equal_calls() -> (Vec<Vec<UsageCall>>, Vec<Line>) {
    let (mut batches, mut told) = twice(72.0, 100.0, 35.0);
    batches.insert(2, vec![call("e", 50.0, 30.0)]);
    batches[3] = vec![total(60.0, 200.0)];
    batches[4][1] = total(60.0, 200.0);
    batches[5] = vec![total(100.0, 230.0)];
    told[7] = Total(200.0, 50.0);
    told[11] = Total(230.0, 85.0);
    (batches, told)
}

#[tokio::test(start_paused = true)]
async fn an_excess_nobody_explains_refuses_the_runs_that_lie_in_it() {
    let (batches, told) = one_of_two_equal_calls();
    let found = checked(&booked(batches), &told).await;
    assert_eq!(refused(&found), [Why::NotOneRun, Why::BesideAnother]);
}

/// The same rows in both stores: only the files differ. In the first, the
/// process that made the call of 30 was killed, and no total holds it.
#[tokio::test(start_paused = true)]
async fn the_file_tells_a_killed_process_from_a_double_count() {
    let batches = || {
        vec![
            vec![call("a", 10.0, 150.0), total(20.0, 150.0)],
            vec![call("b", 40.0, 30.0), total(20.0, 150.0)],
            vec![call("c", 50.0, 20.0)],
            vec![total(60.0, 210.0)],
        ]
    };
    let begins = [Start("startup", 0.0), Said(10.0), Dated(20.0), Total(150.0, 20.0), Start("resume", 30.0), Said(40.0)];
    let ends = |ran: f64| vec![Said(50.0), Dated(60.0), Total(210.0, 20.0 + ran), Start("resume", 65.0)];
    let killed = [&begins[..], &[Start("resume", 45.0)], &ends(15.0)].concat();
    let went_on = [&begins[..], &ends(30.0)].concat();
    let unseen = [&begins[..], &ends(15.0)].concat();
    let (one, other) = (booked(batches()), booked(batches()));
    assert_eq!(one.rows(), other.rows());
    assert_eq!(refused(&checked(&one, &killed).await), [Why::NotOneStart]);
    assert_eq!(lines(&checked(&other, &went_on).await), [(60, 30.0)]);
    assert_eq!(refused(&checked(&one, &unseen).await), [Why::AnotherProcess], "the second start is missing: the running time tells");
}

/// It wrote a total, made one more call and was killed. The next one was
/// started once, and hid as much as that call.
#[tokio::test(start_paused = true)]
async fn a_call_before_the_start_was_a_lost_process() {
    let files = booked(vec![first_total(), vec![call("b", 25.0, 30.0), total(20.0, 100.0)], vec![call("c", 40.0, 20.0)], vec![total(60.0, 160.0)]]);
    let told = [
        Start("startup", 0.0),
        Said(10.0),
        Dated(20.0),
        Total(100.0, 20.0),
        Said(25.0),
        Start("resume", 30.0),
        Said(40.0),
        Dated(60.0),
        Total(160.0, 50.0),
        Start("resume", 65.0),
    ];
    assert_eq!(refused(&checked(&files, &told).await), [Why::CallBeforeStart]);
}

/// The killed process made the call at 31. The next one's start is in no row:
/// it began at 40, made the later calls, and left at 60, ten minutes after its
/// last row.
fn lost_and_followed(held: f64) -> Vec<Line> {
    vec![
        Start("startup", 0.0),
        Said(10.0),
        Dated(20.0),
        Total(100.0, 20.0),
        Start("resume", 30.0),
        Said(31.0),
        Said(45.0),
        Dated(50.0),
        Total(held, 40.0),
        Start("resume", 61.0),
    ]
}

#[tokio::test(start_paused = true)]
async fn what_a_lost_process_may_have_made_stays() {
    let files = booked(vec![first_total(), vec![call("b", 31.0, 30.0), call("c", 45.0, 20.0), total(20.0, 100.0)], vec![total(50.0, 160.0)]]);
    assert_eq!(files.booked("s"), 210.0, "190 were spent");
    let found = checked(&files, &lost_and_followed(160.0)).await;
    assert_eq!(lines(&found), [(45, 20.0)]);
    assert_eq!((found.lines[0].run.first_at, found.lines[0].run.calls), (minute(45.0), 1));
    // Once it was applied the other 30 are the whole excess.
    let after = checked_of(&files, "s", &[file(&lost_and_followed(160.0))], &[opus(quarter(45), 20.0)], EVENING).await;
    assert_eq!(refused(&after), [Why::MayBeLost]);
}

/// Calls of 1, which is lost, and of 2; a subagent's 4 read behind the total.
fn read_late(held: f64) -> Files {
    let calls = vec![call("b", 31.0, 1.0), call("c", 45.0, 2.0)];
    booked(vec![first_total(), calls, vec![total(50.0, held)], vec![call("sub", 46.0, 4.0)]])
}

#[tokio::test(start_paused = true)]
async fn a_call_that_may_be_lost_beside_the_run_refuses_it() {
    let found = checked(&read_late(107.0), &lost_and_followed(107.0)).await;
    assert_eq!(refused(&found), [Why::MayBeLost], "the 4 were counted twice, but the lost 1 is in no total");
}

#[tokio::test(start_paused = true)]
async fn a_total_that_grew_by_less_than_its_calls_proves_a_loss() {
    assert_eq!(refused(&checked(&read_late(106.0), &lost_and_followed(106.0)).await), [Why::GrewTooLittle]);
}

/// The process of minute 0 wrote no total and is still open: it made the call
/// at 65. The count began with the next one, at 30.
#[tokio::test(start_paused = true)]
async fn a_process_from_before_the_count_began_refuses_what_comes_after() {
    let began = minute(30.0);
    let its = |at: f64, held: f64| total_of(began, at, output(held));
    let files = booked(vec![vec![call("a", 40.0, 100.0), its(50.0, 100.0)], vec![call("b", 65.0, 30.0), call("c", 66.0, 20.0), its(50.0, 100.0)], vec![its(80.0, 160.0)]]);
    let told = |first: Line| {
        let rest = [Start("resume", 30.0), Said(40.0), Dated(50.0), Total(100.0, 20.0), Start("resume", 55.0), Said(65.0), Said(66.0), Dated(80.0), Total(160.0, 45.0), Dated(81.0)];
        file_of(began, &[&[first], &rest[..]].concat())
    };
    assert_eq!(refused(&checked_of(&files, "s", &[told(Start("startup", 0.0))], &[], EVENING).await), [Why::NotOneStart]);
    let unseen = checked_of(&files, "s", &[told(Dated(0.0))], &[], EVENING).await;
    assert_eq!(lines(&unseen), [(75, 50.0)], "its start alone tells of it");
}

/// Two processes counted side by side: it says so wherever in the file it
/// stands, of whatever model, and before anything of it is booked.
#[tokio::test(start_paused = true)]
async fn a_total_that_fell_refuses_the_session() {
    let files = booked(usual_batches());
    let haiku = |held: f64| UsageCall { id: format!("{NINE}:haiku"), model: "claude-haiku-5-5".into(), ..total(20.0, held) };
    // The totals of a file, each with what haiku had in it.
    let told = |lines: Vec<Line>, haikus: [Option<f64>; 3]| {
        let mut told = file(&lines);
        let totals = told.rows.iter_mut().filter_map(|row| if let FileRow::Total(total) = row { Some(total) } else { None });
        for (total, held) in totals.zip(haikus) {
            total.counts.extend(held.map(haiku));
        }
        told
    };
    let last = |held: f64, ran: f64| [usual(), vec![Dated(70.0), Total(held, ran), Dated(71.0)]].concat();
    let between = |held: f64, ran: f64| [&usual()[..4], &[Dated(22.0), Total(held, ran)], &usual()[4..]].concat();
    let same = [Some(5.0); 3];
    for (told, why) in [
        (told(last(169.0, 55.0), same), "the last one"),
        (told(between(99.0, 22.0), same), "one between"),
        (told(last(180.0, 49.0), same), "the last one ran for less"),
        (told(between(100.0, 19.0), same), "one between ran for less"),
        (told(last(180.0, 55.0), [Some(5.0), Some(5.0), None]), "a model is gone from the last one"),
        (told(between(100.0, 22.0), [Some(5.0), None, Some(5.0)]), "a model is gone from one between"),
        (told(last(180.0, 55.0), [Some(5.0), Some(5.0), Some(4.0)]), "another model"),
    ] {
        assert_eq!(refused(&checked_of(&files, "s", &[told], &[], EVENING).await), [Why::TotalFell], "{why}");
    }
    let rises = checked_of(&files, "s", &[told(last(180.0, 55.0), same)], &[], EVENING).await;
    assert_eq!(lines(&rises), [(60, 30.0)]);
}

/// The call at 61.5 came behind the total at 62 that holds it, and was booked
/// beside it. The start of the next process names minute 60.
#[tokio::test(start_paused = true)]
async fn a_call_from_before_the_total_before_stays() {
    let files = booked(vec![
        vec![call("a", 50.0, 100.0), total(62.0, 130.0)],
        vec![call("b", 61.5, 30.0), call("c", 66.0, 20.0), total(62.0, 130.0)],
        vec![total(70.0, 190.0)],
    ]);
    assert_eq!(files.booked("s"), 240.0, "190 were spent");
    let told = [
        Start("startup", 0.0),
        Said(50.0),
        Said(61.5),
        Dated(62.0),
        Total(130.0, 62.0),
        Dated(62.5),
        Start("resume", 60.0),
        Said(66.0),
        Dated(70.0),
        Total(190.0, 72.0),
        Dated(71.0),
    ];
    let found = checked(&files, &told).await;
    assert_eq!((lines(&found), found.lines[0].run.first_at), (vec![(60, 20.0)], minute(66.0)));
}

#[tokio::test(start_paused = true)]
async fn a_process_still_open_from_before_refuses_what_comes_after() {
    let mut told = usual();
    told.insert(1, Start("resume", 5.0));
    assert_eq!(refused(&checked(&booked(usual_batches()), &told).await), [Why::NotOneStart]);
}

/// The first process writes a total at 10 and one at 20. The second one is
/// open since 12, or its start is in no row: no stretch between two totals
/// has two starts.
#[tokio::test(start_paused = true)]
async fn a_process_still_open_cannot_hide_between_two_totals_of_another() {
    let before = vec![vec![call("a", 5.0, 50.0), total(10.0, 50.0)], vec![call("a2", 15.0, 50.0), total(20.0, 100.0)]];
    let batches = [before, usual_batches()[1..].to_vec()].concat();
    for (between, why) in [(Start("resume", 12.0), Why::AnotherProcess), (Dated(12.0), Why::NotOneStart)] {
        let first = [Start("startup", 0.0), Said(5.0), Dated(10.0), Total(50.0, 10.0), between, Said(15.0), Dated(20.0), Total(100.0, 20.0), Dated(21.0)];
        assert_eq!(refused(&checked(&booked(batches.clone()), &[&first[..], &usual()[4..]].concat()).await), [why]);
    }
}

#[tokio::test(start_paused = true)]
async fn a_total_said_once_more_is_no_new_one() {
    let mut told = usual();
    told.splice(4..4, [Dated(22.0), Total(100.0, 22.0)]);
    told[9] = Total(170.0, 52.0);
    assert_eq!(lines(&checked(&booked(usual_batches()), &told).await), [(60, 30.0)]);
}

/// The process stayed open for an hour and said its total again. Then one was
/// killed after the call at 100, and one began at 145 whose start is missing.
#[tokio::test(start_paused = true)]
async fn the_running_time_counts_from_the_last_copy_of_a_total() {
    let files = booked(vec![first_total(), vec![call("b", 100.0, 30.0), call("c", 158.0, 20.0), total(80.0, 100.0)], vec![total(160.0, 160.0)]]);
    let told = [
        Start("startup", 0.0),
        Said(10.0),
        Dated(20.0),
        Total(100.0, 20.0),
        Dated(80.0),
        Total(100.0, 80.0),
        Start("resume", 90.0),
        Said(100.0),
        Said(158.0),
        Dated(160.0),
        Total(160.0, 150.0),
        Start("resume", 225.0),
    ];
    let found = checked(&files, &told).await;
    assert_eq!((lines(&found), found.lines[0].run.first_at), (vec![(150, 20.0)], minute(158.0)));
}

#[tokio::test(start_paused = true)]
async fn what_the_file_does_not_say_cannot_be_checked() {
    let files = booked(usual_batches());
    assert_eq!(refused(&checked(&files, &usual()[..8]).await), [Why::NoLaterRow]);
    let changed = |change: fn(&mut FileTotal), nth: usize| {
        let mut told = file(&usual());
        let totals = told.rows.iter_mut().filter_map(|row| if let FileRow::Total(total) = row { Some(total) } else { None });
        change(totals.into_iter().nth(nth).unwrap());
        told
    };
    for (told, why) in [
        (changed(|total| total.running = None, 0), Why::NoRunningTime),
        (changed(|total| total.running = None, 1), Why::NoRunningTime),
        (changed(|total| total.behind = None, 0), Why::NoDate),
    ] {
        assert_eq!(refused(&checked_of(&files, "s", &[told], &[], EVENING).await), [why]);
    }
}

/// The next row in the file lies at 70 or later: the process can have begun
/// at 40. A row behind it with an earlier time says nothing.
#[tokio::test(start_paused = true)]
async fn a_call_up_to_the_end_of_the_span_may_be_lost() {
    for (next, offered) in [(70.0, false), (72.0, false), (69.0, true)] {
        let mut told = usual();
        told.splice(8.., [Dated(next), Start("resume", 62.0)]);
        let found = checked(&booked(usual_batches()), &told).await;
        assert_eq!(found.lines.len(), usize::from(offered), "{next}: {found:?}");
    }
}

/// The remembered total moved to the date of another model's call, or an old
/// one was read again: nothing was counted twice yet.
#[tokio::test(start_paused = true)]
async fn a_moved_date_alone_is_no_double_count() {
    let haiku = UsageCall { model: "claude-haiku-5-5".into(), ..call("h", 40.0, 9.0) };
    let of_another = booked(vec![first_total(), vec![haiku, total(20.0, 100.0)], vec![call("b", 45.0, 30.0)], vec![total(60.0, 170.0)]]);
    let read_again = booked(vec![first_total(), vec![call("b", 40.0, 30.0)], vec![total(60.0, 170.0)], vec![call("d", 70.0, 20.0), total(20.0, 100.0)]]);
    for files in [of_another, read_again] {
        assert_eq!(checked(&files, &usual()).await, Checked::default());
    }
}

/// Each of the two stands for the other: the count is in both.
#[tokio::test(start_paused = true)]
async fn a_count_that_stands_in_another_session_is_not_asked() {
    let files = booked(usual_batches());
    files.older(EVENING, vec![("t", vec![total(60.0, 170.0)])]);
    for id in ["s", "t"] {
        assert_eq!(refused(&checked_of(&files, id, &[file(&usual())], &[], EVENING).await), [Why::NotFromItsStart], "{id}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_count_not_seen_from_its_start_is_not_asked() {
    let early = NINE - 2.0 * MINUTE;
    let its = |at: f64, held: f64| total_of(early, at, output(held));
    let files = booked(vec![vec![its(20.0, 100.0)], vec![call("b", 40.0, 30.0), its(20.0, 100.0)], vec![its(60.0, 170.0)]]);
    let found = checked_of(&files, "s", &[file_of(early, &usual())], &[], EVENING).await;
    assert_eq!(refused(&found), [Why::NotFromItsStart]);
}

#[tokio::test(start_paused = true)]
async fn a_count_that_began_over_90_days_before_the_check_is_not_asked() {
    let files = booked(usual_batches());
    for (days, offered) in [(89.0, true), (91.0, false)] {
        let found = checked_of(&files, "s", &[file(&usual())], &[], NINE + days * DAY).await;
        assert_eq!(found.lines.len(), usize::from(offered), "{days} days: {found:?}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_start_that_is_missing_or_unknown_refuses() {
    let files = booked(usual_batches());
    for (second, why) in [
        (Some(Start("teleport", 30.0)), Why::UnknownStart),
        (Some(Start("", 30.0)), Why::NotOneStart),
        (Some(Start("compact", 30.0)), Why::NotOneStart),
        (None, Why::NotOneStart),
    ] {
        let mut told = usual();
        told.splice(4..5, second);
        assert_eq!(refused(&checked(&files, &told).await), [why]);
    }
    let without: Vec<Line> = usual().into_iter().map(|line| if let Start(_, at) = line { Dated(at) } else { line }).collect();
    assert_eq!(refused(&checked(&files, &without).await), [Why::NotOneStart]);
}

#[tokio::test(start_paused = true)]
async fn every_way_to_start_counts_and_a_compaction_does_not() {
    let files = booked(usual_batches());
    for name in ["startup", "resume", "fork", "clear"] {
        let mut told = usual();
        told[4] = Start(name, 30.0);
        told.splice(6..6, [Start("compact", 45.0), Start("", 46.0)]);
        assert_eq!(lines(&checked(&files, &told).await), [(60, 30.0)], "{name}");
    }
}

/// Each start is a row: two that stand side by side can be two processes.
#[tokio::test(start_paused = true)]
async fn two_starts_side_by_side_are_two() {
    let mut told = usual();
    told.insert(4, Start("resume", 30.0));
    assert_eq!(refused(&checked(&booked(usual_batches()), &told).await), [Why::NotOneStart]);
}

/// It names an earlier minute than the total before it.
#[tokio::test(start_paused = true)]
async fn a_start_lies_between_two_totals_by_its_place_in_the_file() {
    let mut told = usual();
    told.splice(4..5, [Dated(30.0), Start("resume", 19.0)]);
    told[8] = Total(170.0, 61.0);
    assert_eq!(lines(&checked(&booked(usual_batches()), &told).await), [(60, 30.0)]);
}

/// The total is booked at 60, and a message of 61 stands before it.
#[tokio::test(start_paused = true)]
async fn a_total_holds_the_calls_up_to_the_last_row_before_it() {
    let files = booked(vec![first_total(), usual_batches()[1].clone(), vec![call("d", 61.0, 10.0), total(60.0, 180.0)]]);
    let mut told = usual();
    told.splice(7..8, [Said(61.0), Total(180.0, 51.0)]);
    assert_eq!(lines(&checked(&files, &told).await), [(60, 30.0)]);
}

/// Its growth is booked in the next quarter hour, and the call is remembered
/// whole in its first one.
#[tokio::test(start_paused = true)]
async fn a_message_that_grew_across_a_quarter_hour_refuses_its_model() {
    let (first, grown) = (vec![call("g", 44.0, 10.0)], vec![call("g", 46.0, 25.0)]);
    let files = booked(vec![first_total(), usual_batches()[1].clone(), first, grown, vec![total(60.0, 195.0)]]);
    let mut told = usual();
    told[7] = Total(195.0, 50.0);
    assert_eq!(refused(&checked(&files, &told).await), [Why::BookedTooLittle]);
}

#[tokio::test(start_paused = true)]
async fn a_call_that_spent_nothing_makes_no_second_run() {
    let mut batches = usual_batches();
    batches[1].insert(1, call("nothing", 41.0, 0.0));
    let files = booked(batches);
    assert_eq!(calls_of(&files, "s").len(), 3, "it is remembered");
    let found = checked(&files, &usual()).await;
    assert_eq!((lines(&found), found.lines[0].run.calls), (vec![(60, 30.0)], 1));
}

/// Calls and total in one quarter hour, one of the calls in a mode of its own.
#[tokio::test(start_paused = true)]
async fn a_quarter_hour_is_asked_over_all_its_buckets() {
    let fast = UsageCall { mode: Some("fast".into()), ..call("b", 62.0, 20.0) };
    let files = booked(vec![first_total(), vec![fast, call("b2", 63.0, 10.0), total(20.0, 100.0)], vec![total(70.0, 170.0)]]);
    let modes: i64 = files.sql().query_row("SELECT count(DISTINCT mode) FROM bucket", [], |row| row.get(0)).unwrap();
    assert_eq!(modes, 2);
    let mut told = usual();
    told.splice(4.., [Start("resume", 50.0), Said(62.0), Said(63.0), Dated(70.0), Total(170.0, 40.0), Start("resume", 75.0)]);
    let found = checked(&files, &told).await;
    assert_eq!((lines(&found), found.lines[0].run.calls), (vec![(60, 30.0)], 2));
}

/// Both totals at 61 and 70 count a call twice, and one between is right.
fn two_in_one_quarter_hour() -> (Files, Vec<Line>) {
    let files = booked(vec![
        first_total(),
        vec![call("b", 35.0, 30.0), total(20.0, 100.0)],
        vec![call("e", 45.0, 7.0)],
        vec![total(61.0, 177.0)],
        vec![call("d", 66.0, 20.0), total(61.0, 177.0)],
        vec![total(70.0, 207.0)],
    ]);
    let mut told = usual();
    told.splice(5.., [Said(35.0), Said(45.0), Dated(61.0), Total(177.0, 51.0), Start("resume", 63.0), Said(66.0), Dated(70.0), Total(207.0, 58.0), Dated(71.0)]);
    (files, told)
}

fn two_side_by_side() -> (Files, Vec<Line>) {
    let files = booked(vec![
        first_total(),
        vec![call("b", 35.0, 30.0), total(20.0, 100.0)],
        vec![total(61.0, 170.0)],
        vec![call("d", 66.0, 20.0), total(61.0, 170.0)],
        vec![total(70.0, 200.0)],
    ]);
    let mut told = usual();
    told.splice(5.., [Said(35.0), Dated(61.0), Total(170.0, 51.0), Start("resume", 63.0), Said(66.0), Dated(70.0), Total(200.0, 58.0), Dated(71.0)]);
    (files, told)
}

#[tokio::test(start_paused = true)]
async fn an_excess_that_is_no_one_run_is_not_offered() {
    let (files, told) = two_in_one_quarter_hour();
    assert_eq!(refused(&checked(&files, &told).await), [Why::NotOneRun], "two in one quarter hour");
    let late = booked(vec![first_total(), vec![call("b", 40.0, 30.0)], vec![total(60.0, 150.0)], vec![call("late", 45.0, 35.0)]]);
    let mut told = usual();
    told[7] = Total(150.0, 50.0);
    assert_eq!(refused(&checked(&late, &told).await), [Why::NotOneRun], "20 of a call of 35");
}

/// The same, with nothing between: they look like one run. The part of the
/// last process is offered, and once it was decided the other.
#[tokio::test(start_paused = true)]
async fn two_double_counts_side_by_side_are_offered_one_after_the_other() {
    let (files, told) = two_side_by_side();
    assert_eq!(files.booked("s"), 250.0, "200 were spent");
    assert_eq!(lines(&checked(&files, &told).await), [(60, 20.0)]);
    let then = checked_of(&files, "s", &[file(&told)], &[opus(quarter(60), 20.0)], EVENING).await;
    assert_eq!(lines(&then), [(60, 30.0)]);
}

/// The user kept the 30: what is left is the other double count.
#[tokio::test(start_paused = true)]
async fn what_was_decided_is_taken_off_first() {
    let kept = [opus(quarter(60), 30.0)];
    let usually = checked_of(&booked(usual_batches()), "s", &[file(&usual())], &kept, EVENING).await;
    assert_eq!(usually, Checked::default());
    let (files, told) = two_in_one_quarter_hour();
    assert_eq!(lines(&checked_of(&files, "s", &[file(&told)], &kept, EVENING).await), [(60, 20.0)]);
}

/// The one at 70 booked only what it hid.
#[tokio::test(start_paused = true)]
async fn of_two_totals_in_a_quarter_hour_the_one_that_booked_the_run_is_judged() {
    let files = booked([usual_batches(), vec![vec![total(70.0, 175.0)]]].concat());
    let mut told = usual();
    told.splice(8.., [Start("resume", 62.0), Dated(70.0), Total(175.0, 58.0), Dated(71.0)]);
    assert_eq!(lines(&checked(&files, &told).await), [(60, 30.0)]);
}

/// An older claude names no hour-long writes in its totals, so none were
/// booked from them.
#[tokio::test(start_paused = true)]
async fn a_run_that_is_not_held_in_every_kind_is_not_offered() {
    let spent = CallTokens { output: 1.0, cache_write: 10.0, cache_write_1h: 20.0, ..CallTokens::default() };
    let held = CallTokens { output: 106.0, cache_write: 30.0, ..CallTokens::default() };
    let files = booked(vec![first_total(), vec![support::call("b", minute(40.0), spent), total(20.0, 100.0)], vec![total_of(NINE, 60.0, held)]]);
    let mut told = usual();
    told[7] = Line::Total(vec![held], 50.0);
    assert_eq!(refused(&checked(&files, &told).await), [Why::NotHeld]);
}

/// This build does not book the call of 20 that comes behind the total which
/// holds it. In its own quarter hour less is booked then than was spent.
#[tokio::test(start_paused = true)]
async fn a_late_call_this_build_did_not_book_refuses_its_model() {
    let files = booked(Vec::new());
    let app = files.ours().await;
    app.reported("s", EVENING, vec![call("a", 10.0, 100.0), total(20.0, 130.0)]).await;
    app.reported("s", EVENING, vec![call("late", 12.0, 20.0)]).await;
    assert_eq!(files.booked("s"), 130.0);
    app.ends().await;
    files.older(EVENING, vec![("s", vec![call("b", 40.0, 30.0), total(20.0, 130.0)])]);
    files.older(EVENING, vec![("s", vec![total(60.0, 200.0)])]);
    let mut told = usual();
    (told[3], told[7]) = (Total(130.0, 20.0), Total(200.0, 50.0));
    assert_eq!(refused(&checked(&files, &told).await), [Why::BookedTooLittle]);
}

/// The same, but a double count of 25 in the late call's quarter hour covers
/// the lack: 5 are left there, and no run of calls explains them.
#[tokio::test(start_paused = true)]
async fn a_late_call_this_build_did_not_book_is_no_double_count() {
    let files = booked(vec![vec![call("p", 2.0, 10.0), total(3.0, 10.0)], vec![call("q", 6.0, 25.0), total(3.0, 10.0)], vec![total(8.0, 40.0)]]);
    let app = files.ours().await;
    app.reported("s", EVENING, vec![total(20.0, 90.0)]).await;
    app.reported("s", EVENING, vec![call("late", 12.0, 20.0)]).await;
    assert_eq!(files.booked("s"), 115.0);
    app.ends().await;
    let told = [
        Start("startup", 0.0),
        Said(2.0),
        Dated(3.0),
        Total(10.0, 3.0),
        Start("resume", 4.0),
        Said(6.0),
        Dated(8.0),
        Total(40.0, 7.0),
        Start("resume", 9.0),
        Said(12.0),
        Dated(20.0),
        Total(90.0, 18.0),
        Dated(21.0),
    ];
    assert_eq!(refused(&checked(&files, &told).await), [Why::NotOneRun, Why::BesideAnother]);
}

#[tokio::test(start_paused = true)]
async fn a_damaged_bucket_refuses_its_model() {
    let files = booked(usual_batches());
    let damaged = files.sql().execute("UPDATE bucket SET tokens = 'no tokens' WHERE start = ?1", [minute(30.0)]).unwrap();
    assert_eq!(damaged, 1);
    assert_eq!(refused(&checked(&files, &usual()).await), [Why::BookedTooLittle]);
}

#[tokio::test(start_paused = true)]
async fn a_call_nobody_can_place_refuses_every_model_it_may_be_of() {
    for damage in ["UPDATE call SET model = NULL WHERE at = ?1", "UPDATE call SET tokens = 'no tokens' WHERE at = ?1"] {
        let files = booked(usual_batches());
        assert_eq!(files.sql().execute(damage, [minute(40.0)]).unwrap(), 1);
        assert_eq!(refused(&checked(&files, &usual()).await), [Why::CallsUnknown], "{damage}");
    }
}

/// Something else made the bucket too high by exactly the first call, which a
/// total of an earlier quarter hour holds.
#[tokio::test(start_paused = true)]
async fn a_run_no_total_there_can_have_booked_is_not_offered() {
    let files = booked(vec![first_total(), vec![call("b", 40.0, 30.0)], vec![total(60.0, 170.0)]]);
    let raised = "UPDATE bucket SET tokens = json_set(tokens, '$.output', 140.0) WHERE start = ?1 AND json_extract(tokens, '$.output') = 40.0";
    assert_eq!(files.sql().execute(raised, [minute(60.0)]).unwrap(), 1);
    assert_eq!(refused(&checked(&files, &usual()).await), [Why::NoTotal]);
}

/// A second count began at 65 with a process of its own.
#[tokio::test(start_paused = true)]
async fn a_total_is_judged_beside_those_of_other_counts() {
    let its = |at: f64, held: f64| total_of(minute(65.0), at, output(held));
    let files = booked([usual_batches(), vec![vec![call("d", 70.0, 20.0), its(75.0, 20.0)], vec![call("e", 85.0, 7.0), its(75.0, 20.0)], vec![its(90.0, 30.0)]]].concat());
    let told = |start: Line| {
        let first = file(&usual()[..8]).rows;
        // The dates around a total are its neighbours in the whole file.
        let around = [Dated(60.0), Start("startup", 65.0), Said(70.0), Dated(75.0), Total(20.0, 10.0), start, Said(85.0), Dated(90.0), Total(30.0, 20.0), Dated(91.0)];
        let mut rows = [first, file_of(minute(65.0), &around).rows].concat();
        if let Some(FileRow::Total(total)) = rows.iter_mut().filter(|row| matches!(row, FileRow::Total(_))).nth(1) {
            total.next = Some(minute(65.0));
        }
        SessionFile { rows }
    };
    let found = checked_of(&files, "s", &[told(Start("resume", 80.0))], &[], EVENING).await;
    assert_eq!(lines(&found), [(60, 30.0), (90, 7.0)]);
    let found = checked_of(&files, "s", &[told(Dated(80.0))], &[], EVENING).await;
    assert_eq!((lines(&found), found.refused[0].why), (vec![(60, 30.0)], Why::NotOneStart), "the start of the other count is before its interval");
}

/// Which of the two an older build forgot nobody can say: they go together.
#[tokio::test(start_paused = true)]
async fn calls_of_one_moment_are_counted_twice_together() {
    let files = booked(vec![first_total(), vec![call("b", 40.0, 20.0), call("c", 40.0, 10.0), total(20.0, 100.0)], vec![total(60.0, 170.0)]]);
    let found = checked(&files, &usual()).await;
    assert_eq!((lines(&found), found.lines[0].run.calls), (vec![(60, 30.0)], 2));
}

/// Most of it lies in the bucket of another mode: together they hold the run,
/// and the one it is taken from does not.
#[tokio::test(start_paused = true)]
async fn a_run_its_own_bucket_does_not_hold_is_not_offered() {
    let files = booked(usual_batches());
    let booked: f64 = files.sql().query_row("SELECT json_extract(tokens, '$.output') FROM bucket WHERE start = ?1", [minute(60.0)], |row| row.get(0)).unwrap();
    assert_eq!(booked, 70.0);
    let split = "INSERT INTO bucket SELECT session, start, model, 'fast', tier, json_set(tokens, '$.output', 50.0), count, calls, first_at, last_at, place FROM bucket WHERE start = ?1";
    files.sql().execute(split, [minute(60.0)]).unwrap();
    files.sql().execute("UPDATE bucket SET tokens = json_set(tokens, '$.output', 20.0) WHERE start = ?1 AND mode = ''", [minute(60.0)]).unwrap();
    assert_eq!(refused(&checked(&files, &usual()).await), [Why::NotHeld]);
}

#[tokio::test(start_paused = true)]
async fn the_first_file_that_holds_what_the_store_remembers_is_used() {
    let files = booked(usual_batches());
    let (whole, cut_short) = (file(&usual()), file(&usual()[..7]));
    let without_starts = SessionFile { rows: whole.rows.iter().filter(|row| matches!(row, FileRow::Total(_))).cloned().collect() };
    let of = |told: Vec<SessionFile>| {
        let files = &files;
        async move { checked_of(files, "s", &told, &[], EVENING).await }
    };
    let offered = of(vec![whole.clone()]).await;
    assert_eq!(lines(&offered), [(60, 30.0)]);
    for told in [vec![cut_short.clone(), whole.clone()], vec![SessionFile::default(), whole.clone()], vec![whole.clone(), without_starts.clone()]] {
        assert_eq!(of(told).await, offered);
    }
    assert_eq!(refused(&of(vec![without_starts, whole]).await), [Why::NotOneStart]);
    for told in [vec![], vec![cut_short]] {
        assert_eq!(refused(&of(told).await), [Why::NotInFile]);
    }
}

#[tokio::test(start_paused = true)]
async fn a_remembered_count_the_file_does_not_name_refuses_the_session() {
    let files = booked([usual_batches(), vec![vec![total_of(NINE + 1.0, 62.0, output(5.0))]]].concat());
    let found = checked(&files, &usual()).await;
    assert_eq!((refused(&found), &found.refused[0].model), (vec![Why::NotInFile], &None));
}

/// THE CASE THAT IS NOT SEEN. Two processes at the same time: one made the
/// call of 30, the other that of 20 and the total, which holds only its own.
/// The first one went on after its total, or its start is in no row: the file
/// is the same. 20 were counted twice and 50 are offered. Should this ever
/// change, whoever changed it is to know that they did.
#[tokio::test(start_paused = true)]
async fn a_second_process_at_the_same_time_is_not_noticed() {
    let files = booked(vec![first_total(), vec![call("b", 50.0, 30.0), call("c", 60.0, 20.0), total(20.0, 100.0)], vec![total(70.0, 160.0)]]);
    let mut told = usual();
    told.splice(5.., [Said(50.0), Said(60.0), Dated(70.0), Total(160.0, 60.0), Dated(71.0)]);
    assert_eq!(lines(&checked(&files, &told).await), [(60, 50.0)]);
}
