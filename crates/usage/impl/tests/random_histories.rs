//! Many random histories of one claude session, through the real store: its
//! running totals and calls, read in batches cut anywhere, by release
//! 0.38.9's own code, by today's, and by today's where no good copy of the
//! store can be made.
//!
//! After every batch of either build no call is lost: at least what the calls
//! read so far say is booked. And after every batch of today's no more is
//! booked than the files read so far say was spent, beside what 0.38.9 counted
//! twice. The rule has limits it is known to book too high beyond. A history
//! that may have met one is asked for lost calls alone from there on, and is
//! counted under the limit's number. That is told by what claude wrote and who
//! read it when, never by what today's build made of it, so that no fault
//! hides among them. Three limits need what does not happen here: a call in
//! two sessions (11), and a damaged row (some of 13, and 15).
//!
//! In some more histories claude's processes end right behind an answer: the
//! total holds it, is dated before it, and tells until when it was written.
//! In others every total also tells how long its processes ran and when the
//! last one started, and by when it was written as claude's plugin works it
//! out: there processes are killed often, wait long before they go on or end,
//! and what is booked is exact after every batch.
//!
//! What it counted is printed: run it with `--nocapture`.

mod support;

use std::collections::{BTreeMap, BTreeSet};
use std::time::Instant;

use keepdeck_usage::model::Tally;
use keepdeck_usage::UsageCall;
use support::files::*;
use support::App;

/// Histories of so many steps, the short ones first: what goes wrong is told
/// by one of the shortest that shows it.
const STEPS: std::ops::RangeInclusive<usize> = 4..=40;
/// How many of each length.
const EACH: u64 = 12;
/// How many more in which processes end behind an answer. Their numbers begin
/// at 500 of each thousand.
const ENDING: u64 = 3;
/// How many more in which totals tell of their processes. Their numbers begin
/// at 700 of each thousand.
const TELLING: u64 = 3;
/// Faults that random histories seldom show, and some that do: the number and
/// the steps of each, chosen in a model of this test.
const AIMED: [(u64, usize, &str); 12] = [
    (4_071, 4, "a late call is not set off"),
    (9_700, 9, "the age of a total is not asked"),
    (15_829, 10, "the age of a total is not asked"),
    (16_673, 11, "the age of a total is not asked"),
    (11_247, 9, "nothing is unexplained in amounts worked out anew"),
    (17_784, 12, "nothing is unexplained in amounts worked out anew"),
    (18_038, 13, "nothing is unexplained in amounts worked out anew"),
    (10_339, 9, "a total with the date of a call is relied on"),
    (10_853, 10, "a total with the date of a call is relied on"),
    (12_064, 10, "a total with the date of a call is relied on"),
    (24_560, 22, "a total is given the date of a line, not of its call"),
    (30_373, 25, "a total is given the date of a line, not of its call"),
];
/// More limited runs would need more copies than are kept from being made.
const LIMITED_RUNS: usize = 6;
const SECOND: u64 = 1_000;
const REMEMBERED: f64 = 90.0 * DAY;

/// SplitMix64: a history is told again by its number alone.
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut mixed = self.0;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        mixed ^ (mixed >> 31)
    }

    fn below(&mut self, end: usize) -> usize {
        (self.next() % end as u64) as usize
    }

    fn one_in(&mut self, times: usize) -> bool {
        self.below(times) == 0
    }

    fn tokens(&mut self) -> f64 {
        (1 + self.below(50)) as f64
    }
}

/// What can happen in a history beside calls, totals and restarts.
#[derive(Clone, Copy, Debug)]
struct Allows {
    older_build: bool,
    limited: bool,
    /// Calls that grow, also after a total that is dated later.
    growing: bool,
    lacking: bool,
    killed: bool,
    side_by_side: bool,
    more_counts: bool,
    ninety_days: bool,
    clock_set_back: bool,
}

/// What histories are about.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Any,
    /// Processes end behind an answer.
    Ending,
    /// One process at a time, each but the killed ones with a total that tells
    /// of it; today's build alone reads them.
    Telling,
}

impl Allows {
    fn only_growing() -> Allows {
        Allows {
            older_build: false,
            limited: false,
            growing: true,
            lacking: false,
            killed: false,
            side_by_side: false,
            more_counts: false,
            ninety_days: false,
            clock_set_back: false,
        }
    }

    fn any(random: &mut Random) -> Allows {
        Allows {
            older_build: random.one_in(2),
            limited: random.one_in(2),
            growing: random.one_in(3),
            lacking: random.one_in(5),
            killed: random.one_in(4),
            side_by_side: random.one_in(6),
            more_counts: random.one_in(3),
            ninety_days: random.one_in(4),
            clock_set_back: random.one_in(20),
        }
    }
}

/// How many tokens of each spend.
type Spends = BTreeMap<usize, f64>;

struct Spend {
    count: usize,
    /// Of its first line: the date it is remembered with.
    at: f64,
    tokens: f64,
    /// The file of its call; none shows what is hidden.
    file: Option<usize>,
}

struct Count {
    began: f64,
    /// Spent before the session was first seen.
    before: f64,
    /// Two processes went on with it at the same time.
    side_by_side: bool,
}

impl Count {
    fn is_from_its_start(&self) -> bool {
        self.began >= NINE
    }
}

/// A process of claude, and what it counts.
#[derive(Clone)]
struct Process {
    count: usize,
    held: Spends,
    begun: f64,
    /// The date of the row that says it started.
    started: f64,
}

/// A total claude wrote.
struct Total {
    count: usize,
    at: f64,
    held: Spends,
    figure: f64,
    ended: Option<Ended>,
    signs: Option<Signs>,
}

