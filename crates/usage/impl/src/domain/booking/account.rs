//! The account of a count: what tells a running total's spend from that of
//! the calls it counts, whatever order the two are read in.
//!
//! A COUNT is one running total, named by its session, when it began, and
//! its model. Its account holds three amounts:
//!
//! - the LEVEL: the last total, and the calls dated after it. A new total
//!   books only what it holds beyond the level, as of its own date.
//! - UNEXPLAINED: what was booked from totals and no call has shown yet. A
//!   call that comes late, dated before a total that was booked, first uses
//!   this up: that much of it is booked already.
//! - BEFORE THE BASE: what the first total held and nobody booked. A late
//!   call from then is booked, and leaves the level as it is.
//!
//! An account without amounts gets them from what is booked and remembered
//! (see [`Accounts::begin`]). Where that cannot tell what a total held, the
//! account WAITS: it takes no part in calls, and the next total that can be
//! relied on books nothing and gives it its amounts. That it waits is stored
//! nowhere: it is asked anew with every batch.

#[cfg(test)]
mod orders;
#[cfg(test)]
mod tests;

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};

use super::amount::{take, Amount};
use super::{grown, Batch, Facts, Held, Kept, KnownTotal, FRESH_TOTAL_MS, HORIZON_MS};
use crate::domain::bucket::BUCKET_MS;
use crate::domain::key::Key;
use crate::domain::model::{TokenCounts, UsageCall};

/// All three, or none: they are worked out together.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Amounts {
    pub level: Amount,
    pub unexplained: Amount,
    pub before_base: Amount,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Account {
    /// Not known of a total from before there were accounts, until it is
    /// reported again.
    pub model: Option<String>,
    pub began: f64,
    /// The last total remembered; none of a count only just met, or once an
    /// older build deleted it for its age: that takes nothing from amounts
    /// that are there.
    pub last: Option<KnownTotal>,
    /// The date of its base, the figure nothing up to it was booked from:
    /// when the count began, for one seen from its start; else the date of
    /// the last total that only set or moved the base. None where that is
    /// not known.
    pub base_at: Option<f64>,
    /// The total's own date: [`KnownTotal::at`] can be a later call's.
    pub own_at: f64,
    pub amounts: Option<Amounts>,
}

impl Account {
    fn met(call: &UsageCall, began: f64) -> Account {
        Account { model: Some(call.booked_model()), began, last: None, base_at: None, own_at: began, amounts: None }
    }

    /// The last total's figures; none of one that cannot be read.
    fn total(&self) -> Option<Amount> {
        match &self.last.as_ref()?.tokens {
            Kept::Whole(tokens) => Some(Amount::of_total(tokens)),
            Kept::Unreadable => None,
        }
    }

    /// Its amounts as they hold beside its total: an older build raises the
    /// total and leaves them. One raised above the level takes them all away;
    /// in what only follows the level is raised with it.
    pub fn checked(&self) -> Option<Amounts> {
        let amounts = self.amounts?;
        if self.last.is_none() {
            return Some(amounts);
        }
        let total = self.total()?;
        let level = amounts.level.following(amounts.level.reasoning.max(total.reasoning), amounts.level.hour_long.max(total.hour_long));
        (!total.above(&level)).then_some(Amounts { level, ..amounts })
    }

    /// Whether `total`, dated `at`, says nothing new to an account that
    /// waits: it is below the remembered one in some class, or that one
    /// cannot be read and is dated later. A file read again gives all its old
    /// totals.
    fn is_past(&self, total: &Amount, at: f64) -> bool {
        match (self.total(), &self.last) {
            (Some(last), _) => last.above(total),
            (None, Some(last)) => at < last.at,
            (None, None) => false,
        }
    }
}

/// An account as the batch leaves it.
#[derive(Clone, Debug, PartialEq)]
pub struct AccountChange {
    pub key: Key,
    pub account: Account,
    /// Its total rose: more than amounts worked out anew.
    pub rose: bool,
}

