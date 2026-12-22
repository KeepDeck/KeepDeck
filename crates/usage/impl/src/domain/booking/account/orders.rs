//! Every short order of what can happen to a session and its files: what is
//! booked is never more than was spent. Complete, but short, with one
//! count and one class of tokens.

use std::collections::BTreeMap;

use super::*;
use crate::domain::booking::{decide, KnownCall, Needs, SessionCall, Since};
use crate::domain::bucket::{Bucket, Slot};
use crate::domain::ledger::disk::{call, place, total, MADE, MINUTE};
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
    /// Every total so far is read again, each in a batch of its own.
    Restart,
    RestartInOneBatch,
    /// The figures of the remembered total cannot be read any more.
    Damaged,
    /// All amounts are emptied.
    Anew,
    /// claude writes its last figure once more, whatever was spent since.
    Repeated,
}

use Happens::*;

const ALL: [Happens; 11] = [Call, UnreadCall, Late, Hidden, Total, TotalBehindANewerCall, Restart, RestartInOneBatch, Damaged, Anew, Repeated];
/// Of a count seen from its start, what books exactly what is known to be
/// spent, in any order.
const EXACT: [&[Happens]; 2] = [
    &[Call, UnreadCall, Late, Hidden, Total, Restart, RestartInOneBatch, TotalBehindANewerCall, Repeated],
    &[Call, UnreadCall, Late, Hidden, Total, Restart, RestartInOneBatch, Anew],
];

#[derive(Clone)]
struct Spend {
    at: f64,
    /// Its call was read.
    shown: bool,
    hidden: bool,
}

/// The session, its files, and a small ledger that takes over what is
/// decided.
#[derive(Clone)]
struct World {
    began: f64,
    now: f64,
    spends: Vec<Spend>,
    /// The totals claude wrote: each one's date, and how many of the spends
    /// it holds.
    totals: Vec<(f64, usize)>,
    /// How many of the spends a total read so far holds.
    held: usize,
    calls: BTreeMap<Key, (f64, TokenCounts)>,
    accounts: BTreeMap<Key, Account>,
    buckets: BTreeMap<Slot, Bucket>,
    booked: f64,
    allowed: Allowed,
}

/// What two limits of the rule may book twice, told by their causes.
#[derive(Clone, Copy, Default)]
struct Allowed {
    /// The late calls a total held already, read while the account waited.
    late: f64,
    /// What a figure said once more lacks although it is dated before it, if
    /// that total ended a waiting and nothing readable was remembered. Given
    /// to every total said once more it would hide that such a one must not
    /// end a waiting. Of several the largest.
    lacking: f64,
}

impl World {
    fn new(began: f64) -> World {
        World {
            began,
            now: SEEN,
            spends: Vec::new(),
            totals: Vec::new(),
            held: 0,
            calls: BTreeMap::new(),
            accounts: BTreeMap::new(),
            buckets: BTreeMap::new(),
            booked: 0.0,
            allowed: Allowed::default(),
        }
    }