/// What a total tells of the process that wrote it.
#[derive(Clone, Copy)]
struct Signs {
    /// The earliest it can have been written: every pause between two
    /// processes makes that too early. Where it is before the total's own
    /// date, the latest.
    until: f64,
    /// The latest: the date of the next row, that of the next start.
    latest: f64,
    /// How long the processes of its count ran so far.
    running: f64,
    started: f64,
}

/// The answer a process ended behind, and by when its total was written.
#[derive(Clone, Copy)]
struct Ended {
    answer: usize,
    until: f64,
}

impl Total {
    /// Up to when what it holds is dated.
    fn holds_up_to(&self) -> f64 {
        self.ended.map_or(self.at, |ended| ended.until)
    }

    fn ended_behind(&self, spend: usize) -> bool {
        self.ended.is_some_and(|ended| ended.answer == spend)
    }
}

#[derive(Clone, Copy)]
enum Line {
    Call { spend: usize, at: f64, tokens: f64 },
    Total(usize),
}

/// One of claude's files: the root's, or a subagent's.
#[derive(Default)]
struct Written {
    lines: Vec<Line>,
    read: usize,
}

/// What claude does and writes.
struct Claude {
    /// Its totals tell of their processes.
    tells: bool,
    now: f64,
    counts: Vec<Count>,
    processes: Vec<Process>,
    spends: Vec<Spend>,
    totals: Vec<Total>,
    files: [Written; 2],
}

const ROOT: usize = 0;
const SUBAGENT: usize = 1;

impl Claude {
    fn new(random: &mut Random, tells: bool) -> Claude {
        let files = [Written::default(), Written::default()];
        let mut claude = Claude { tells, now: NINE, counts: Vec::new(), processes: Vec::new(), spends: Vec::new(), totals: Vec::new(), files };
        claude.starts_a_count(random);
        claude
    }

    /// No two things have one date.
    fn passes(&mut self, random: &mut Random) -> f64 {
        self.now += (SECOND + random.next() % (20 * 60 * SECOND)) as f64;
        self.now
    }

    /// Of a count from before the session was first seen, a total of then may
    /// be in the file.
    fn starts_a_count(&mut self, random: &mut Random) {
        let count = self.counts.len();
        let from_its_start = self.tells || !random.one_in(3);
        let before = if from_its_start { 0.0 } else { 10.0 * random.tokens() };
        let began = if from_its_start { self.passes(random) } else { NINE - (count + 2) as f64 * HOUR };
        self.counts.push(Count { began, before, side_by_side: false });
        self.processes.push(Process { count, held: Spends::new(), begun: began, started: began });
        if self.tells {
            self.starts(random, self.processes.len() - 1, began);
        }
        if !from_its_start && random.one_in(2) {
            self.writes_total(count, NINE - (count + 1) as f64 * MINUTE, Spends::new(), None, None);
        }
    }

    /// The row of the start of the process is written 1 to 14 seconds after it
    /// began, and nothing before that.
    fn starts(&mut self, random: &mut Random, process: usize, begun: f64) {
        self.now = begun + (SECOND + random.next() % (13 * SECOND)) as f64;
        let process = &mut self.processes[process];
        (process.begun, process.started) = (begun, self.now);
    }

    /// Of a total dated `at` that the process writes then. When the next row
    /// is written is not known yet: see [`Claude::goes_on_after`].
    fn signs(&self, process: usize, at: f64, written: f64) -> Option<Signs> {
        let Process { count, begun, started, .. } = self.processes[process];
        let so_far = self.last_total(count).and_then(|last| last.signs).map_or(0.0, |last| last.running);
        let running = so_far + written - begun;
        let earliest = self.counts[count].began + running;
        let until = if earliest >= at { earliest } else { f64::INFINITY };
        self.tells.then_some(Signs { until, latest: f64::INFINITY, running, started })
    }

    /// The process ends with a total of all, at once or after up to six hours
    /// in which it does nothing, and the next one goes on from it.
    fn leaves(&mut self, random: &mut Random, process: usize, at: f64) {
        let Process { count, held, .. } = self.processes[process].clone();
        if random.one_in(2) {
            self.now += (random.next() % (6 * 60 * 60 * SECOND)) as f64;
        }
        self.writes_total(count, at, held, None, self.signs(process, at, self.now + SECOND as f64 / 4.0));
        self.goes_on_after(random, process);
    }

    /// The next process begins 20 to 40 minutes later: longer than any answer
    /// a process ends behind takes. Its start is the next row after the total.
    fn goes_on_after(&mut self, random: &mut Random, process: usize) {
        self.now += (20 * 60 * SECOND) as f64;
        let begun = self.passes(random);
        self.starts(random, process, begun);
        let next = self.processes[process].started;
        let signs = self.totals.iter_mut().filter_map(|total| total.signs.as_mut());
        for signs in signs.filter(|signs| signs.latest == f64::INFINITY) {
            (signs.until, signs.latest) = (signs.until.min(next), next);
        }
    }

    /// Whether a call was made by a process that was killed, and a later
    /// total of its count lacks it.
    fn lost_a_call(&self) -> bool {
        let lacks = |total: &Total, spend: usize| total.count == self.spends[spend].count && total.at > self.spends[spend].at && !total.held.contains_key(&spend);
        let calls = (0..self.spends.len()).filter(|spend| self.spends[*spend].file.is_some());
        calls.into_iter().any(|spend| self.totals.iter().any(|total| lacks(total, spend) && !total.ended_behind(spend)))
    }

    fn writes_total(&mut self, count: usize, at: f64, held: Spends, ended: Option<Ended>, signs: Option<Signs>) {
        let figure = self.counts[count].before + held.values().sum::<f64>();
        self.files[ROOT].lines.push(Line::Total(self.totals.len()));
        self.totals.push(Total { count, at, held, figure, ended, signs });
    }

