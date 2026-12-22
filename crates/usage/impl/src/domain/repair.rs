//! What an older build counted twice, and the proof of it. Release 0.38.9
//! forgot which calls a running total held once that total was read again
//! beside newer calls: the next total then booked those calls a second time.
//!
//! THE STORE ALONE PROVES NOTHING: a process that was killed can leave it
//! equal, row by row, to one with a double count. The session's own file
//! settles it: it holds every total and a row for each start of a process.
//! So a line is offered only where file and store say the same, and what
//! cannot be proven is not offered. No figure is ever raised.
//!
//! WHAT IS LOOKED FOR, per session, model and quarter hour: what is booked
//! from totals there, less what the totals should have booked. An excess is a
//! double count if it is exactly one unbroken run of calls, spent by the
//! process that wrote the total. That process is known by its start: it lies
//! where the total's running time says, and no other start lies beside it.
//!
//! ONE CASE IS NOT SEEN: a second process on the same session at the same
//! time that the totals and the starts do not show. A line can then take away
//! what was rightly booked.

pub mod decided;
pub mod listed;
pub mod sieve;

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::booking::amount::Amount;
use super::booking::runs::Stretch;
use super::booking::{Held, Kept, SessionCall};
use super::bucket::{Bucket, BUCKET_MS};
use super::key::Key;
use super::ledger::Session;
use super::model::{TokenCounts, UsageCall, TOKEN_KINDS};

/// The rows of a session's own file that tell of its processes, in the
/// file's order.
#[derive(Clone, Debug, Default, PartialEq, Deserialize, TS)]
#[ts(export, export_to = "usage/", rename = "UsageSessionFile")]
pub struct SessionFile {
    pub rows: Vec<FileRow>,
}

#[derive(Clone, Debug, PartialEq, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export, export_to = "usage/", rename = "UsageFileRow")]
pub enum FileRow {
    Total(FileTotal),
    Start(FileStart),
}

/// What a process counted when it left: every model's running total.
#[derive(Clone, Debug, PartialEq, Deserialize, TS)]
#[ts(export, export_to = "usage/", rename = "UsageFileTotal")]
pub struct FileTotal {
    /// When the count began, unix ms.
    pub began: f64,
    /// One for each model, as they are booked.
    pub counts: Vec<UsageCall>,
    /// The date of the last dated row before it, of any kind.
    pub behind: Option<f64>,
    /// The date of the next dated row after it: neighbours in the file, not
    /// in time.
    pub next: Option<f64>,
    /// How long the processes of the count ran by then, in ms.
    pub running: Option<f64>,
}

/// A row that says a session was started, or something like it.
#[derive(Clone, Debug, PartialEq, Deserialize, TS)]
#[ts(export, export_to = "usage/", rename = "UsageFileStart")]
pub struct FileStart {
    pub at: Option<f64>,
    /// How, in the agent's own word; empty where it says none.
    pub name: String,
}

/// What the store holds of the session, all of one moment.
#[derive(Clone, Copy, Debug)]
pub struct Stored<'a> {
    pub session: &'a Session,
    pub held: &'a Held<'a>,
    /// All its remembered calls.
    pub calls: &'a [SessionCall],
    /// What the user decided to leave as it is.
    pub left: &'a [Left],
}

/// An excess that was offered before, and stays.
#[derive(Clone, Debug, PartialEq)]
pub struct Left {
    pub model: String,
    pub quarter: i64,
    pub tokens: TokenCounts,
}

/// Tokens counted twice: so much is to leave the bucket of this quarter hour
/// that has no mode and no price tier, where every build files totals.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub model: String,
    pub quarter: i64,
    pub tokens: TokenCounts,
    pub run: Run,
}

/// The calls that were counted twice.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "usage/", rename = "UsageRepairRun")]
pub struct Run {
    pub first_at: f64,
    pub last_at: f64,
    pub calls: usize,
}