    fn reads(&mut self, calls: Vec<UsageCall>) {
        let batch = Batch { agent: "claude".into(), session: "s".into(), place: place(), captured_at: self.now + 6_000.0, calls };
        let since = Since { first_seen: SEEN, totals: MADE };
        let held = Held { since, buckets: &self.buckets, unreadable: Vec::new(), accounts: &self.accounts, elsewhere: Vec::new() };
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
            self.buckets.insert(slot, bucket);
        }
        self.calls.extend(changes.calls.into_iter().map(|call| (call.key, (call.at, call.tokens))));
        self.accounts.extend(changes.accounts.into_iter().map(|change| (change.key, change.account)));
    }

    fn call(&self, spend: usize) -> UsageCall {
        call(&format!("call {spend}"), self.spends[spend].at, EACH)
    }

    fn total(&self, (at, held): (f64, usize)) -> UsageCall {
        let before = if self.began < SEEN { BEFORE } else { 0.0 };
        total(at, self.began, before + held as f64 * EACH)
    }

    /// Totals of claude's file, in one batch behind `calls`.
    fn reads_totals(&mut self, mut calls: Vec<UsageCall>, totals: &[(f64, usize)]) {
        let ends = match self.accounts.values().next().map(|account| &account.last) {
            None if self.began < SEEN => totals.first(),
            Some(Some(last)) if last.tokens == Kept::Unreadable => totals.iter().find(|(at, _)| *at >= last.at),
            _ => None,
        };
        if let Some((at, held)) = ends {
            let lacking = self.spends[*held..].iter().filter(|spend| spend.at < *at).count() as f64 * EACH;
            self.allowed.lacking = self.allowed.lacking.max(lacking);
        }
        calls.extend(totals.iter().map(|total| self.total(*total)));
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
                self.reads(vec![self.call(self.spends.len() - 1)]);
            }
            UnreadCall => self.spends.push(spend(now, false, false)),
            Late => {
                let Some(oldest) = self.spends.iter().position(|spend| !spend.shown && !spend.hidden) else { return false };
                self.spends[oldest].shown = true;
                self.reads(vec![self.call(oldest)]);
                if oldest < self.held && self.accounts.values().any(|account| account.amounts.is_none()) {
                    self.allowed.late += EACH;
                }
            }
            Hidden => self.spends.push(spend(now, false, true)),
            Total | TotalBehindANewerCall => {
                let total = (now, self.spends.len());
                self.totals.push(total);
                self.held = total.1;
                let mut calls = Vec::new();
                if happens == TotalBehindANewerCall {
                    self.spends.push(spend(now + 5_000.0, true, false));
                    calls.push(self.call(self.spends.len() - 1));
                }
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
                let Some((_, held)) = self.totals.last().copied() else { return false };
                self.totals.push((now, held));
                self.reads_totals(Vec::new(), &[(now, held)]);
            }
        }
        true
    }

    /// What the ledger was told of: every spend that a call read so far shows
    /// or a total read so far holds, once.
    fn known_to_be_spent(&self) -> f64 {
        let known = self.spends.iter().enumerate().filter(|(n, spend)| spend.shown || *n < self.held);
        known.count() as f64 * EACH
    }
}

#[derive(Default)]
struct Tried {
    orders: usize,
    exact: usize,
    /// How many were allowed something for each of the two limits.
    late: usize,
    lacking: usize,
}

fn goes_on(world: &World, order: &mut Vec<Happens>, longest: usize, tried: &mut Tried) {
    for happens in ALL {
        let mut next = world.clone();
        if !next.goes_through(happens) {
            continue;
        }
        order.push(happens);
        if order.len() < longest {
            goes_on(&next, order, longest, tried);
        } else {
            // The shorter ones were judged before.
            let (booked, spent, Allowed { late, lacking }) = (next.booked, next.known_to_be_spent(), next.allowed);
            tried.orders += 1;
            tried.late += usize::from(late > 0.0);
            tried.lacking += usize::from(lacking > 0.0);
            assert!(booked <= spent + late + lacking, "{order:?}: booked {booked}, spent {spent}, allowed {late} and {lacking}");
            if next.began == SEEN && EXACT.iter().any(|exact| order.iter().all(|happens| exact.contains(happens))) {
                tried.exact += 1;
                assert_eq!(booked, spent, "{order:?}");
            }
        }
        order.pop();
    }
}

#[test]
fn every_short_order_books_no_more_than_was_spent() {
    let started = std::time::Instant::now();
    for began in [SEEN, SEEN - 60.0 * MINUTE] {
        let mut tried = Tried::default();
        // One length after the other, so that what goes wrong is told by the
        // shortest order that shows it.
        for longest in 1..=LONGEST {
            goes_on(&World::new(began), &mut Vec::new(), longest, &mut tried);
        }
        let Tried { orders, exact, late, lacking } = tried;
        println!("{orders} orders, {exact} exact, allowed {late} and {lacking}, {} ms so far", started.elapsed().as_millis());
        assert!(orders > 50_000 && late > 0 && lacking > 0 && (exact > 0) == (began == SEEN), "{orders} {exact} {late} {lacking}");
    }
}