    /// The process ends: its last answer and its total, in either order. The
    /// total is dated before the answer it holds.
    fn ends(&mut self, random: &mut Random, process: usize, at: f64) -> usize {
        let (answer, tokens) = (self.spends.len(), random.tokens());
        let file = if random.one_in(4) { SUBAGENT } else { ROOT };
        let answered = self.passes(random);
        let Process { count, mut held, .. } = self.processes[process].clone();
        held.insert(answer, tokens);
        // Nothing else happens within a second.
        let ended = Some(Ended { answer, until: answered + SECOND as f64 / 2.0 });
        let signs = self.signs(process, at, answered + SECOND as f64 / 4.0);
        if random.one_in(2) {
            self.spends(process, tokens, Some(file), answered);
            self.writes_total(count, at, held, ended, signs);
        } else {
            self.writes_total(count, at, held, ended, signs);
            self.spends(process, tokens, Some(file), answered);
        }
        if self.tells {
            self.goes_on_after(random, process);
        }
        answer
    }

    /// What is dated then is over 90 days old.
    fn is_old(&self, at: f64) -> bool {
        at < self.now - REMEMBERED
    }

    fn last_total(&self, count: usize) -> Option<&Total> {
        self.totals.iter().rfind(|total| total.count == count)
    }

    fn spends(&mut self, process: usize, tokens: f64, file: Option<usize>, at: f64) {
        let (spend, count) = (self.spends.len(), self.processes[process].count);
        self.spends.push(Spend { count, at, tokens, file });
        self.processes[process].held.insert(spend, tokens);
        if let Some(file) = file {
            self.files[file].lines.push(Line::Call { spend, at, tokens });
        }
    }

    /// One more line of the last message of the process, that grew or not: a
    /// message goes on within the day, unless its process ended. Whether it
    /// grew behind a total dated later than its first line.
    fn restates(&mut self, process: usize, more: f64, at: f64) -> bool {
        let last = self.processes[process].held.keys().copied().rfind(|spend| self.spends[*spend].file.is_some());
        let last = last.filter(|spend| !self.tells || self.spends[*spend].at > self.processes[process].begun);
        let last = last.filter(|spend| at - self.spends[*spend].at <= DAY && !self.totals.iter().any(|total| total.ended_behind(*spend)));
        let Some((spend, file)) = last.and_then(|spend| Some((spend, self.spends[spend].file?))) else { return false };
        self.spends[spend].tokens += more;
        let Spend { tokens, count, at: first, .. } = self.spends[spend];
        self.processes[process].held.insert(spend, tokens);
        self.files[file].lines.push(Line::Call { spend, at, tokens });
        more > 0.0 && self.totals.iter().any(|total| total.count == count && total.at > first)
    }

    /// A total that rises but lacks the newest call, which the one before did
    /// not hold either. The process's next total holds it.
    fn writes_lacking_total(&mut self, process: usize, at: f64) -> bool {
        let Process { count, mut held, .. } = self.processes[process].clone();
        let Some(newest) = held.keys().copied().rfind(|spend| self.spends[*spend].file.is_some()) else { return false };
        held.remove(&newest);
        let last = self.last_total(count);
        let figure = self.counts[count].before + held.values().sum::<f64>();
        if last.is_some_and(|last| last.held.contains_key(&newest)) || figure <= last.map_or(0.0, |last| last.figure) {
            return false;
        }
        self.writes_total(count, at, held, None, None);
        true
    }

    /// Its next process goes on from the last total: what came after is in
    /// none.
    fn is_killed(&mut self, process: usize) {
        let count = self.processes[process].count;
        self.processes[process].held = self.last_total(count).map_or_else(Spends::new, |last| last.held.clone());
    }

    /// Some lines of both files, in either order.
    fn next_lines(&mut self, random: &mut Random, all: bool) -> Vec<Line> {
        let mut order = [ROOT, SUBAGENT];
        if random.one_in(2) {
            order.reverse();
        }
        let mut lines = Vec::new();
        for file in order {
            let file = &mut self.files[file];
            let left = file.lines.len() - file.read;
            let more = if all { left } else { random.below(left + 1) };
            lines.extend(&file.lines[file.read..file.read + more]);
            file.read += more;
        }
        lines
    }

    /// After a restart a file is read from its start, from somewhere, or on.
    fn read_again(&mut self, random: &mut Random) {
        for file in &mut self.files {
            file.read = match random.below(4) {
                0 => file.read,
                1 => random.below(file.read + 1),
                _ => 0,
            };
        }
    }

    fn reported(&self, line: Line) -> UsageCall {
        match line {
            Line::Call { spend, at, tokens } => spent(&format!("call {spend}"), at, tokens),
            Line::Total(total) => {
                let Total { count, at, figure, ended, signs, .. } = &self.totals[total];
                let began = self.counts[*count].began;
                let tally = match signs {
                    Some(Signs { until, latest, running, started }) => {
                        Tally { began, until: Some(*until), latest: Some(*latest), running: Some(*running), started: Some(*started) }
                    }
                    None => Tally { began, until: ended.map(|ended| ended.until), ..Tally::default() },
                };
                UsageCall { id: format!("total {began}"), tally: Some(tally), ..spent("", *at, *figure) }
            }
        }
    }
}

/// What is known of a spend from the lines read so far.
#[derive(Clone, Copy, Default)]
struct Known {
    /// By its call.
    shown: f64,
    /// By its call, on a line that was not too old when it was read.
    to_be_booked: f64,
    /// By any total.
    held: f64,
    /// By a total that can have booked something, and told of it first.
    booked_with_a_total: f64,
}