/// More is booked than the totals explain, or may be, and it is not offered.
#[derive(Clone, Debug, PartialEq)]
pub struct Refused {
    /// None where it holds for the whole session.
    pub model: Option<String>,
    /// None where it holds for all of the model.
    pub quarter: Option<i64>,
    pub why: Why,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "usage/", rename = "UsageRepairWhy")]
pub enum Why {
    /// No file holds the last totals the store remembers.
    NotInFile,
    /// A total is lower than the one before it of its count: two processes
    /// counted side by side.
    TotalFell,
    /// A count of the model was running before the deck saw the session, or
    /// is too old, or stands in another session as well.
    NotFromItsStart,
    /// Of a call of the model it is not known what it spent, or on what.
    CallsUnknown,
    /// Somewhere less is booked than the totals should have, so something
    /// else happened to these figures.
    BookedTooLittle,
    /// No run of calls is the excess, or more than one is.
    NotOneRun,
    /// No total booked in the quarter hour was written by the process that
    /// made the run.
    NoTotal,
    /// A quarter hour of its calls has an excess of its own that is not
    /// offered.
    BesideAnother,
    /// A row of the file has no date.
    NoDate,
    /// Nothing follows the total yet: until the session is opened again it
    /// is not known when its process began.
    NoLaterRow,
    /// The file does not say how long its processes ran.
    NoRunningTime,
    /// Between two totals a session was started in an unknown way.
    UnknownStart,
    /// Between two totals not exactly one process started.
    NotOneStart,
    /// The process that started is not the one that wrote the total.
    AnotherProcess,
    /// A call was made before the process started.
    CallBeforeStart,
    /// All of the run may be a lost process's.
    MayBeLost,
    /// The total grew by less than its calls.
    GrewTooLittle,
    /// What is booked from totals does not hold the run in every kind.
    NotHeld,
}

/// What the check found in one session.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Checked {
    pub lines: Vec<Line>,
    pub refused: Vec<Refused>,
}

/// Look for double counts in a session, on the day of `now`. Of `files`, for
/// each model the first one is used that holds what the store remembers.
pub fn check(stored: &Stored<'_>, files: &[SessionFile], now: f64) -> Checked {
    let files: Vec<File> = files.iter().map(|file| File::of(stored.session, file)).filter(|file| file.gives(stored.held)).collect();
    let mut checked = Checked::default();
    if files.iter().any(File::fell) {
        checked.refused.push(Refused { model: None, quarter: None, why: Why::TotalFell });
        return checked;
    }
    let models: BTreeSet<&str> = files.iter().flat_map(|file| file.models(stored.held)).collect();
    if models.is_empty() && !stored.held.accounts.is_empty() {
        checked.refused.push(Refused { model: None, quarter: None, why: Why::NotInFile });
    }
    for model in models {
        let refused = |quarter, why| Refused { model: Some(model.to_owned()), quarter, why };
        match Books::of(stored, &files, model, now) {
            Err(why) => checked.refused.push(refused(None, why)),
            Ok(books) => {
                let (lines, not_offered) = books.lines();
                checked.lines.extend(lines);
                checked.refused.extend(not_offered.into_iter().map(|(quarter, why)| refused(Some(quarter), why)));
            }
        }
    }
    checked
}

fn quarter_of(at: f64) -> i64 {
    (at / BUCKET_MS).floor() as i64
}

/// The classes that are paid for. What is asked here can fall below nothing.
type Paid = [f64; 4];

fn each(of: impl Fn(usize) -> f64) -> Paid {
    [0, 1, 2, 3].map(of)
}

fn minus(a: Paid, b: Paid) -> Paid {
    each(|class| a[class] - b[class])
}

fn covers(a: Paid, b: Paid) -> bool {
    minus(a, b).iter().all(|class| *class >= 0.0)
}

