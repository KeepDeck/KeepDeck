//! Every short order of what can happen to a session and its files: what is
//! booked is never more than was spent. Complete, but short, with one
//! count and one class of tokens.

use std::collections::BTreeMap;

use rpds::RedBlackTreeMapSync;

use super::*;
use crate::domain::booking::runs::Runs;
use crate::domain::booking::{decide, AccountIndex, KnownCall, Needs, SessionCall, Since, Starts};
use crate::domain::bucket::{Bucket, Slot};
use crate::domain::ledger::disk::{call, place, total, MADE, MINUTE};
use crate::domain::model::Tally;
use crate::domain::pricing::Journal;

/// When the deck first saw the session.
const SEEN: f64 = MADE + 540.0 * MINUTE;
const LONGEST: usize = 6;
/// Of every spend.
const EACH: f64 = 2.0;
/// Spent before the deck saw a session that was running already.
const BEFORE: f64 = 7.0;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Happens {
    Call,
    /// Spent in a subagent's file, which is not read yet.
    UnreadCall,
    /// The oldest unread call is read.
    Late,
    /// Spent, and no call ever shows it.
    Hidden,
    Total,
    /// One batch: a call of five seconds later, then the total without it.
    TotalBehindANewerCall,
    /// The same, but the total holds that call and tells that it may.
    TotalHoldingANewerCall,
    /// The same, and the call is not read yet.
    TotalHoldingAnUnreadCall,
    /// Every total so far is read again, each in a batch of its own.
    Restart,
    RestartInOneBatch,
    /// The figures of the remembered total cannot be read any more.
    Damaged,
    /// All amounts are emptied.
    Anew,
    /// claude writes its last figure once more, whatever was spent since.
    Repeated,
    /// claude writes all spent so far but the newest call, one the total
    /// before did not hold either, and the figure still rises. The next total
    /// holds it.
    Lacking,
    /// The process is killed: what it spent since the last total is in none.
    Killed,
}

use Happens::*;

const ALL: [Happens; 14] = [
    Call,
    UnreadCall,
    Late,
    Hidden,
    Total,
    TotalBehindANewerCall,
    TotalHoldingANewerCall,
    TotalHoldingAnUnreadCall,
    Restart,
    RestartInOneBatch,
    Damaged,
    Anew,
    Repeated,
    Lacking,
];
/// Of a session whose totals tell of their processes, one at a time. There
/// is a total to go on from, and what is booked is exact.
const TELLING: [Happens; 11] = [
    Call,
    UnreadCall,
    Late,
    Hidden,
    Total,
    TotalHoldingANewerCall,
    TotalHoldingAnUnreadCall,
    Restart,
    RestartInOneBatch,
    Anew,
    Killed,
];
/// Of a count seen from its start, what books exactly what is known to be
/// spent, in any order.
const EXACT: [&[Happens]; 2] = [
    &[Call, UnreadCall, Late, Hidden, Total, TotalHoldingANewerCall, TotalHoldingAnUnreadCall, Restart, RestartInOneBatch, TotalBehindANewerCall, Repeated],
    &[Call, UnreadCall, Late, Hidden, Total, TotalHoldingANewerCall, TotalHoldingAnUnreadCall, Restart, RestartInOneBatch, Anew],
];

#[derive(Clone)]
struct Spend {
    at: f64,
    /// Its call was read.
    shown: bool,
    hidden: bool,
}

/// Some of the spends, a bit for each.
type Spends = u32;

/// A total claude wrote: when, and what it holds.
#[derive(Clone, Copy)]
struct Written {
    at: f64,
    held: Spends,
    until: Option<f64>,
    running: Option<f64>,
    started: Option<f64>,
}

/// The process that runs, where totals tell of theirs.
#[derive(Clone, Copy)]
struct Process {
    begun: f64,
    /// How long those before it ran that left a total.
    before: f64,
    /// What the killed ones spent.
    lost: Spends,
}

/// The session, its files, and a small ledger that takes over what is
/// decided.
#[derive(Clone)]
struct World {
    began: f64,
    now: f64,
    spends: Vec<Spend>,
    totals: Vec<Written>,
    process: Option<Process>,
    /// What the totals read so far hold.
    held: Spends,
    calls: BTreeMap<Key, (f64, TokenCounts)>,
    accounts: BTreeMap<Key, Account>,
    runs: Runs,
    buckets: RedBlackTreeMapSync<Slot, Bucket>,
    booked: f64,
    allowed: Allowed,
}

