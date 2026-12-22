//! Many random histories of one claude session, through the real store: its
//! running totals and calls, read in batches cut anywhere, by release
//! 0.38.9's own code, by today's, and by today's where no good copy of the
//! store can be made.
//!
//! After every batch of today's build no more is booked than the files read
//! so far say was spent, beside what 0.38.9 counted twice. The rule has
//! limits it is known to book too high beyond. A history that meets one is
//! left out from there on and counted under the limit's number, told by what
//! HAPPENED and never by what was booked, so that no fault hides among them.
//! Three of them need what does not happen here: a call in two sessions (11),
//! and a damaged row (some of 13, and 15).

mod support;

use std::collections::{BTreeMap, BTreeSet};
use std::time::Instant;

use keepdeck_usage::domain::booking::account::Account;
use keepdeck_usage::domain::booking::Kept;
use keepdeck_usage::UsageCall;
use support::files::*;
use support::{session, App};

/// Histories of so many steps, the short ones first: what goes wrong is told
/// by one of the shortest that shows it.
const STEPS: std::ops::RangeInclusive<usize> = 4..=40;
/// How many of each length.
const EACH: u64 = 12;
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

impl Allows {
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
}

/// A total claude wrote.
struct Total {
    count: usize,
    at: f64,
    held: Spends,
    figure: f64,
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
    fn new(random: &mut Random) -> Claude {
        let files = [Written::default(), Written::default()];
        let mut claude = Claude { now: NINE, counts: Vec::new(), processes: Vec::new(), spends: Vec::new(), totals: Vec::new(), files };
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
        let from_its_start = !random.one_in(3);
        let before = if from_its_start { 0.0 } else { 10.0 * random.tokens() };
        let began = if from_its_start { self.passes(random) } else { NINE - (count + 2) as f64 * HOUR };
        self.counts.push(Count { began, before, side_by_side: false });
        self.processes.push(Process { count, held: Spends::new() });
        if !from_its_start && random.one_in(2) {
            self.writes_total(count, NINE - (count + 1) as f64 * MINUTE, Spends::new());
        }
    }

    fn writes_total(&mut self, count: usize, at: f64, held: Spends) {
        let figure = self.counts[count].before + held.values().sum::<f64>();
        self.files[ROOT].lines.push(Line::Total(self.totals.len()));
        self.totals.push(Total { count, at, held, figure });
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

    /// One more line of the last message of the process, that grew or not.
    /// Whether it grew behind a total dated later than its first line.
    fn restates(&mut self, process: usize, more: f64, at: f64) -> bool {
        let last = self.processes[process].held.keys().copied().rfind(|spend| self.spends[*spend].file.is_some());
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
        let Process { count, mut held } = self.processes[process].clone();
        let Some(newest) = held.keys().copied().rfind(|spend| self.spends[*spend].file.is_some()) else { return false };
        held.remove(&newest);
        let last = self.last_total(count);
        let figure = self.counts[count].before + held.values().sum::<f64>();
        if last.is_some_and(|last| last.held.contains_key(&newest)) || figure <= last.map_or(0.0, |last| last.figure) {
            return false;
        }
        self.writes_total(count, at, held);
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
                let Total { count, at, figure, .. } = &self.totals[total];
                let began = self.counts[*count].began;
                let tally = Some(keepdeck_usage::model::Tally { began });
                UsageCall { id: format!("total {began}"), tally, ..spent("", *at, *figure) }
            }
        }
    }
}

/// What is known of a spend from the lines read so far.
#[derive(Clone, Copy, Default)]
struct Known {
    /// By its call.
    shown: f64,
    /// By any total.
    held: f64,
    /// By a total that booked something, and told of it first.
    booked_with_a_total: f64,
}