/// Whether `held` has at least so much of every kind.
fn holds(held: &TokenCounts, wanted: &TokenCounts) -> bool {
    TOKEN_KINDS.iter().all(|kind| held.get(*kind).unwrap_or(0.0) >= wanted.get(*kind).unwrap_or(0.0))
}

/// How a row that names a start counts.
enum Started {
    Process,
    /// The same process goes on.
    Nothing,
    Unknown,
}

impl FileStart {
    fn started(&self) -> Started {
        match self.name.as_str() {
            "startup" | "resume" | "fork" | "clear" => Started::Process,
            "compact" | "" => Started::Nothing,
            _ => Started::Unknown,
        }
    }
}

/// One model's figure in a total.
struct Counted<'a> {
    model: String,
    tokens: Amount,
    call: &'a UsageCall,
}

struct Total<'a> {
    row: &'a FileTotal,
    counts: BTreeMap<Key, Counted<'a>>,
    /// The last one before it of its count.
    before: Option<usize>,
    /// It is not that one said once more, as an agent does when a session
    /// goes on. How long it ran may differ.
    is_new: bool,
}

/// A session's file, its totals under the keys the store has them by.
struct File<'a> {
    totals: Vec<Total<'a>>,
    /// Each with how many totals stand before it.
    starts: Vec<(usize, &'a FileStart)>,
}

impl<'a> File<'a> {
    fn of(session: &Session, file: &'a SessionFile) -> File<'a> {
        let mut read = File { totals: Vec::new(), starts: Vec::new() };
        for row in &file.rows {
            match row {
                FileRow::Start(start) => read.starts.push((read.totals.len(), start)),
                FileRow::Total(row) => {
                    let counted = |call: &'a UsageCall| {
                        let tokens = Amount::of(&call.tokens.counts());
                        (Key::of_total(&session.agent, &session.id, &call.id), Counted { model: call.booked_model(), tokens, call })
                    };
                    let counts: BTreeMap<Key, Counted> = row.counts.iter().map(counted).collect();
                    let before = read.totals.iter().rposition(|total| total.row.began == row.began);
                    let is_new = before.is_none_or(|before| {
                        let said = &read.totals[before].counts;
                        said.len() != counts.len() || counts.iter().any(|(key, count)| said.get(key).is_none_or(|said| said.call.tokens != count.call.tokens))
                    });
                    read.totals.push(Total { row, counts, before, is_new });
                }
            }
        }
        read
    }

    /// Whether it names every count the store remembers of the session.
    fn gives(&self, held: &Held<'_>) -> bool {
        held.accounts.keys().all(|key| self.totals.iter().any(|total| total.counts.contains_key(key)))
    }

    /// Whether any total, booked or not, is lower than the one before it of its
    /// count, or that one ran for longer: one process alone only adds.
    fn fell(&self) -> bool {
        self.totals.iter().any(|total| {
            let Some(before) = total.before.map(|before| &self.totals[before]) else { return false };
            let ran_longer = before.row.running.zip(total.row.running).is_some_and(|(before, now)| now < before);
            let lower = |(key, before): (&Key, &Counted)| total.counts.get(key).is_none_or(|now| before.tokens.above(&now.tokens));
            ran_longer || before.counts.iter().any(lower)
        })
    }

    /// Of the counts the store remembers. It knows no model of a total from
    /// before there were accounts: the file does.
    fn models(&self, held: &Held<'_>) -> Vec<&str> {
        let counts = self.totals.iter().flat_map(|total| &total.counts);
        counts.filter(|(key, _)| held.accounts.contains_key(key)).map(|(_, count)| count.model.as_str()).collect()
    }

    /// When each count of the model began.
    fn began(&self, model: &str) -> Vec<f64> {
        let of_it = |total: &&Total| total.counts.values().any(|count| count.model == model);
        self.totals.iter().filter(of_it).map(|total| total.row.began).collect()
    }