/// What the limits of the rule may book twice, told by their causes: each
/// call once.
#[derive(Clone, Copy, Default)]
struct Allowed {
    /// The late calls a total held already, read while the account waited.
    late: Spends,
    /// The calls that a total lacks although they are dated before it, if
    /// amounts were worked out from it.
    lacking: Spends,
    /// The total the ledger should remember. The judge keeps it by itself: a
    /// figure said once more beside one that can be read is not taken, or
    /// this would hide that it must not end a waiting.
    remembered: Option<Written>,
}

impl World {
    fn new(began: f64) -> World {
        World {
            began,
            now: SEEN,
            spends: Vec::new(),
            totals: Vec::new(),
            process: None,
            held: 0,
            calls: BTreeMap::new(),
            accounts: BTreeMap::new(),
            runs: Runs::default(),
            buckets: RedBlackTreeMapSync::default(),
            booked: 0.0,
            allowed: Allowed::default(),
        }
    }

    /// Its totals tell of their processes, and it has one that holds a call.
    fn telling() -> World {
        let mut world = World::new(SEEN);
        world.process = Some(Process { begun: SEEN, before: 0.0, lost: 0 });
        assert!(world.goes_through(Call) && world.goes_through(Total));
        world
    }

    /// The process that runs writes a total of all it knows, and the next one
    /// goes on from it.
    fn writes(&mut self, at: f64, until: Option<f64>) -> Written {
        let mut total = Written { at, held: self.all(), until, running: None, started: None };
        if let Some(process) = &mut self.process {
            let written = until.unwrap_or(at + 1_000.0);
            let running = process.before + written - process.begun;
            total = Written {
                held: total.held & !process.lost,
                until: Some(written),
                running: Some(running),
                started: Some(process.begun + 1_000.0),
                ..total
            };
            (process.begun, process.before) = (written + 1_000.0, running);
        }
        self.totals.push(total);
        total
    }

    fn reads(&mut self, calls: Vec<UsageCall>) {
        let batch = Batch { agent: "claude".into(), session: "s".into(), place: place(), captured_at: self.now + 6_000.0, calls };
        let since = Since { first_seen: SEEN, totals: MADE };
        let mut starts = Starts::default();
        let mut index = AccountIndex::default();
        let accounts = self
            .accounts
            .iter()
            .map(|(key, account)| {
                index.update(&mut starts, since.first_seen, *key, None, Some(account));
                (*key, account.clone())
            })
            .collect();
        let held =
            Held { since, buckets: &self.buckets, unreadable: Vec::new(), accounts: &accounts, runs: &self.runs, index: &index, starts: &starts };
        let needs = Needs::of(&batch, &held);
        let model = || Some("anthropic/opus".to_string());
        let mut facts = Facts::default();
        for key in needs.calls {
            if let Some((at, tokens)) = self.calls.get(&key) {
                facts.calls.insert(key, Kept::Whole(KnownCall { ours: true, at: *at, model: model(), tokens: tokens.clone() }));
            }
        }
        for need in needs.counts {
            let dated = need.dated.is_some_and(|date| self.calls.values().any(|(at, _)| *at == date));
            if dated {
                facts.dated.insert(need.key);
            }
            if !(dated && need.only_undated) {
                let wanted = self.calls.iter().filter(|(_, (at, _))| *at >= need.from);
                facts.session_calls = wanted.map(|(key, (at, tokens))| SessionCall { key: *key, at: *at, model: model(), tokens: Kept::Whole(tokens.clone()) }).collect();
            }
        }
        let changes = decide(&batch, &held, &facts, &Journal::default());
        for entry in &changes.entries {
            self.booked += entry.tokens.billed();
            let slot = Slot::of(entry);
            let bucket = Bucket::with(self.buckets.get(&slot), entry, &batch.place);
            self.buckets.insert_mut(slot, bucket);
        }
        self.calls.extend(changes.calls.into_iter().map(|call| (call.key, (call.at, call.tokens))));
        self.accounts.extend(changes.accounts.into_iter().map(|change| (change.key, change.account)));
        for change in changes.runs {
            self.runs.keep(change.process);
        }
    }

    fn call(&self, spend: usize) -> UsageCall {
        call(&format!("call {spend}"), self.spends[spend].at, EACH)
    }

    fn before(&self) -> f64 {
        if self.began < SEEN { BEFORE } else { 0.0 }
    }