/// Judges what is booked by what was read.
#[derive(Default)]
struct Judge {
    known: BTreeMap<usize, Known>,
    read: BTreeSet<usize>,
    /// The totals each count's amounts may have been worked out from, and the
    /// limit that is met if they lack a call.
    worked_out_from: BTreeMap<usize, (Vec<usize>, u8)>,
    /// What the older build counted twice.
    twice: f64,
    /// Dates that build gave a total, and no call is remembered with.
    dates_of_no_call: BTreeSet<u64>,
    /// Today's build ran before.
    ours_ran: bool,
    /// Since then the older one booked, and raised a total from before the
    /// first sight.
    older_booked: bool,
    older_raised: bool,
    /// The limits met that book too high.
    met: BTreeSet<u8>,
    /// A total ended a waiting, or was read while it went on: limit 2.
    too_low: bool,
}

fn waits(account: Option<&Account>) -> bool {
    account.is_none_or(|account| account.amounts.is_none() || account.model.is_none())
}

fn totals_in(lines: &[Line]) -> Vec<usize> {
    lines.iter().filter_map(|line| if let Line::Total(total) = line { Some(*total) } else { None }).collect()
}

impl Judge {
    /// All that the files read so far say was spent, each token once.
    fn spent(&self) -> f64 {
        self.known.values().map(|known| known.shown.max(known.held)).sum()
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

    fn highest_read(&self, claude: &Claude, count: usize) -> f64 {
        self.read.iter().map(|total| &claude.totals[*total]).filter(|total| total.count == count).fold(0.0, |most, total| total.figure.max(most))
    }

    /// The older build answers for each line what it booked, so what it
    /// counts twice is seen at the line: a call of which a total had booked
    /// something, or a total that booked more than it tells of.
    fn older_read(&mut self, claude: &Claude, lines: &[Line], entries: &[OldEntry]) {
        self.older_booked |= !entries.is_empty();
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
                        self.twice += (known.booked_with_a_total.min(tokens) - known.shown).max(0.0);
                    }
                    self.shows(*line);
                }
                Line::Total(total) if latest > claude.totals[total].at && !claude.spends.iter().any(|spend| spend.at == latest) => {
                    self.dates_of_no_call.insert(latest.to_bits());
                }
                Line::Total(_) => {}
            }
        }
        for total in totals_in(lines) {
            let Total { count, at, held, figure } = &claude.totals[total];
            self.older_raised |= *at <= NINE && *figure > self.highest_read(claude, *count);
            let booked = booked(*at, true);
            let news = self.holds(total, held, booked > 0.0);
            self.twice += (booked - news).max(0.0);
        }
    }

    fn ours_starts(&mut self) {
        if self.ours_ran && self.older_raised && !self.older_booked {
            self.met.insert(8);
        }
        (self.ours_ran, self.older_booked, self.older_raised) = (true, false, false);
    }

    /// Today's build read `lines`: which limits that met, by how the accounts
    /// stood ahead of it and behind it. `booked` is whether it booked at all.
    fn read(&mut self, claude: &Claude, lines: &[Line], stood: &[Account], stand: &[Account], booked: bool) {
        let of = |accounts: &'_ [Account], count: usize| accounts.iter().find(|account| account.began == claude.counts[count].began).cloned();
        let totals = totals_in(lines);
        let of_count = |count: usize| totals.iter().copied().filter(|total| claude.totals[*total].count == count).collect::<Vec<_>>();
        for line in lines {
            let Line::Call { spend, tokens, .. } = *line else { continue };
            let known = self.known.entry(spend).or_default();
            if tokens > known.shown {
                let Spend { count, at, .. } = claude.spends[spend];
                let (before, after) = (of(stood, count), of(stand, count));
                let waited = waits(before.as_ref()) && (waits(after.as_ref()) || !of_count(count).is_empty());
                if waited && known.booked_with_a_total > known.shown {
                    self.met.insert(6);
                }
                let from_before_the_base = before.and_then(|account| account.base_at).is_some_and(|base| at <= base);
                if claude.counts[count].side_by_side && from_before_the_base {
                    self.met.insert(9);
                }
            }
            self.shows(*line);
        }
        for count in 0..claude.counts.len() {
            let totals = of_count(count);
            let may_book = self.amounts_of(claude, count, &totals, of(stood, count), of(stand, count));
            for total in totals {
                self.holds(total, &claude.totals[total].held, booked && may_book);
            }
        }
    }

    /// What the amounts of the count were worked out from, if they were in
    /// this batch, and whether its totals hold what that one lacks. Answers
    /// whether one of them may have booked something: the one that ends a
    /// waiting does not, nor does any while it goes on.
    fn amounts_of(&mut self, claude: &Claude, count: usize, totals: &[usize], stood: Option<Account>, stands: Option<Account>) -> bool {
        let mut may_book = true;
        let too_old = |at: f64| at < claude.now - REMEMBERED;
        let Count { began, side_by_side, .. } = claude.counts[count];
        let last = stood.as_ref().and_then(|account| account.last.clone());
        let from_its_calls = last.is_none() && claude.counts[count].is_from_its_start() && !too_old(began);
        if waits(stood.as_ref()) && !from_its_calls {
            let dated = |at: f64| claude.spends.iter().any(|spend| spend.file.is_some() && spend.at == at);
            let remembered = last.as_ref().filter(|last| !too_old(last.at) && !dated(last.at));
            self.too_low |= last.is_some() && remembered.is_none() && !totals.is_empty();
            may_book = remembered.is_some() || (!waits(stands.as_ref()) && totals.len() > 1);
            if !waits(stands.as_ref()) {
                let from = match remembered.map(|last| &last.tokens) {
                    Some(Kept::Whole(tokens)) => {
                        let is_it = |total: &&usize| claude.totals[**total].count == count && Some(claude.totals[**total].figure) == tokens.output;
                        self.read.iter().filter(is_it).copied().collect()
                    }
                    Some(Kept::Unreadable) | None => totals.to_vec(),
                };
                self.worked_out_from.insert(count, (from, if last.is_none() { 13 } else { 14 }));
                if side_by_side {
                    self.met.insert(9);
                }
                if last.is_some_and(|last| self.dates_of_no_call.contains(&last.at.to_bits())) {
                    self.met.insert(10);
                }
            }
        }
        let Some((from, limit)) = self.worked_out_from.get(&count) else { return may_book };
        for (from, later) in from.iter().flat_map(|from| totals.iter().map(move |later| (&claude.totals[*from], &claude.totals[*later]))) {
            for (spend, tokens) in &later.held {
                let held = from.held.get(spend).copied().unwrap_or(0.0);
                if claude.spends[*spend].at <= from.at && *tokens > held {
                    self.met.insert(if held > 0.0 { 12 } else { *limit });
                }
            }
        }
        may_book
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
#[derive(Default)]
struct Ended {
    met: BTreeSet<u8>,
    too_low: bool,
    exact: bool,
    judged: usize,
}

fn accounts(app: &App) -> Vec<Account> {
    let state = app.state();
    let held = state.contents().and_then(|contents| contents.sessions.get(&session("s")));
    held.map_or_else(Vec::new, |held| held.accounts.values().cloned().collect())
}

impl History {
    fn new(number: u64) -> History {
        let mut random = Random(number);
        let allows = Allows::any(&mut random);
        let claude = Claude::new(&mut random);
        let exact = claude.counts[0].is_from_its_start();
        let told = vec![format!("{allows:?}, began {}, {} before", claude.counts[0].began - NINE, claude.counts[0].before)];
        History { random, allows, files: Files::new(), claude, judge: Judge::default(), limited_runs: 0, exact, told }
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
        self.judge.ours_starts();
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

    async fn reads(&mut self, runs: &mut Runs, all: bool) -> bool {
        self.claude.passes(&mut self.random);
        let lines = self.claude.next_lines(&mut self.random, all);
        if lines.is_empty() {
            return false;
        }
        let calls: Vec<UsageCall> = lines.iter().map(|line| self.claude.reported(*line)).collect();
        let said: Vec<String> = calls.iter().map(|call| format!("{} of {} at {}", call.id, call.tokens.output, call.at - NINE)).collect();
        let before = self.files.booked("s");
        match runs {
            Runs::Older(older) => {
                let entries = older.books("s", self.claude.now, &calls);
                self.judge.older_read(&self.claude, &lines, &entries);
            }
            Runs::Ours(app) => {
                let stood = accounts(app);
                app.reported("s", self.claude.now, calls).await;
                let booked = self.files.booked("s") > before;
                self.judge.read(&self.claude, &lines, &stood, &accounts(app), booked);
            }
        }
        let (booked, spent, twice) = (self.files.booked("s"), self.judge.spent(), self.judge.twice);
        self.tells(format!("read {}: booked {before} -> {booked}, spent {spent}, twice {twice}", said.join(", ")));
        if matches!(runs, Runs::Older(_)) || !self.judge.met.is_empty() {
            return false;
        }
        assert!(booked <= spent + twice, "too high:\n{}", self.told.join("\n"));
        if self.exact && !self.judge.too_low {
            assert_eq!(booked, spent, "not exact:\n{}", self.told.join("\n"));
        }
        true
    }

    /// What claude does next, beside reading and restarts.
    fn goes_on(&mut self, what: usize) {
        let at = self.claude.passes(&mut self.random);
        let process = self.random.below(self.claude.processes.len());
        let count = self.claude.processes[process].count;
        let tokens = self.random.tokens();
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
            7..=9 => {
                let held = self.claude.processes[process].held.clone();
                if held.is_empty() && self.claude.counts[count].before == 0.0 {
                    return;
                }
                self.claude.writes_total(count, at, held);
                format!("count {count}: total of all")
            }
            10 => {
                let more = if self.allows.growing && self.random.one_in(2) { tokens } else { 0.0 };
                let late = self.claude.restates(process, more, at);
                self.exact &= !late;
                format!("count {count}: its last message once more, {more} added")
            }
            _ => {
                let Some(held) = self.claude.last_total(count).map(|last| last.held.clone()) else { return };
                self.claude.writes_total(count, at, held);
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
                self.claude.processes.push(Process { count, held });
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
            5 if self.allows.clock_set_back => {
                self.tells("the clock is set back".into());
                self.judge.met.insert(if self.allows.older_build { 7 } else { 5 });
            }
            _ => {}
        }
        runs
    }
}

async fn lived(number: u64, steps: usize) -> Ended {
    let mut history = History::new(number);
    let mut runs = history.starts(true, false).await;
    let mut judged = 0;
    for _ in 0..steps {
        match history.random.below(20) {
            what @ 0..=11 => history.goes_on(what),
            12 => runs = history.restarts(runs, false).await,
            13 => runs = history.happens(runs).await,
            _ => judged += usize::from(history.reads(&mut runs, false).await),
        }
        if !history.judge.met.is_empty() {
            break;
        }
    }
    // All of it is read in the end, and by today's build.
    if history.judge.met.is_empty() {
        if let Runs::Older(_) = runs {
            runs = history.restarts(runs, true).await;
        }
        if history.judge.met.is_empty() {
            judged += usize::from(history.reads(&mut runs, true).await);
        }
    }
    let History { judge: Judge { met, too_low, .. }, exact, .. } = history;
    Ended { exact: exact && !too_low && met.is_empty(), met, too_low, judged }
}

#[tokio::test(start_paused = true)]
async fn no_random_history_books_more_than_was_spent() {
    let started = Instant::now();
    let (mut histories, mut whole, mut exact, mut judged) = (0, 0, 0, 0);
    // Limit 2 books too low: such a history is judged on.
    let mut met: BTreeMap<u8, usize> = [2, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15].map(|limit| (limit, 0)).into();
    for steps in STEPS {
        for nth in 0..EACH {
            let number = steps as u64 * 1_000 + nth;
            let ended = lived(number, steps).await;
            histories += 1;
            whole += usize::from(ended.met.is_empty());
            exact += usize::from(ended.exact);
            judged += ended.judged;
            for limit in ended.met.into_iter().chain(ended.too_low.then_some(2)) {
                *met.entry(limit).or_default() += 1;
            }
        }
    }
    println!("{histories} histories in {} ms: {whole} judged to their end, {exact} of them exact; {judged} batches", started.elapsed().as_millis());
    for (limit, times) in met {
        println!("limit {limit}: met in {times}, {:.1}%", 100.0 * times as f64 / histories as f64);
    }
    assert!(whole > 0 && exact > 0, "{whole} {exact}");
}