    /// Of each count of the model the store remembers, the last total that is
    /// the remembered one: those after it were not booked yet. None if one of
    /// them is not here, or cannot be read in the store.
    fn remembered(&self, held: &Held<'_>, model: &str) -> Option<BTreeMap<Key, usize>> {
        let mut last = BTreeMap::new();
        for (key, account) in held.accounts {
            if !self.totals.iter().any(|total| total.counts.get(key).is_some_and(|count| count.model == model)) {
                continue;
            }
            let Kept::Whole(tokens) = &account.last.as_ref()?.tokens else { return None };
            let known = Amount::of_total(tokens).paid();
            last.insert(*key, self.totals.iter().rposition(|total| total.counts.get(key).is_some_and(|count| count.tokens.paid() == known))?);
        }
        Some(last)
    }

    fn behind(&self, total: usize) -> Result<f64, Why> {
        self.totals[total].row.behind.ok_or(Why::NoDate)
    }

    /// Since the total before it of its count, or since the count began.
    fn since_its_last(&self, total: usize) -> Result<Stretch, Why> {
        let after = match self.totals[total].before {
            Some(before) => self.behind(before)?,
            None => self.totals[total].row.began,
        };
        Ok(Stretch { after, up_to: self.behind(total)? })
    }

    /// What the count `key` grew by since then.
    fn grew(&self, total: usize, key: &Key) -> Paid {
        let of = |total: &Total| total.counts.get(key).map(|count| count.tokens.paid()).unwrap_or_default();
        let before = self.totals[total].before.map(|before| of(&self.totals[before])).unwrap_or_default();
        minus(of(&self.totals[total]), before).map(|class| class.max(0.0))
    }

    /// The new total before it in the file, of any count.
    fn new_before(&self, total: usize) -> Option<usize> {
        self.totals[..total].iter().rposition(|total| total.is_new)
    }

    /// Since that one: what the process that wrote `total` may have spent.
    fn interval(&self, total: usize) -> Result<Stretch, Why> {
        let after = match self.new_before(total) {
            Some(before) => self.behind(before)?,
            None => self.totals[total].row.began,
        };
        Ok(Stretch { after, up_to: self.behind(total)? })
    }

    /// Between when and when the process began that wrote `total`: it wrote
    /// it after the row before and before the row behind, and says how long
    /// it ran. The time goes on in a total said once more, so it counts from
    /// the last one.
    fn span(&self, total: usize) -> Result<(f64, f64), Why> {
        let Total { row, before, .. } = &self.totals[total];
        let so_far = match before {
            Some(before) => self.totals[*before].row.running,
            None => Some(0.0),
        };
        let (Some(running), Some(so_far)) = (row.running, so_far) else { return Err(Why::NoRunningTime) };
        let ran = running - so_far;
        Ok((self.behind(total)? - ran, row.next.ok_or(Why::NoLaterRow)? - ran))
    }

    /// The start of the process that wrote `total`: a start is between two
    /// totals by its place in the file. That there is exactly one, and where
    /// the running time says, tells that no other process was lost beside it.
    fn start(&self, total: usize) -> Result<f64, Why> {
        let before = self.new_before(total);
        let mut found = Vec::new();
        for (totals_before, start) in &self.starts {
            if *totals_before > total || before.is_some_and(|before| *totals_before <= before) {
                continue;
            }
            let at = start.at.ok_or(Why::NoDate)?;
            match start.started() {
                Started::Process => found.push(at),
                Started::Nothing => {}
                Started::Unknown => return Err(Why::UnknownStart),
            }
        }
        let [at] = found[..] else { return Err(Why::NotOneStart) };
        let (from, to) = self.span(total)?;
        if at < from || at > to {
            return Err(Why::AnotherProcess);
        }
        Ok(at)
    }
}

/// The model's calls of one moment: a total read again took all of them for
/// held, or none.
struct Moment {
    at: f64,
    spent: Amount,
    calls: usize,
}