    fn total(&self, written: &Written) -> UsageCall {
        let tally = Some(Tally { began: self.began, until: written.until, latest: written.until, running: written.running, started: written.started });
        UsageCall { tally, ..total(written.at, self.began, self.before() + figure(written.held)) }
    }

    /// Everything spent so far.
    fn all(&self) -> Spends {
        (1 << self.spends.len()) - 1
    }

    fn waits(&self) -> bool {
        self.accounts.values().any(|account| account.amounts.is_none())
    }

    /// Before a batch is read: whether an account that has no amounts gets
    /// them from the total remembered. If so it waits no longer.
    fn works_amounts_out(&mut self) -> bool {
        let Some(account) = self.accounts.values().next().filter(|account| account.amounts.is_none()) else { return false };
        let dated = account.date_no_call_has().is_some_and(|date| self.calls.values().any(|(at, _)| *at == date));
        let reliable = !dated && account.last.as_ref().is_some_and(|last| last.tokens != Kept::Unreadable);
        if reliable {
            self.allow_what_it_lacks();
        }
        reliable
    }

    fn allow_what_it_lacks(&mut self) {
        let Some(Written { at, held, .. }) = self.allowed.remembered else { return };
        let calls = self.spends.iter().enumerate().filter(|(_, spend)| !spend.hidden && spend.at < at);
        self.allowed.lacking |= calls.fold(0, |calls, (n, _)| calls | 1 << n) & !held;
    }

    /// Totals of claude's file, in one batch behind `calls`.
    fn reads_totals(&mut self, mut calls: Vec<UsageCall>, totals: &[Written]) {
        let mut waits = match self.accounts.values().next() {
            Some(account) => account.amounts.is_none() && !self.works_amounts_out(),
            None => self.began < SEEN,
        };
        let last = self.accounts.values().next().and_then(|account| account.last.clone());
        let mut unreadable = last.as_ref().is_some_and(|last| last.tokens == Kept::Unreadable);
        let dated = last.map_or(f64::NEG_INFINITY, |last| last.at);
        for total in totals {
            let ends = match self.allowed.remembered {
                Some(_) if unreadable => {
                    self.allowed.remembered = Some(*total);
                    unreadable = total.at < dated;
                    !unreadable
                }
                Some(known) if figure(total.held) <= figure(known.held) => total.held == known.held && total.at <= dated,
                Some(_) | None => {
                    self.allowed.remembered = Some(*total);
                    true
                }
            };
            if waits && ends {
                self.allow_what_it_lacks();
                waits = false;
            }
            self.held |= total.held;
        }
        calls.extend(totals.iter().map(|total| self.total(total)));
        self.reads(calls);
    }

    /// Whether it could happen at all.
    fn goes_through(&mut self, happens: Happens) -> bool {
        self.now += 10_000.0;
        let now = self.now;
        let spend = |at: f64, shown: bool, hidden: bool| Spend { at, shown, hidden };
        match happens {
            Call => {
                self.spends.push(spend(now, true, false));
                self.works_amounts_out();
                self.reads(vec![self.call(self.spends.len() - 1)]);
            }
            UnreadCall => self.spends.push(spend(now, false, false)),
            Late => {
                let Some(oldest) = self.spends.iter().position(|spend| !spend.shown && !spend.hidden) else { return false };
                self.spends[oldest].shown = true;
                self.works_amounts_out();
                self.reads(vec![self.call(oldest)]);
                if self.waits() {
                    self.allowed.late |= self.held & 1 << oldest;
                }
            }
            Hidden => self.spends.push(spend(now, false, true)),
            Total | TotalBehindANewerCall => {
                let total = self.writes(now, None);
                let mut calls = Vec::new();
                if happens == TotalBehindANewerCall {
                    self.spends.push(spend(now + 5_000.0, true, false));
                    calls.push(self.call(self.spends.len() - 1));
                }
                self.reads_totals(calls, &[total]);
            }
            TotalHoldingANewerCall | TotalHoldingAnUnreadCall => {
                let shown = happens == TotalHoldingANewerCall;
                self.spends.push(spend(now + 5_000.0, shown, false));
                let total = self.writes(now, Some(now + 6_000.0));
                let calls = if shown { vec![self.call(self.spends.len() - 1)] } else { Vec::new() };
                self.reads_totals(calls, &[total]);
            }
            Restart | RestartInOneBatch => {
                let totals = self.totals.clone();
                if totals.is_empty() {
                    return false;
                }
                match happens {
                    Restart => totals.iter().for_each(|total| self.reads_totals(Vec::new(), &[*total])),
                    _ => self.reads_totals(Vec::new(), &totals),
                }
            }
            Damaged => {
                let Some(account) = self.accounts.values_mut().next() else { return false };
                let Some(last) = account.last.as_mut().filter(|last| last.tokens != Kept::Unreadable) else { return false };
                last.tokens = Kept::Unreadable;
                account.amounts = account.checked();
            }
            Anew => {
                let Some(account) = self.accounts.values_mut().next().filter(|account| account.amounts.is_some()) else { return false };
                account.amounts = None;
            }
            Repeated => {
                let Some(last) = self.totals.last() else { return false };
                let again = Written { at: now, ..*last };
                self.totals.push(again);
                self.reads_totals(Vec::new(), &[again]);
            }
            Lacking => {
                let Some(newest) = self.spends.iter().rposition(|spend| !spend.hidden) else { return false };
                let total = Written { at: now, held: self.all() & !(1 << newest), until: None, running: None, started: None };
                let last = self.totals.last().map_or(0, |last| last.held);
                let figure_of_last = if self.totals.is_empty() { 0.0 } else { self.before() + figure(last) };
                if last & 1 << newest != 0 || self.before() + figure(total.held) <= figure_of_last {
                    return false;
                }
                self.totals.push(total);
                self.reads_totals(Vec::new(), &[total]);
            }
            Killed => {
                let (all, last) = (self.all(), self.totals.last().map_or(0, |last| last.held));
                let Some(process) = &mut self.process else { return false };
                process.lost |= all & !last;
                process.begun = now;
            }
        }
        true
    }