/// What must be known of a count's session beside its account.
#[derive(Clone, Debug, PartialEq)]
pub struct CountNeed {
    pub key: Key,
    pub model: String,
    /// The remembered calls wanted: from here on, of its model and of none.
    pub from: f64,
    /// The remembered total's date, if it matters whether a remembered call,
    /// of any session, has exactly this one: then it is that call's.
    pub dated: Option<f64>,
    /// No calls are wanted if one has.
    pub only_undated: bool,
}

/// A running total as its batch reported it.
pub(super) struct Total<'a> {
    pub call: &'a UsageCall,
    /// The latest date of the calls its batch reported before it, as they are
    /// remembered.
    pub behind: f64,
}

/// What a total books.
pub(super) struct Growth {
    pub tokens: TokenCounts,
    /// The total as it is remembered with it.
    pub remembered: TokenCounts,
}

/// A remembered call of the session.
struct Call {
    at: f64,
    model: Option<String>,
    tokens: Kept<Amount>,
}

/// The accounts a batch asks about, and what they are worked out from, as
/// the batch leaves it.
pub(super) struct Accounts<'a> {
    batch: &'a Batch,
    held: &'a Held<'a>,
    /// The counts whose total has the date of a call.
    dated: &'a BTreeSet<Key>,
    accounts: BTreeMap<Key, Account>,
    calls: BTreeMap<Key, Call>,
    /// What the batch booked so far, by date and model.
    booked: Vec<(f64, String, Amount)>,
    /// Those that changed, and whether their total rose.
    changed: BTreeMap<Key, bool>,
}

/// The accounts `batch` asks about: every one of its models' the session
/// has, and one for each count only just met.
fn asked(batch: &Batch, held: &Held<'_>) -> BTreeMap<Key, Account> {
    let models: BTreeSet<String> = batch.calls.iter().map(UsageCall::booked_model).collect();
    let of_them = |account: &Account| account.model.as_ref().is_some_and(|model| models.contains(model));
    let mut accounts: BTreeMap<Key, Account> =
        held.accounts.iter().filter(|(_, account)| of_them(account)).map(|(key, account)| (*key, account.clone())).collect();
    for call in &batch.calls {
        let Some(count) = call.tally else { continue };
        let key = Key::of_total(&batch.agent, &batch.session, &call.id);
        let known = || held.accounts.get(&key).cloned().unwrap_or_else(|| Account::met(call, count.began));
        accounts.entry(key).or_insert_with(known).model = Some(call.booked_model());
    }
    accounts
}

/// The count that began first goes first.
fn older(a: (&Key, &Account), b: (&Key, &Account)) -> Ordering {
    a.1.began.total_cmp(&b.1.began).then(a.0.cmp(b.0))
}

/// The day a batch is judged on.
struct Day<'a> {
    now: f64,
    held: &'a Held<'a>,
}

impl Day<'_> {
    fn horizon(&self) -> f64 {
        self.now - HORIZON_MS
    }

    /// Calls dated since may be gone, or were not filed by model.
    fn too_old(&self, at: f64) -> bool {
        at < self.horizon() || at < self.held.since.totals
    }

    /// Whether the count that began then was seen from its start.
    fn seen_from_its_start(&self, began: f64) -> bool {
        let first_seen = self.held.since.first_seen;
        began >= first_seen - FRESH_TOTAL_MS && !self.too_old(began) && !self.held.elsewhere.contains(&began)
    }

    /// Whether `total`, dated `at`, is the figure `account` remembers, said
    /// once more: it holds none of the calls made in between, and does not say
    /// since when it stands.
    fn repeats(&self, account: &Account, total: &Amount, at: f64) -> bool {
        let last = account.last.as_ref().zip(account.total());
        last.is_some_and(|(last, known)| !total.above(&known) && !known.above(total) && at > last.at)
    }

    /// Whether `total`, dated `at`, ends the waiting of `account`.
    fn ends_waiting(&self, account: &Account, total: &Amount, at: f64) -> bool {
        !self.too_old(at) && !account.is_past(total, at) && !self.repeats(account, total, at)
    }

    /// Whether what was booked in this quarter hour is asked for totals. One
    /// on the line of the horizon is, though calls of it may be gone.
    fn counts(&self, quarter: f64) -> bool {
        quarter >= self.held.since.totals && quarter + BUCKET_MS > self.horizon()
    }
}