/// Whether today's build knows until when the last total that rose was written.
#[derive(Clone, Copy, Default, PartialEq)]
enum Until {
    /// Another build read it, or a run that ended and stores no accounts.
    #[default]
    Unknown,
    /// As long as this run goes on.
    InThisRun,
    Kept,
}

/// What today's build can know of a count, told by who read what.
#[derive(Default)]
struct Standing {
    /// It read a total that rose, and nothing since made it work the amounts
    /// out anew: the count has them.
    settled: bool,
    /// It read a total in a run that stores accounts, so it knows the model.
    named: bool,
    /// Another build, or a limited run, read the first one: when its base was
    /// is not known.
    without_base_date: bool,
    /// The last one that rose may have the date of a call read with it.
    dated_by_a_call: bool,
    /// 0.38.9 gave one a date that no call is remembered with.
    dated_by_no_call: bool,
    until: Until,
    /// What 0.38.9 counted twice of it.
    twice: f64,
    /// Limit 3: the amounts were worked out behind that, from a total that
    /// ended behind an answer. How much the next one may book again.
    behind_twice: f64,
    /// The totals its amounts may have been worked out from, and the limit
    /// that is met if they lack a call.
    worked_out_from: BTreeMap<usize, u8>,
}

/// A count, and what of it is in the batch that is read.
struct Reading {
    totals: Vec<usize>,
    /// Those read before.
    earlier: Vec<usize>,
    highest: f64,
    /// No total of it was read, and all its calls are known.
    from_its_calls: bool,
    /// Its amounts may be worked out anew.
    anew: bool,
    /// Or may not be there at all until one of its totals gives them.
    waits: bool,
}

/// Judges what is booked by what was read.
#[derive(Default)]
struct Judge {
    known: BTreeMap<usize, Known>,
    read: BTreeSet<usize>,
    standings: BTreeMap<usize, Standing>,
    /// What the older build counted twice.
    twice: f64,
    /// What today's did: an answer behind a total of which it does not know
    /// until when it was written.
    twice_by_ours: f64,
    /// More than that was booked, within limit 3.
    met_limit_3: bool,
    /// Today's build ran before.
    ours_ran: bool,
    /// Since then the older one booked, and raised a total from before the
    /// first sight.
    older_booked: bool,
    older_raised: bool,
    /// Since it last started, the store's accounts and its buckets may have
    /// come apart.
    apart: bool,
    /// The run that goes on stores no accounts.
    limited: bool,
    /// The limits met that book too high.
    met: BTreeSet<u8>,
    /// A total ended a waiting, or was read while it went on: limit 2.
    too_low: bool,
}

fn totals_in(lines: &[Line]) -> Vec<usize> {
    lines.iter().filter_map(|line| if let Line::Total(total) = line { Some(*total) } else { None }).collect()
}

impl Judge {
    /// All that the files read so far say was spent, each token once.
    fn spent(&self) -> f64 {
        self.known.values().map(|known| known.shown.max(known.held)).sum()
    }

    /// The most that may be booked beyond that, but for limit 3.
    fn twice(&self) -> f64 {
        self.twice + self.twice_by_ours
    }

    /// How much more limit 3 lets be booked.
    fn behind_twice(&self) -> f64 {
        self.standings.values().map(|standing| standing.behind_twice).sum()
    }

    /// What the calls read so far say: no build may lose any of it.
    fn least(&self) -> f64 {
        self.known.values().map(|known| known.to_be_booked).sum()
    }

    /// Lines were handed over, to either build.
    fn hands_over(&mut self, claude: &Claude, lines: &[Line]) {
        for line in lines {
            if let Line::Call { spend, at, tokens } = *line {
                let known = self.known.entry(spend).or_default();
                if !claude.is_old(at) {
                    known.to_be_booked = known.to_be_booked.max(tokens);
                }
            }
        }
    }

    fn shows(&mut self, line: Line) {
        if let Line::Call { spend, tokens, .. } = line {
            let known = self.known.entry(spend).or_default();
            known.shown = known.shown.max(tokens);
        }
    }

    /// A total was read. How much of what it holds nobody knew of.
    fn holds(&mut self, total: usize, held: &Spends, booked: bool) -> f64 {
        let mut news = 0.0;
        for (spend, tokens) in held {
            let known = self.known.entry(*spend).or_default();
            let new = (tokens - known.shown.max(known.held)).max(0.0);
            if booked && new > 0.0 {
                known.booked_with_a_total = *tokens;
            }
            known.held = known.held.max(*tokens);
            news += new;
        }
        self.read.insert(total);
        news
    }

    fn read_of(&self, claude: &Claude, count: usize) -> Vec<usize> {
        self.read.iter().copied().filter(|total| claude.totals[*total].count == count).collect()
    }

    fn highest_read(&self, claude: &Claude, count: usize) -> f64 {
        self.read_of(claude, count).into_iter().fold(0.0, |most, total| claude.totals[total].figure.max(most))
    }