/// A quarter hour of the model.
#[derive(Default)]
struct Quarter<'a> {
    buckets: TokenCounts,
    /// The one without mode and tier.
    plain: Option<&'a Bucket>,
    calls: Amount,
    expected: Paid,
}

impl Quarter<'_> {
    /// What its buckets hold beside the calls: a call does not say in which
    /// of them it is. Below nothing where a bucket was lost, or a call's
    /// growth is booked in another quarter hour.
    fn beside_calls(&self) -> TokenCounts {
        let calls = self.calls.counts();
        let mut left = TokenCounts::default();
        for kind in TOKEN_KINDS {
            left.set(kind, Some(self.buckets.get(kind).unwrap_or(0.0) - calls.get(kind).unwrap_or(0.0)));
        }
        left
    }

    fn excess(&self) -> Paid {
        minus(minus(Amount::of(&self.buckets).paid(), self.calls.paid()), self.expected)
    }
}

/// A total of the model that added something, and was booked.
struct Added {
    /// In the file.
    position: usize,
    quarter: i64,
    /// What its count grew by beyond the calls since the last one of it. Below
    /// nothing if it lacks some of them: a process was lost.
    hidden: Paid,
}

/// A line that holds by itself, and the quarter hours of its whole run.
struct Proven {
    line: Line,
    quarters: BTreeSet<i64>,
}

/// What file and store say of one model.
struct Books<'a> {
    stored: &'a Stored<'a>,
    file: &'a File<'a>,
    model: &'a str,
    totals: Vec<Added>,
    moments: Vec<Moment>,
    quarters: BTreeMap<i64, Quarter<'a>>,
    /// What is booked beyond the totals and was not decided yet, where there
    /// is any.
    excess: BTreeMap<i64, Paid>,
}

impl<'a> Books<'a> {
    fn of(stored: &'a Stored<'a>, files: &'a [File<'a>], model: &'a str, now: f64) -> Result<Books<'a>, Why> {
        let held = stored.held;
        let (file, remembered) = files.iter().find_map(|file| Some((file, file.remembered(held, model)?))).ok_or(Why::NotInFile)?;
        let began = file.began(model);
        if began.iter().any(|began| !held.seen_from_its_start(*began, now)) {
            return Err(Why::NotFromItsStart);
        }
        let first = quarter_of(began.into_iter().fold(f64::INFINITY, f64::min));
        let mut books = Books { stored, file, model, totals: Vec::new(), moments: Vec::new(), quarters: BTreeMap::new(), excess: BTreeMap::new() };
        books.read_calls(first)?;
        books.read_buckets()?;
        books.read_totals(&remembered)?;
        books.set_against_each_other(first)?;
        Ok(books)
    }

    fn read_calls(&mut self, first: i64) -> Result<(), Why> {
        let mut moments: BTreeMap<(i64, u64), Moment> = BTreeMap::new();
        for call in self.stored.calls {
            let spent = match (&call.model, &call.tokens) {
                (Some(model), _) if model != self.model => continue,
                // Filed under no model it can be this one's.
                (None, Kept::Whole(_)) if quarter_of(call.at) < first => continue,
                (Some(_), Kept::Whole(tokens)) => Amount::of(tokens),
                (None, _) | (_, Kept::Unreadable) => return Err(Why::CallsUnknown),
            };
            let quarter = self.quarters.entry(quarter_of(call.at)).or_default();
            quarter.calls = quarter.calls.plus(&spent);
            // One that spent nothing would only make a second run of the same.
            if spent.billed() > 0.0 {
                let moment = moments.entry((quarter_of(call.at), call.at.to_bits())).or_insert(Moment { at: call.at, spent: Amount::default(), calls: 0 });
                moment.spent = moment.spent.plus(&spent);
                moment.calls += 1;
            }
        }
        self.moments = moments.into_values().collect();
        self.moments.sort_by(|a, b| a.at.total_cmp(&b.at));
        Ok(())
    }

