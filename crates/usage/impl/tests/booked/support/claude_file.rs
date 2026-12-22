//! A claude session as its own file tells it and as release 0.38.9 booked it.
//! Minutes are those after nine, when the deck first saw the session and its
//! count began.
//!
//! In most histories a total of 100 stands at minute 20. The next process
//! makes the call `b` at 40, then the old total is read again beside it, and
//! the total at 60 books `b` once more.

use keepdeck_usage::domain::bucket::BUCKET_MS;
use keepdeck_usage::domain::repair::{FileRow, FileStart, FileTotal, SessionFile};
use keepdeck_usage::model::{CallTokens, Tally};
use keepdeck_usage::UsageCall;

use super::files::*;

/// When everything is read and checked.
pub const EVENING: f64 = TODAY + 23.0 * HOUR;

pub fn minute(minute: f64) -> f64 {
    NINE + minute * MINUTE
}

/// By the minute it begins.
pub fn quarter(begins: i64) -> i64 {
    (NINE / BUCKET_MS) as i64 + begins / 15
}

pub fn output(output: f64) -> CallTokens {
    CallTokens { output, ..CallTokens::default() }
}

pub fn call(id: &str, at: f64, spent: f64) -> UsageCall {
    super::call(id, minute(at), output(spent))
}

pub fn total_of(began: f64, at: f64, tokens: CallTokens) -> UsageCall {
    UsageCall { tally: Some(Tally { began, ..Tally::default() }), ..super::call(&format!("{began}:opus"), minute(at), tokens) }
}

pub fn total(at: f64, held: f64) -> UsageCall {
    total_of(NINE, at, output(held))
}

/// A line of claude's file, by its minute.
#[derive(Clone)]
pub enum Line {
    Start(&'static str, f64),
    /// A message.
    Said(f64),
    /// Any other line with a date.
    Dated(f64),
    /// What the count held, all of it output of one model, and how many
    /// minutes its processes ran by then.
    Total(f64, f64),
    /// The same of a count of any tokens, by model.
    Totals(Vec<CallTokens>, f64),
}

pub use Line::{Dated, Said, Start, Total, Totals};

impl Line {
    fn date(&self) -> Option<f64> {
        match self {
            Start(_, at) | Said(at) | Dated(at) => Some(minute(*at)),
            Total(..) | Totals(..) => None,
        }
    }
}

pub fn file_of(began: f64, lines: &[Line]) -> SessionFile {
    let row = |(n, line): (usize, &Line)| {
        let (held, ran) = match line {
            Said(_) | Dated(_) => return None,
            Start(name, at) => return Some(FileRow::Start(FileStart { at: Some(minute(*at)), name: (*name).into() })),
            Total(held, ran) => (vec![output(*held)], ran),
            Totals(held, ran) => (held.clone(), ran),
        };
        // A message is no date to book by.
        let booked_at = lines[..n].iter().rev().filter(|line| !matches!(line, Said(_))).find_map(Line::date).unwrap();
        Some(FileRow::Total(FileTotal {
            began,
            counts: held.into_iter().map(|held| UsageCall { at: booked_at, ..total_of(began, 0.0, held) }).collect(),
            behind: lines[..n].iter().rev().find_map(Line::date),
            next: lines[n..].iter().find_map(Line::date),
            running: Some(ran * MINUTE),
        }))
    };
    SessionFile { rows: lines.iter().enumerate().filter_map(row).collect() }
}

pub fn file(lines: &[Line]) -> SessionFile {
    file_of(NINE, lines)
}

/// The file of the usual history.
pub fn usual() -> Vec<Line> {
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
pub fn usual_batches() -> Vec<Vec<UsageCall>> {
    vec![first_total(), vec![call("b", 40.0, 30.0), total(20.0, 100.0)], vec![total(60.0, 170.0)]]
}

pub fn first_total() -> Vec<UsageCall> {
    vec![call("a", 10.0, 100.0), total(20.0, 100.0)]
}

/// A store of 0.38.9 that booked the batches, each after a start of its own.
pub fn booked(batches: Vec<Vec<UsageCall>>) -> Files {
    let files = Files::new();
    files.older(NINE - DAY, Vec::new());
    for batch in batches {
        files.older(EVENING, vec![("s", batch)]);
    }
    files
}

pub fn two_side_by_side() -> (Files, Vec<Line>) {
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

/// The killed process made the call at 31. The next one's start is in no row:
/// it began at 40, made the later calls, and left at 60, ten minutes after its
/// last row.
pub fn lost_and_followed(held: f64) -> Vec<Line> {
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

/// Its 30 are in no total, and the 20 of the next one were counted twice.
pub fn a_lost_process() -> (Files, Vec<Line>) {
    let files = booked(vec![first_total(), vec![call("b", 31.0, 30.0), call("c", 45.0, 20.0), total(20.0, 100.0)], vec![total(50.0, 160.0)]]);
    (files, lost_and_followed(160.0))
}