    /// The older build answers for each line what it booked, so what it
    /// counts twice is seen at the line: a call of which a total had booked
    /// something, or a total that booked more than it tells of.
    fn older_read(&mut self, claude: &Claude, lines: &[Line], entries: &[OldEntry]) {
        self.older_booked |= !entries.is_empty();
        self.apart |= !entries.is_empty();
        let booked = |at: f64, of_a_total: bool| -> f64 {
            entries.iter().filter(|entry| entry.at == at && entry.of_a_total == of_a_total).map(|entry| entry.output).sum()
        };
        let mut latest = f64::NEG_INFINITY;
        for line in lines {
            match *line {
                Line::Call { spend, at, tokens } => {
                    latest = latest.max(at);
                    let known = self.known.entry(spend).or_default();
                    if booked(at, false) > 0.0 {
                        let twice = (known.booked_with_a_total.min(tokens) - known.shown).max(0.0);
                        self.twice += twice;
                        self.standings.entry(claude.spends[spend].count).or_default().twice += twice;
                    }
                    self.shows(*line);
                }
                Line::Total(total) => {
                    let Total { count, at, figure, .. } = claude.totals[total];
                    let rises = figure > self.highest_read(claude, count);
                    self.apart |= rises;
                    let standing = self.standings.entry(count).or_default();
                    standing.without_base_date |= !standing.named;
                    if latest > at {
                        standing.dated_by_a_call = true;
                        standing.dated_by_no_call |= !claude.spends.iter().any(|spend| spend.at == latest);
                    } else if rises {
                        standing.dated_by_a_call = false;
                    }
                    if rises {
                        standing.until = Until::Unknown;
                    }
                }
            }
        }
        for total in totals_in(lines) {
            let Total { count, at, held, figure, .. } = &claude.totals[total];
            self.older_raised |= *at <= NINE && *figure > self.highest_read(claude, *count);
            let booked = booked(*at, true);
            let news = self.holds(total, held, booked > 0.0);
            let twice = (booked - news).max(0.0);
            self.twice += twice;
            self.standings.entry(*count).or_default().twice += twice;
        }
    }

    fn ours_starts(&mut self, limited: bool) {
        if self.ours_ran && self.older_raised && !self.older_booked {
            self.met.insert(8);
        }
        (self.ours_ran, self.older_booked, self.older_raised) = (true, false, false);
        if self.apart {
            self.standings.values_mut().for_each(|standing| standing.settled = false);
        }
        for standing in self.standings.values_mut().filter(|standing| standing.until == Until::InThisRun) {
            standing.until = Until::Unknown;
        }
        (self.apart, self.limited) = (false, limited);
    }

    fn reading(&self, claude: &Claude, count: usize, totals: &[usize]) -> Reading {
        let totals = totals.iter().copied().filter(|total| claude.totals[*total].count == count).collect();
        let (earlier, highest) = (self.read_of(claude, count), self.highest_read(claude, count));
        let from_its_calls = claude.counts[count].is_from_its_start() && earlier.is_empty() && !claude.is_old(claude.counts[count].began);
        let new = Standing::default();
        let standing = self.standings.get(&count).unwrap_or(&new);
        let anew = !standing.settled && !from_its_calls;
        let last_is_old = earlier.iter().map(|total| &claude.totals[*total]).any(|total| total.figure == highest && claude.is_old(total.at));
        let waits = anew && (!standing.named || standing.dated_by_a_call || standing.dated_by_no_call || last_is_old);
        Reading { totals, earlier, highest, from_its_calls, anew, waits }
    }

    /// Today's build read `lines`: which limits that may have met.
    fn read(&mut self, claude: &Claude, lines: &[Line]) {
        let totals = totals_in(lines);
        let readings: Vec<Reading> = (0..claude.counts.len()).map(|count| self.reading(claude, count, &totals)).collect();
        for line in lines {
            let Line::Call { spend, tokens, .. } = *line else { continue };
            let known = self.known.entry(spend).or_default();
            if tokens > known.shown {
                let Spend { count, at, .. } = claude.spends[spend];
                let Reading { totals, earlier, waits, .. } = &readings[count];
                let late = earlier.iter().chain(totals).any(|total| claude.totals[*total].holds_up_to() >= at);
                let behind_its_total = earlier.iter().any(|total| claude.totals[*total].ended_behind(spend))
                    && !earlier.iter().any(|total| claude.totals[*total].at >= at);
                if let Some(standing) = self.standings.get_mut(&count).filter(|_| behind_its_total) {
                    if standing.until == Until::Unknown {
                        self.twice_by_ours += (known.booked_with_a_total.min(tokens) - known.shown).max(0.0);
                    }
                    // Such a run keeps the date the answer gives the total, but
                    // not that it is the total's.
                    standing.dated_by_a_call |= self.limited;
                }
                if *waits && known.booked_with_a_total > known.shown {
                    self.met.insert(6);
                }
                if late && claude.counts[count].side_by_side && !claude.counts[count].is_from_its_start() {
                    self.met.insert(9);
                }
                if late && known.shown > 0.0 && self.standings.get(&count).is_some_and(|standing| standing.without_base_date) {
                    self.met.insert(12);
                }
            }
            self.shows(*line);
        }
        for (count, reading) in readings.into_iter().enumerate() {
            self.amounts_of(claude, count, &reading);
            self.totals_of(claude, count, &reading, lines);
        }
        self.apart |= self.limited;
    }

    /// What the amounts of the count may be worked out from in this batch, and
    /// whether its totals hold what one of those lacks.
    fn amounts_of(&mut self, claude: &Claude, count: usize, reading: &Reading) {
        let Reading { totals, earlier, highest, anew, .. } = reading;
        let standing = self.standings.entry(count).or_default();
        if *anew {
            if claude.counts[count].side_by_side {
                self.met.insert(9);
            }
            if standing.dated_by_no_call {
                self.met.insert(10);
            }
            self.too_low |= standing.dated_by_a_call && !earlier.is_empty() && !totals.is_empty();
            let is_remembered = earlier.iter().any(|total| !claude.is_old(claude.totals[*total].at));
            for total in earlier.iter().chain(totals).filter(|total| claude.totals[**total].figure >= *highest) {
                standing.worked_out_from.entry(*total).or_insert(if is_remembered { 14 } else { 13 });
            }
            let remembered = earlier.iter().filter(|_| standing.until != Until::Unknown).find(|total| claude.totals[**total].figure == *highest);
            let ends_the_waiting = totals.iter().find(|total| claude.totals[**total].figure > *highest);
            let answers = remembered.into_iter().chain(ends_the_waiting).filter_map(|total| claude.totals[*total].ended);
            let most = answers.map(|ended| claude.spends[ended.answer].tokens).fold(0.0, f64::max);
            standing.behind_twice = standing.behind_twice.max(most.min(standing.twice));
        }
        for (from, limit) in &standing.worked_out_from {
            let from = &claude.totals[*from];
            for (spend, tokens) in totals.iter().flat_map(|later| &claude.totals[*later].held) {
                let held = from.held.get(spend).copied().unwrap_or(0.0);
                if claude.spends[*spend].at <= from.holds_up_to() && *tokens > held {
                    self.met.insert(if held > 0.0 { 12 } else { *limit });
                }
            }
        }
    }