impl Held<'_> {
    /// Whether the count that began then was seen from its start, by what is
    /// known on the day of `now`: then all its calls are remembered.
    pub fn seen_from_its_start(&self, began: f64, now: f64) -> bool {
        Day { now, held: self }.seen_from_its_start(began)
    }
}

/// What is wanted to decide `batch` on its totals.
pub(super) fn needs(batch: &Batch, held: &Held<'_>) -> Vec<CountNeed> {
    let day = Day { now: batch.captured_at, held };
    let mut needs = Vec::new();
    for (key, account) in asked(batch, held) {
        let model = account.model.clone().unwrap_or_default();
        let reported = || {
            let of_it = |call: &&UsageCall| call.tally.is_some() && Key::of_total(&batch.agent, &batch.session, &call.id) == key;
            batch.calls.iter().filter(of_it)
        };
        let need = |from: f64, dated: Option<f64>, only_undated: bool| CountNeed { key, model: model.clone(), from, dated, only_undated };
        if account.amounts.is_some() {
            if reported().next().is_some() {
                needs.push(need(account.own_at, None, false));
            }
            continue;
        }
        let ends = reported().any(|call| day.ends_waiting(&account, &Amount::of(&call.tokens.counts()), call.at));
        // All that THE SUMS look at.
        let dates = reported().map(|call| call.at).chain([account.began, account.own_at]);
        let all = dates.fold(held.since.totals.max(day.horizon() - BUCKET_MS), f64::min);
        match &account.last {
            None if day.seen_from_its_start(account.began) => needs.push(need(account.began, None, false)),
            Some(last) if account.total().is_some() && !day.too_old(last.at) => needs.push(need(all.min(last.at), Some(last.at), !ends)),
            _ if ends => needs.push(need(all, None, false)),
            _ => {}
        }
    }
    needs
}