    fn read_buckets(&mut self) -> Result<(), Why> {
        if self.stored.held.unreadable.iter().any(|slot| slot.model == self.model) {
            return Err(Why::BookedTooLittle);
        }
        for (slot, bucket) in self.stored.held.buckets.iter().filter(|(slot, _)| slot.model == self.model) {
            let quarter = self.quarters.entry(slot.quarter).or_default();
            quarter.buckets.add(&bucket.tokens);
            if slot.mode.is_empty() && slot.tier == 0 {
                quarter.plain = Some(bucket);
            }
        }
        Ok(())
    }

    /// What each total should have booked: what its count grew by, less the
    /// calls since the last one. Not those lost for the count, by the log the
    /// ledger books by: no total holds them.
    fn read_totals(&mut self, remembered: &BTreeMap<Key, usize>) -> Result<(), Why> {
        for (key, last) in remembered {
            for (position, total) in self.file.totals.iter().enumerate().take(last + 1) {
                let Some(count) = total.counts.get(key) else { continue };
                let since = self.file.since_its_last(position)?;
                let grew = self.file.grew(position, key);
                if grew == Paid::default() {
                    continue;
                }
                let lost = |at: f64| self.stored.held.runs.is_lost(total.row.began, at);
                let shown = self.spent(|moment| since.has(moment.at) && !lost(moment.at));
                let hidden = minus(grew, shown.paid());
                let expected = &mut self.quarters.entry(quarter_of(count.call.at)).or_default().expected;
                *expected = each(|class| expected[class] + hidden[class].max(0.0));
                self.totals.push(Added { position, quarter: quarter_of(count.call.at), hidden });
            }
        }
        Ok(())
    }

    fn set_against_each_other(&mut self, first: i64) -> Result<(), Why> {
        for (at, quarter) in &self.quarters {
            let left = self.stored.left.iter().filter(|left| left.model == self.model && left.quarter == *at);
            let excess = left.fold(quarter.excess(), |excess, left| minus(excess, Amount::of(&left.tokens).paid()));
            if !covers(excess, Paid::default()) {
                return Err(Why::BookedTooLittle);
            }
            // Before its first count a model has no totals, and of calls so
            // long ago some are forgotten.
            if *at >= first && excess != Paid::default() {
                self.excess.insert(*at, excess);
            }
        }
        Ok(())
    }

    fn spent(&self, which: impl Fn(&Moment) -> bool) -> Amount {
        self.moments.iter().filter(|moment| which(moment)).fold(Amount::default(), |sum, moment| sum.plus(&moment.spent))
    }

    /// The double counts, and why each other excess is not offered. Those
    /// that hold by themselves can still lean on a quarter hour whose excess
    /// nobody explains: they go until none does.
    fn lines(&self) -> (Vec<Line>, Vec<(i64, Why)>) {
        let (mut proven, mut refused) = (BTreeMap::new(), Vec::new());
        for (quarter, excess) in &self.excess {
            match self.prove(*quarter, excess) {
                Ok(line) => {
                    proven.insert(*quarter, line);
                }
                Err(why) => refused.push((*quarter, why)),
            }
        }
        loop {
            let unexplained = |quarter: &i64| self.excess.contains_key(quarter) && !proven.contains_key(quarter);
            let leaning = proven.iter().find(|(_, Proven { quarters, .. })| quarters.iter().any(unexplained)).map(|(quarter, _)| *quarter);
            let Some(quarter) = leaning else { break };
            proven.remove(&quarter);
            refused.push((quarter, Why::BesideAnother));
        }
        refused.sort();
        (proven.into_values().map(|proven| proven.line).collect(), refused)
    }