    /// The totals of the count are read, in their order. The first one known
    /// of a count that began before the session was seen books nothing.
    fn totals_of(&mut self, claude: &Claude, count: usize, reading: &Reading, lines: &[Line]) {
        let (mut highest, mut is_known) = (reading.highest, reading.from_its_calls || !reading.earlier.is_empty());
        for total in &reading.totals {
            let Total { at, held, figure, ended, .. } = &claude.totals[*total];
            let rises = *figure > highest && !claude.is_old(*at);
            let has_its_answer = ended.is_some_and(|ended| self.known.get(&ended.answer).is_some_and(|known| known.shown > 0.0));
            self.holds(*total, held, is_known && rises && *at > NINE);
            (highest, is_known) = (highest.max(*figure), true);
            let standing = self.standings.entry(count).or_default();
            if rises {
                standing.settled = true;
                standing.dated_by_no_call = false;
                let date = if self.limited { *at } else { claude.totals[*total].holds_up_to() };
                standing.dated_by_a_call = lines.iter().any(|line| matches!(line, Line::Call { at: of_a_call, .. } if *of_a_call > date));
                standing.dated_by_a_call |= self.limited && has_its_answer;
                standing.until = if self.limited { Until::InThisRun } else { Until::Kept };
            }
            if self.limited {
                standing.without_base_date |= !standing.named;
            } else {
                standing.named = true;
            }
        }
    }
}

/// Who runs on the store.
enum Runs {
    Older(Box<Older>),
    Ours(App),
}

struct History {
    random: Random,
    allows: Allows,
    kind: Kind,
    files: Files,
    claude: Claude,
    judge: Judge,
    limited_runs: usize,
    /// Nothing happened yet that lets a figure be too low for a while: with
    /// one count, seen from its start, all that is read is booked.
    exact: bool,
    /// What happened, for whoever has to find out why.
    told: Vec<String>,
}

/// What became of a history.
struct Lived {
    met: BTreeSet<u8>,
    too_low: bool,
    met_limit_3: bool,
    twice_by_ours: f64,
    exact: bool,
    judged: usize,
    lost_a_call: bool,
}

/// What must not be, and all that happened up to it.
struct Red {
    number: u64,
    steps: usize,
    why: String,
    told: Vec<String>,
}

impl History {
    fn new(number: u64, steps: usize, kind: Kind) -> History {
        let mut random = Random(number);
        let allows = if kind == Kind::Telling { Allows::only_growing() } else { Allows::any(&mut random) };
        let files = Files::new();
        if allows.older_build {
            // It was there the day before: a total from before the store was
            // made is told by nothing in it.
            files.older(NINE - DAY, Vec::new());
        }
        let claude = Claude::new(&mut random, kind == Kind::Telling);
        let exact = claude.counts[0].is_from_its_start();
        let first = format!("history {number} of {steps} steps: {allows:?}, began {}, {} before", claude.counts[0].began - NINE, claude.counts[0].before);
        let told = vec![first];
        History { random, allows, kind, files, claude, judge: Judge::default(), limited_runs: 0, exact, told }
    }

    fn tells(&mut self, what: String) {
        self.told.push(format!("{:>9} {what}", self.claude.now - NINE));
    }

    /// The next to start; only a store that is there can be left as it is.
    async fn starts(&mut self, first: bool, ours: bool) -> Runs {
        if !ours && self.allows.older_build && self.random.one_in(2) {
            self.tells("0.38.9 starts".into());
            self.exact = false;
            return Runs::Older(Box::new(self.files.older_starts(self.claude.now)));
        }
        let limited = !first && self.allows.limited && self.limited_runs < LIMITED_RUNS && self.random.one_in(2);
        self.limited_runs += usize::from(limited);
        if self.judge.met.is_empty() {
            self.judge.ours_starts(limited);
        }
        self.tells(format!("today's starts, limited: {limited}"));
        Runs::Ours(if limited { self.files.limited().await } else { self.files.ours().await })
    }

    /// It ends with nothing left to do, or is killed between two batches.
    async fn restarts(&mut self, runs: Runs, ours: bool) -> Runs {
        match runs {
            Runs::Ours(app) if self.random.one_in(2) => app.ends().await,
            Runs::Ours(_) | Runs::Older(_) => {}
        }
        self.claude.read_again(&mut self.random);
        self.starts(false, ours).await
    }