    /// What the ledger was told of: every spend that a call read so far shows
    /// or a total read so far holds, once.
    fn known_to_be_spent(&self) -> f64 {
        let shown = self.spends.iter().enumerate().filter(|(_, spend)| spend.shown);
        figure(shown.fold(self.held, |known, (n, _)| known | 1 << n))
    }
}

fn figure(spends: Spends) -> f64 {
    f64::from(spends.count_ones()) * EACH
}

#[derive(Default)]
struct Tried {
    orders: usize,
    exact: usize,
    /// How many were allowed something for each of the two causes.
    late: usize,
    lacking: usize,
}

fn goes_on(world: &World, order: &mut Vec<Happens>, longest: usize, tried: &mut Tried) {
    let telling = world.process.is_some();
    for happens in if telling { &TELLING[..] } else { &ALL[..] }.iter().copied() {
        // They need no order that long, and it would take twice the time.
        if !telling && longest == LONGEST && matches!(happens, TotalHoldingANewerCall | TotalHoldingAnUnreadCall) {
            continue;
        }
        let mut next = world.clone();
        if !next.goes_through(happens) {
            continue;
        }
        order.push(happens);
        if order.len() < longest {
            goes_on(&next, order, longest, tried);
        } else {
            // The shorter ones were judged before.
            let (booked, spent, Allowed { late, lacking, .. }) = (next.booked, next.known_to_be_spent(), next.allowed);
            tried.orders += 1;
            tried.late += usize::from(late != 0);
            tried.lacking += usize::from(lacking != 0);
            let allowed = figure(late | lacking);
            assert!(booked <= spent + allowed, "{order:?}: booked {booked}, spent {spent}, allowed {allowed}");
            if telling || next.began == SEEN && EXACT.iter().any(|exact| order.iter().all(|happens| exact.contains(happens))) {
                tried.exact += 1;
                assert_eq!(booked, spent, "{order:?}");
            }
        }
        order.pop();
    }
}

#[test]
fn every_short_order_books_no_more_than_was_spent() {
    for began in [SEEN, SEEN - 60.0 * MINUTE] {
        let mut tried = Tried::default();
        // One length after the other, so that what goes wrong is told by the
        // shortest order that shows it.
        for longest in 1..=LONGEST {
            goes_on(&World::new(began), &mut Vec::new(), longest, &mut tried);
        }
        let Tried { orders, exact, late, lacking } = tried;
        assert!(orders > 50_000 && late > 0 && lacking > 0 && (exact > 0) == (began == SEEN), "{orders} {exact} {late} {lacking}");
    }
}

#[test]
fn every_short_order_books_what_killed_processes_spent_exactly() {
    let mut tried = Tried::default();
    for longest in 1..LONGEST {
        goes_on(&World::telling(), &mut Vec::new(), longest, &mut tried);
    }
    assert!(tried.exact > 50_000 && tried.exact == tried.orders, "{} of {}", tried.exact, tried.orders);
}