    fn prove(&self, quarter: i64, excess: &Paid) -> Result<Proven, Why> {
        let booked: Vec<&Added> = self.totals.iter().filter(|total| total.quarter == quarter).collect();
        let run = self.run_of(excess, &booked)?;
        let last_at = self.moments[run.end - 1].at;
        let mut its_total = None;
        for added in booked {
            if self.file.interval(added.position)?.has(last_at) {
                its_total = Some(added);
            }
        }
        let Added { position: total, hidden, .. } = *its_total.ok_or(Why::NoTotal)?;
        let start = self.its_process(total)?;
        let interval = self.file.interval(total)?;
        if self.stored.calls.iter().any(|call| interval.has(call.at) && call.at <= start) {
            return Err(Why::CallBeforeStart);
        }
        let lowered = self.surely_its_own(total, &run, &interval)?;
        if !covers(hidden, Paid::default()) {
            return Err(Why::GrewTooLittle);
        }
        let whole = self.sum(&run).counts();
        let held = &self.quarters[&quarter];
        if !holds(&held.beside_calls(), &whole) || !held.plain.is_some_and(|bucket| holds(&bucket.tokens, &whole)) {
            return Err(Why::NotHeld);
        }
        let calls = &self.moments[lowered.clone()];
        Ok(Proven {
            line: Line {
                model: self.model.to_owned(),
                quarter,
                tokens: self.sum(&lowered).counts(),
                run: Run { first_at: calls[0].at, last_at, calls: calls.iter().map(|moment| moment.calls).sum() },
            },
            quarters: self.moments[run].iter().map(|moment| quarter_of(moment.at)).collect(),
        })
    }

    fn sum(&self, run: &Range<usize>) -> Amount {
        self.moments[run.clone()].iter().fold(Amount::default(), |sum, moment| sum.plus(&moment.spent))
    }

    /// The one unbroken run of calls, from before the last total booked in
    /// the quarter hour, that is the excess in every class.
    fn run_of(&self, excess: &Paid, booked: &[&Added]) -> Result<Range<usize>, Why> {
        let mut up_to = f64::NEG_INFINITY;
        for total in booked {
            up_to = up_to.max(self.file.behind(total.position)?);
        }
        let mut runs = Vec::new();
        for first in 0..self.moments.len() {
            let mut sum = Amount::default();
            for (position, moment) in self.moments.iter().enumerate().skip(first).take_while(|(_, moment)| moment.at <= up_to) {
                sum = sum.plus(&moment.spent);
                if sum.paid() == *excess {
                    runs.push(first..position + 1);
                }
                if !covers(*excess, sum.paid()) {
                    break;
                }
            }
        }
        match &runs[..] {
            [run] => Ok(run.clone()),
            _ => Err(Why::NotOneRun),
        }
    }

    /// The start of the process that wrote `total`. It is asked of every new
    /// total before as well: an earlier process still open spends calls that
    /// are in no total of the others.
    fn its_process(&self, total: usize) -> Result<f64, Why> {
        for earlier in (0..total).filter(|earlier| self.file.totals[*earlier].is_new) {
            self.file.start(earlier)?;
        }
        self.file.start(total)
    }

    /// The part of the run its process surely made: what is dated later than
    /// it can have begun, and than the total before. A process whose start is
    /// in no row can have made the calls before, and nothing else counted
    /// those.
    fn surely_its_own(&self, total: usize, run: &Range<usize>, interval: &Stretch) -> Result<Range<usize>, Why> {
        let (_, begun) = self.file.span(total)?;
        let may_be_lost = |moment: &Moment| moment.at <= begun.max(interval.after);
        let beside = self.moments.iter().enumerate().any(|(position, moment)| interval.has(moment.at) && may_be_lost(moment) && !run.contains(&position));
        let lost = self.moments[run.clone()].iter().take_while(|moment| may_be_lost(moment)).count();
        if beside || lost == run.len() {
            return Err(Why::MayBeLost);
        }
        Ok(run.start + lost..run.end)
    }
}