    /// Whether all that was booked could be judged; what is wrong with it, if
    /// something is.
    async fn reads(&mut self, runs: &mut Runs, all: bool) -> Result<bool, &'static str> {
        self.claude.passes(&mut self.random);
        let lines = self.claude.next_lines(&mut self.random, all);
        if lines.is_empty() {
            return Ok(false);
        }
        let calls: Vec<UsageCall> = lines.iter().map(|line| self.claude.reported(*line)).collect();
        let said: Vec<String> = calls.iter().map(|call| format!("{} of {} at {}", call.id, call.tokens.output, call.at - NINE)).collect();
        let before = self.files.booked("s");
        let within_limits = self.judge.met.is_empty();
        self.judge.hands_over(&self.claude, &lines);
        match runs {
            Runs::Older(older) => {
                let entries = older.books("s", self.claude.now, &calls);
                if within_limits {
                    self.judge.older_read(&self.claude, &lines, &entries);
                }
            }
            Runs::Ours(app) => {
                app.reported("s", self.claude.now, calls).await;
                if within_limits {
                    self.judge.read(&self.claude, &lines);
                }
            }
        }
        let (booked, least, spent, twice) = (self.files.booked("s"), self.judge.least(), self.judge.spent(), self.judge.twice());
        self.tells(format!("read {}: booked {before} -> {booked}; calls {least}, spent {spent}, twice {twice}", said.join(", ")));
        if booked < least {
            return Err("a call is lost");
        }
        if matches!(runs, Runs::Older(_)) || !self.judge.met.is_empty() {
            return Ok(false);
        }
        if booked > spent + twice + self.judge.behind_twice() {
            return Err("too high");
        }
        self.judge.met_limit_3 |= booked > spent + twice;
        if self.exact && !self.judge.too_low && booked != spent + twice {
            return Err("not exact");
        }
        Ok(true)
    }

    /// Its steps, and in the end all of it read, by today's build. How many
    /// batches could be judged.
    async fn goes_through(&mut self, steps: usize) -> Result<usize, &'static str> {
        let mut runs = self.starts(true, false).await;
        let mut judged = 0;
        for _ in 0..steps {
            match self.random.below(20) {
                what @ 0..=11 => self.goes_on(what),
                12 => runs = self.restarts(runs, false).await,
                13 => runs = self.happens(runs).await,
                _ => judged += usize::from(self.reads(&mut runs, false).await?),
            }
        }
        if let Runs::Older(_) = runs {
            runs = self.restarts(runs, true).await;
        }
        judged += usize::from(self.reads(&mut runs, true).await?);
        Ok(judged)
    }

    /// What claude does next, beside reading and restarts.
    fn goes_on(&mut self, what: usize) {
        let at = self.claude.passes(&mut self.random);
        let process = self.random.below(self.claude.processes.len());
        let count = self.claude.processes[process].count;
        let tokens = self.random.tokens();
        let telling = self.kind == Kind::Telling;
        let told = match what {
            0..=4 => {
                let file = if self.random.one_in(4) { SUBAGENT } else { ROOT };
                self.claude.spends(process, tokens, Some(file), at);
                format!("count {count}: call {} of {tokens} in file {file}", self.claude.spends.len() - 1)
            }
            5 | 6 => {
                self.claude.spends(process, tokens, None, at);
                format!("count {count}: {tokens} hidden")
            }
            // Killed before its first total, the next one begins a new count.
            7 if telling && (self.claude.last_total(count).is_none() || self.random.one_in(8)) => {
                self.claude.processes.clear();
                self.claude.starts_a_count(&mut self.random);
                format!("count {count}: killed, and a new count began {}", self.claude.counts[count + 1].began - NINE)
            }
            7 if telling => {
                self.claude.is_killed(process);
                self.claude.goes_on_after(&mut self.random, process);
                format!("count {count}: killed, the next one began {}", self.claude.processes[process].begun - NINE)
            }
            7..=9 if self.kind != Kind::Any && self.random.one_in(2) => {
                let answer = self.claude.ends(&mut self.random, process, at);
                format!("count {count}: ends with a total that holds call {answer}, dated {}", at - NINE)
            }
            8 | 9 if telling => {
                if self.claude.processes[process].held.is_empty() {
                    return;
                }
                self.claude.leaves(&mut self.random, process, at);
                format!("count {count}: total of all, the next one began {}", self.claude.processes[process].begun - NINE)
            }
            7..=9 => {
                let held = self.claude.processes[process].held.clone();
                if held.is_empty() && self.claude.counts[count].before == 0.0 {
                    return;
                }
                self.claude.writes_total(count, at, held, None, None);
                format!("count {count}: total of all")
            }
            10 => {
                let more = if self.allows.growing && self.random.one_in(2) { tokens } else { 0.0 };
                let late = self.claude.restates(process, more, at);
                self.exact &= !late;
                format!("count {count}: its last message once more, {more} added")
            }
            _ if telling => {
                if self.claude.last_total(count).is_none() {
                    return;
                }
                self.claude.is_killed(process);
                self.claude.goes_on_after(&mut self.random, process);
                let at = self.claude.passes(&mut self.random);
                self.claude.leaves(&mut self.random, process, at);
                format!("count {count}: killed, and the next one spent nothing: the same total, dated {}", at - NINE)
            }
            _ => {
                let Some(held) = self.claude.last_total(count).map(|last| last.held.clone()) else { return };
                self.claude.writes_total(count, at, held, None, None);
                format!("count {count}: its last total once more")
            }
        };
        self.tells(told);
    }

    /// What seldom happens, if this history allows it.
    async fn happens(&mut self, runs: Runs) -> Runs {
        let at = self.claude.passes(&mut self.random);
        let process = self.random.below(self.claude.processes.len());
        let count = self.claude.processes[process].count;
        match self.random.below(6) {
            0 if self.allows.lacking && self.claude.writes_lacking_total(process, at) => {
                self.exact = false;
                self.tells(format!("count {count}: a total without its newest call"));
            }
            1 if self.allows.killed => {
                self.claude.is_killed(process);
                self.exact = false;
                self.tells(format!("count {count}: killed"));
            }
            2 if self.allows.side_by_side && self.claude.processes.len() < 4 => {
                let held = self.claude.last_total(count).map_or_else(Spends::new, |last| last.held.clone());
                self.claude.processes.push(Process { count, held, begun: at, started: at });
                self.claude.counts[count].side_by_side = true;
                self.exact = false;
                self.tells(format!("count {count}: a second process goes on with its last total"));
            }
            3 if self.allows.more_counts && self.claude.counts.len() < 3 => {
                // The one before is over, or they overlap.
                let over = self.random.one_in(2);
                if over {
                    self.claude.processes.clear();
                }
                self.claude.starts_a_count(&mut self.random);
                self.exact = false;
                let Count { began, before, .. } = &self.claude.counts[self.claude.counts.len() - 1];
                let told = format!("one more count, began {}, {before} before; the others over: {over}", began - NINE);
                self.tells(told);
            }
            4 if self.allows.ninety_days => {
                self.allows.ninety_days = false;
                self.exact = false;
                self.claude.now += 95.0 * DAY;
                self.tells("95 days pass".into());
                return self.restarts(runs, false).await;
            }
            5 if self.allows.clock_set_back && self.judge.met.is_empty() => {
                self.tells("the clock is set back".into());
                self.judge.met.insert(if self.allows.older_build { 7 } else { 5 });
            }
            _ => {}
        }
        runs
    }
}