impl<'a> Accounts<'a> {
    pub fn new(batch: &'a Batch, held: &'a Held<'a>, facts: &'a Facts) -> Accounts<'a> {
        let calls = facts.session_calls.iter().map(|call| {
            let tokens = match &call.tokens {
                Kept::Whole(tokens) => Kept::Whole(Amount::of(tokens)),
                Kept::Unreadable => Kept::Unreadable,
            };
            (call.key, Call { at: call.at, model: call.model.clone(), tokens })
        });
        Accounts {
            batch,
            held,
            dated: &facts.dated,
            accounts: asked(batch, held),
            calls: calls.collect(),
            booked: Vec::new(),
            changed: BTreeMap::new(),
        }
    }

    fn day(&self) -> Day<'_> {
        Day { now: self.batch.captured_at, held: self.held }
    }

    /// Work out the amounts of every account that has none:
    ///
    /// - of a count seen from its start and without a total: the calls since;
    /// - of a total that cannot be relied on: none, it waits. That is one
    ///   whose calls may be gone, and one with the date of a call: a newer
    ///   call of its batch dated it, and what it held is not known;
    /// - of any other total: [`Accounts::sums`].
    pub fn begin(&mut self) {
        let mut keys: Vec<Key> = self.accounts.keys().copied().collect();
        keys.sort_by(|a, b| older((a, &self.accounts[a]), (b, &self.accounts[b])));
        for key in keys {
            let account = &self.accounts[&key];
            if account.amounts.is_some() {
                continue;
            }
            let model = account.model.clone().unwrap_or_default();
            let began = account.began;
            let (amounts, own_at, base_at) = match (&account.last, account.total()) {
                (None, _) if self.day().seen_from_its_start(began) => {
                    let level = self.sum(|call| call.at > began && call.model.as_deref() == Some(&model));
                    (level.map(|level| Amounts { level, ..Amounts::default() }), began, Some(began))
                }
                (Some(last), Some(total)) if !self.day().too_old(last.at) && !self.dated.contains(&key) => {
                    (self.sums(key, &total, last.at), last.at, account.base_at)
                }
                _ => continue,
            };
            if amounts.is_some() {
                self.set(key, Account { amounts, own_at, base_at, ..account.clone() }, false);
            }
        }
    }

    fn set(&mut self, key: Key, account: Account, rose: bool) {
        self.accounts.insert(key, account);
        *self.changed.entry(key).or_default() |= rose;
    }

    /// The session's calls that `which` picks; none when one of them cannot
    /// be read.
    fn sum(&self, which: impl Fn(&Call) -> bool) -> Option<Amount> {
        self.calls.values().filter(|call| which(call)).try_fold(Amount::default(), |sum, call| match &call.tokens {
            Kept::Whole(tokens) => Some(sum.plus(tokens)),
            Kept::Unreadable => None,
        })
    }

    /// The amounts of a count whose total was `total` at `own_at`, from what
    /// is booked and remembered; none when that cannot be read.
    fn sums(&self, key: Key, total: &Amount, own_at: f64) -> Option<Amounts> {
        let Account { model, began, .. } = &self.accounts[&key];
        let after = self.sum(|call| call.at > own_at && call.model == *model)?;
        // Calls from before the ledger filed them by model may be this one's.
        let up_to_it = self.sum(|call| call.at > *began && call.at <= own_at && (call.model == *model || call.model.is_none()))?;
        let from_totals = self.booked_from_totals(model.as_deref())?;
        // A bucket does not say of which count it is.
        let others = self.accounts.iter().filter(|(other, account)| **other != key && account.model == *model);
        let explained = others.filter_map(|(_, account)| account.amounts).fold(Amount::default(), |sum, amounts| sum.plus(&amounts.unexplained));
        Some(Amounts {
            level: total.plus(&after),
            unexplained: from_totals.less(&explained),
            before_base: total.less(&up_to_it.plus(&from_totals)),
        })
    }

    /// What the session has booked from totals of `model`: its buckets, less
    /// its remembered calls of the same quarter hours.
    fn booked_from_totals(&self, model: Option<&str>) -> Option<Amount> {
        let day = self.day();
        if self.held.unreadable.iter().any(|slot| Some(slot.model.as_str()) == model && day.counts(slot.start())) {
            return None;
        }
        let counts = |at: f64| day.counts((at / BUCKET_MS).floor() * BUCKET_MS);
        let buckets = self.held.buckets.iter().filter(|(slot, _)| Some(slot.model.as_str()) == model && day.counts(slot.start()));
        let kept = buckets.fold(Amount::default(), |sum, (_, bucket)| sum.plus(&Amount::of(&bucket.tokens)));
        let new = self.booked.iter().filter(|(at, of, _)| Some(of.as_str()) == model && counts(*at));
        let booked = new.fold(kept, |sum, (_, _, tokens)| sum.plus(tokens));
        Some(booked.less(&self.sum(|call| call.model.as_deref() == model && counts(call.at))?))
    }

    /// A call of the session, as it is remembered from now on.
    pub fn remember(&mut self, key: Key, at: f64, model: Option<String>, tokens: &TokenCounts) {
        self.calls.insert(key, Call { at, model, tokens: Kept::Whole(Amount::of(tokens)) });
    }

    pub fn book(&mut self, at: f64, model: &str, tokens: &TokenCounts) {
        self.booked.push((at, model.to_string(), Amount::of(tokens)));
    }

    /// A call of `model`, or the growth of a known one, remembered at `at`:
    /// how much of it totals have booked already.
    ///
    /// It concerns the accounts whose count had begun. If a total one of them
    /// booked from is dated no earlier, the call comes late, and uses up what
    /// ANY account of the model has unexplained: each token once.
    pub fn call(&mut self, model: &str, at: f64, spent: &Amount) -> Amount {
        let mut accounts: Vec<(&Key, &mut Account, Amounts)> = self
            .accounts
            .iter_mut()
            .filter(|(_, account)| account.model.as_deref() == Some(model))
            .filter_map(|(key, account)| account.amounts.map(|amounts| (key, account, amounts)))
            .collect();
        accounts.sort_by(|a, b| older((a.0, &*a.1), (b.0, &*b.1)));
        let concerned = |account: &Account| account.began < at;
        let late = |account: &Account| concerned(account) && account.own_at >= at && account.base_at.is_none_or(|base| base < at);
        let covered = match accounts.iter().any(|(_, account, _)| late(account)) {
            true => take(&mut accounts.iter_mut().map(|(_, _, amounts)| &mut amounts.unexplained).collect::<Vec<_>>(), spent),
            false => Amount::default(),
        };
        let booked = spent.less(&covered);
        for (key, account, mut amounts) in accounts {
            if concerned(account) {
                let more = if at > account.own_at {
                    *spent
                } else if account.base_at.is_none_or(|base| at <= base) {
                    booked.less(&take(&mut [&mut amounts.before_base], &booked))
                } else {
                    booked
                };
                amounts.level = amounts.level.plus(&more);
            }
            if account.amounts != Some(amounts) {
                account.amounts = Some(amounts);
                self.changed.entry(*key).or_default();
            }
        }
        covered
    }

    /// A total of the count `key`: what it books.
    pub fn total(&mut self, key: Key, total: &Total<'_>) -> Option<Growth> {
        let account = self.accounts.get(&key)?.clone();
        match account.amounts {
            Some(amounts) => self.grow(key, account, amounts, total),
            None => {
                self.end_waiting(key, account, total);
                None
            }
        }
    }

    /// A total for an account that waits books nothing. One that can be
    /// relied on ends the waiting; another is only remembered, and moves the
    /// date only if it is higher.
    fn end_waiting(&mut self, key: Key, account: Account, total: &Total<'_>) {
        let (reported, at) = (Amount::of(&total.call.tokens.counts()), total.call.at);
        if account.is_past(&reported, at) {
            return;
        }
        let as_one = writes_as_one(&total.call.tokens.counts());
        let tokens = Kept::Whole(match account.last.as_ref().map(|last| &last.tokens) {
            Some(Kept::Whole(last)) => grown(last, &as_one).1,
            Some(Kept::Unreadable) | None => as_one,
        });
        let rose = account.last.as_ref().is_none_or(|last| last.tokens != tokens);
        let day = self.day();
        let amounts = if day.ends_waiting(&account, &reported, at) { self.sums(key, &reported, at) } else { None };
        let next = match (amounts, &account.last) {
            (Some(amounts), _) => {
                let last = Some(KnownTotal { at: at.max(total.behind), tokens });
                Account { last, own_at: at, base_at: self.base_after_waiting(&account, at), amounts: Some(amounts), ..account.clone() }
            }
            (None, Some(last)) if !day.too_old(at) && day.repeats(&account, &reported, at) => {
                Account { last: Some(KnownTotal { at: last.at, tokens }), ..account.clone() }
            }
            (None, last) => {
                let latest = last.as_ref().map_or(at, |last| last.at.max(at)).max(total.behind);
                Account { last: Some(KnownTotal { at: latest, tokens }), own_at: account.own_at.max(at), ..account.clone() }
            }
        };
        if next != account {
            self.set(key, next, rose);
        }
    }

    /// The date of the base once a total dated `at` ended the waiting. It
    /// says that nothing up to it was booked from totals: that is known of a
    /// new count, and of one whose last total is so old that no such booking
    /// is looked at any more. Otherwise it stays.
    fn base_after_waiting(&self, account: &Account, at: f64) -> Option<f64> {
        match (&account.last, account.total()) {
            (None, _) => Some(at),
            (Some(last), Some(_)) if self.day().too_old(last.at) => Some(at),
            (Some(_), _) => account.base_at,
        }
    }

    /// A total for an account with amounts books what it holds beyond the
    /// level as of its own date. One the calls behind it cannot be told of,
    /// or from before the deck saw the session, moves the base instead.
    fn grow(&mut self, key: Key, account: Account, mut amounts: Amounts, total: &Total<'_>) -> Option<Growth> {
        let (as_one, at) = (writes_as_one(&total.call.tokens.counts()), total.call.at);
        let reported = Amount::of_total(&as_one);
        // The level may hold calls the total could not: those dated later
        // than it, but none an earlier total held already. One that cannot be
        // read stays in: that books too little, and the next total that holds
        // it makes it good.
        let own_at = at.max(account.own_at);
        let later = self.calls.values().filter(|call| call.at > own_at && call.model == account.model);
        let later = later.fold(Amount::default(), |sum, call| match &call.tokens {
            Kept::Whole(tokens) => sum.plus(tokens),
            Kept::Unreadable => sum,
        });
        let then = amounts.level.less(&later);
        let growth = reported.less(&then);
        let rose = reported.above(&account.total().unwrap_or_default());
        let risen = if rose { amounts.level.plus(&growth) } else { amounts.level };
        let hour_long = amounts.level.hour_long + (reported.hour_long - then.hour_long).max(0.0);
        amounts.level = risen.following(amounts.level.reasoning + growth.reasoning, hour_long);
        let known = match account.last.as_ref().map(|last| &last.tokens) {
            Some(Kept::Whole(tokens)) => tokens.clone(),
            Some(Kept::Unreadable) | None => TokenCounts::default(),
        };
        let (news, tokens) = grown(&known, &as_one);
        if !rose {
            // What only follows moves no date, and is nothing by itself.
            if let (false, Some(last)) = (news.is_empty(), &account.last) {
                let last = Some(KnownTotal { at: last.at, tokens: Kept::Whole(tokens) });
                self.set(key, Account { last, amounts: Some(amounts), ..account }, true);
            }
            return None;
        }
        let books = at > self.held.since.first_seen && !self.day().too_old(at);
        let base_at = if books { account.base_at } else { account.base_at.map(|base| base.max(at)) };
        let booked = books && growth.billed() > 0.0;
        if booked {
            amounts.unexplained = amounts.unexplained.plus(&growth);
        } else if !books {
            amounts.before_base = amounts.before_base.plus(&growth);
        }
        let last = Some(KnownTotal { at: own_at.max(total.behind), tokens: Kept::Whole(tokens.clone()) });
        self.set(key, Account { last, own_at, base_at, amounts: Some(amounts), ..account }, true);
        booked.then(|| Growth { tokens: growth.counts(), remembered: tokens })
    }

    pub fn changes(self) -> Vec<AccountChange> {
        let Accounts { mut accounts, changed, .. } = self;
        let change = |(key, rose)| accounts.remove(&key).map(|account| AccountChange { key, account, rose });
        changed.into_iter().filter_map(change).collect()
    }
}

/// A running total with its cache writes held as one class, as it is
/// remembered: `cache_write` the sum of both durations, `cache_write_1h` the
/// hour-long share it says it knows.
fn writes_as_one(counts: &TokenCounts) -> TokenCounts {
    let writes = counts.cache_write.unwrap_or(0.0) + counts.cache_write_1h.unwrap_or(0.0);
    TokenCounts { cache_write: Some(writes), ..counts.clone() }
}