async fn lived(number: u64, steps: usize, kind: Kind) -> Result<Lived, Red> {
    let mut history = History::new(number, steps, kind);
    match history.goes_through(steps).await {
        Ok(judged) => {
            let History { judge: Judge { met, too_low, met_limit_3, twice_by_ours, .. }, exact, claude, .. } = history;
            Ok(Lived { lost_a_call: claude.lost_a_call(), exact: exact && !too_low && met.is_empty(), met, too_low, met_limit_3, twice_by_ours, judged })
        }
        Err(why) => Err(Red { number, steps, why: why.into(), told: history.told }),
    }
}

/// The shortest whole, and how to have each of the others again. One that
/// only met a limit has nothing to tell.
fn told(mut reds: Vec<Red>) -> String {
    reds.sort_by_key(|red| (red.told.is_empty(), red.told.len()));
    let Some((shortest, others)) = reds.split_first() else { return String::new() };
    let others: Vec<String> = others.iter().map(|red| format!("({}, {}) {}", red.number, red.steps, red.why)).collect();
    format!("{} red. The shortest, {}:\n{}\nthe others, by number and steps: {}", others.len() + 1, shortest.why, shortest.told.join("\n"), others.join("; "))
}

/// `each` histories of every length, numbered from `first` of each thousand:
/// says what they met, and adds the red ones to `reds`.
async fn live(each: u64, first: u64, kind: Kind, mut reds: Vec<Red>) {
    let started = Instant::now();
    let (mut histories, mut whole, mut exact, mut judged, mut lost_a_call) = (0, 0, 0, 0, 0);
    let mut twice_by_ours = Vec::new();
    // Limit 2 books too low, and limit 3 has a bound: such histories are
    // judged on.
    let mut met: BTreeMap<u8, usize> = [2, 3, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15].map(|limit| (limit, 0)).into();
    for (steps, nth) in STEPS.flat_map(|steps| (0..each).map(move |nth| (steps, nth))) {
        histories += 1;
        match lived(steps as u64 * 1_000 + first + nth, steps, kind).await {
            Ok(lived) => {
                whole += usize::from(lived.met.is_empty());
                exact += usize::from(lived.exact);
                judged += lived.judged;
                lost_a_call += usize::from(lived.lost_a_call);
                for limit in lived.met.into_iter().chain(lived.too_low.then_some(2)).chain(lived.met_limit_3.then_some(3)) {
                    *met.entry(limit).or_default() += 1;
                }
                twice_by_ours.extend(Some(lived.twice_by_ours).filter(|twice| *twice > 0.0));
            }
            Err(red) => reds.push(red),
        }
    }
    println!("{histories} histories in {} ms: {whole} judged to their end, {exact} of them exact; {judged} batches", started.elapsed().as_millis());
    println!("a total lacks the call of a killed process: {lost_a_call} histories");
    println!("until not known, so the answer counted twice: {} histories, by {twice_by_ours:?}", twice_by_ours.len());
    for (limit, times) in met {
        println!("limit {limit}: met in {times}, {:.1}%", 100.0 * times as f64 / histories as f64);
    }
    assert!(reds.is_empty(), "{}", told(reds));
    assert!(whole > 0 && exact > 0, "{whole} {exact}");
    assert!(kind != Kind::Telling || exact == histories && lost_a_call > 0, "{exact} of {histories} exact, {lost_a_call} lost a call");
}

#[tokio::test(start_paused = true)]
async fn no_random_history_books_more_than_was_spent_or_loses_a_call() {
    let mut reds = Vec::new();
    for (number, steps, fault) in AIMED {
        match lived(number, steps, Kind::Any).await {
            Ok(lived) if lived.met.is_empty() => {}
            Ok(lived) => reds.push(Red { number, steps, why: format!("it met the limits {:?} and cannot show that {fault}", lived.met), told: Vec::new() }),
            Err(red) => reds.push(Red { why: format!("{}; chosen to show that {fault}", red.why), ..red }),
        }
    }
    live(EACH, 0, Kind::Any, reds).await;
}

#[tokio::test(start_paused = true)]
async fn nor_does_one_whose_processes_end_behind_an_answer() {
    live(ENDING, 500, Kind::Ending, Vec::new()).await;
}

#[tokio::test(start_paused = true)]
async fn what_a_killed_process_spent_is_booked_beside_later_totals() {
    live(TELLING, 700, Kind::Telling, Vec::new()).await;
}
