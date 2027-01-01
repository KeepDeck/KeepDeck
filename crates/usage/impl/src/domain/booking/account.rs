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
//! AROUND THE END OF A PROCESS neither its date nor its place in the file
//! says whether a call is in the total written there. A total tells UNTIL
//! when that is so: a call dated after it and up to then is DOUBTFUL. It is
//! held if all of it fits into what the total has and no call shows; the
//! total's own date is that call's from then on. That is judged once, when
//! the call is new. It can be wrong: a call no total holds can fit by chance,
//! and as much is booked too little then, or, of a base, too much once the
//! next total holds it.
//!
//! A PROCESS THAT WAS KILLED leaves calls no total ever holds: they are LOST
//! FOR ITS COUNT, see [`Runs`]. They are booked like any call, but its
//! account's level goes without them.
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

use std::borrow::Cow;
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};

use super::amount::{take, Amount};
use super::index::Time;
use super::runs::{RunChange, Runs};
use super::{grown, may_count_from_zero, Batch, Facts, Held, Kept, KnownTotal, HORIZON_MS};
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
    /// The total's own date, or that of the last doubtful call it holds:
    /// [`KnownTotal::at`] can be a later call's.
    pub own_at: f64,
    /// Up to when a call dated after the total may be in it. None of one that
    /// does not tell: then no call is doubtful.
    pub until: Option<f64>,
    pub amounts: Option<Amounts>,
}

impl Account {
    fn met(call: &UsageCall, began: f64) -> Account {
        Account { model: Some(call.booked_model()), began, last: None, base_at: None, own_at: began, until: None, amounts: None }
    }

    /// The last total's figures; none of one that cannot be read.
    fn total(&self) -> Option<Amount> {
        match &self.last.as_ref()?.tokens {
            Kept::Whole(tokens) => Some(Amount::of_total(tokens)),
            Kept::Unreadable => None,
        }
    }

    /// Its amounts as they hold beside its total: an older build raised the
    /// total and left them. One raised above the level takes them all away;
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

    /// The date of the last total, at which no call may be dated if it is to
    /// be relied on: a newer call of its batch dated it then, and what it held
    /// is not known. None if any may be: this build gives a total the date of
    /// the doubtful call it holds.
    pub fn date_no_call_has(&self) -> Option<f64> {
        let last = self.last.as_ref()?;
        let held_up_to_it = self.until.is_some() && last.at == self.own_at;
        (!held_up_to_it).then_some(last.at)
    }

    /// Whether a call dated `at` may be in the total though dated after it.
    fn doubts(&self, at: f64) -> bool {
        self.own_at < at && self.until.is_some_and(|until| at <= until)
    }

    /// It holds a doubtful call dated `at`.
    fn hold_up_to(&mut self, at: f64) {
        self.base_at = moved(self.base_at, self.own_at, at);
        self.own_at = at;
        if let Some(last) = &mut self.last {
            last.at = last.at.max(at);
        }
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

/// The date of a base once the total dated `own_at` is dated `to`: a base
/// that is this total goes with it.
fn moved(base_at: Option<f64>, own_at: f64, to: f64) -> Option<f64> {
    base_at.map(|base| if base == own_at { to } else { base })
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

impl Total<'_> {
    /// Up to when a call dated after it may be in it.
    fn until(&self) -> Option<f64> {
        self.call.tally?.until.map(|until| until.max(self.call.at))
    }
}

/// The doubtful calls a total holds.
struct Doubtful {
    tokens: Amount,
    /// The date of the last one.
    at: f64,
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
    accounts: BTreeMap<Key, Cow<'a, Account>>,
    calls: BTreeMap<Key, Call>,
    runs: Runs,
    /// What the batch booked so far, by date and model.
    booked: Vec<(f64, String, Amount)>,
    /// Those that changed, and whether their total rose.
    changed: BTreeMap<Key, bool>,
}

/// The accounts `batch` asks about: every one of its models' the session
/// has, one for each count only just met, and those of its counts' other
/// models: a total can show that calls of any of them are lost.
fn asked<'a>(batch: &Batch, held: &Held<'a>) -> BTreeMap<Key, Cow<'a, Account>> {
    let mut accounts = BTreeMap::new();
    let mut models = BTreeSet::new();
    let mut counts = BTreeSet::new();
    for call in &batch.calls {
        let model = call.booked_model();
        if models.insert(model.clone()) {
            for key in held.index.of_model(&model) {
                accounts.entry(*key).or_insert_with(|| Cow::Borrowed(&held.accounts[key]));
            }
        }
        let Some(count) = call.tally else { continue };
        let at = Time::of(count.began);
        if !count.began.is_nan() && counts.insert(at) {
            for key in held.index.of_count(at) {
                accounts.entry(*key).or_insert_with(|| Cow::Borrowed(&held.accounts[key]));
            }
        }
        let key = Key::of_total(&batch.agent, &batch.session, &call.id);
        let known = || held.accounts.get(&key).map(Cow::Borrowed).unwrap_or_else(|| Cow::Owned(Account::met(call, count.began)));
        let account = accounts.entry(key).or_insert_with(known);
        if account.model.as_ref() != Some(&model) {
            account.to_mut().model = Some(model);
        }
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
        may_count_from_zero(began, first_seen) && !self.too_old(began) && !self.held.elsewhere(began)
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
    let mut reports = BTreeMap::<Key, Vec<&UsageCall>>::new();
    let mut counts = BTreeSet::new();
    for call in &batch.calls {
        let Some(count) = call.tally else { continue };
        if !count.began.is_nan() {
            counts.insert(Time::of(count.began));
        }
        reports.entry(Key::of_total(&batch.agent, &batch.session, &call.id)).or_default().push(call);
    }
    for (key, account) in asked(batch, held) {
        let model = account.model.clone().unwrap_or_default();
        let reported = || reports.get(&key).into_iter().flatten();
        let need = |from: f64, dated: Option<f64>, only_undated: bool| CountNeed { key, model: model.clone(), from, dated, only_undated };
        if account.amounts.is_some() {
            if counts.contains(&Time::of(account.began)) {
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
            Some(last) if account.total().is_some() && !day.too_old(last.at) => {
                needs.push(need(all.min(last.at), account.date_no_call_has(), !ends));
            }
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
            runs: held.runs.clone(),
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
    ///   whose calls may be gone, and one with the date of a call where
    ///   [`Account::date_no_call_has`] asks for that;
    /// - of any other total: [`Accounts::sums`].
    pub fn begin(&mut self) {
        let mut keys: Vec<Key> = self.accounts.iter().filter(|(_, account)| account.amounts.is_none()).map(|(key, _)| *key).collect();
        keys.sort_by(|a, b| older((a, &self.accounts[a]), (b, &self.accounts[b])));
        for key in keys {
            let account = self.accounts[&key].clone().into_owned();
            let model = account.model.clone().unwrap_or_default();
            let began = account.began;
            let (amounts, own_at, base_at) = match (&account.last, account.total()) {
                (None, _) if self.day().seen_from_its_start(began) => {
                    let level = self.sum(|call| call.at > began && call.model.as_deref() == Some(&model) && !self.runs.is_lost(began, call.at));
                    (level.map(|level| Amounts { level, ..Amounts::default() }), began, Some(began))
                }
                (Some(last), Some(total)) if !self.day().too_old(last.at) && !self.dated.contains(&key) => {
                    let sums = self.sums(key, &total, last.at, account.until);
                    let own_at = sums.map_or(last.at, |(_, own_at)| own_at);
                    (sums.map(|(amounts, _)| amounts), own_at, moved(account.base_at, last.at, own_at))
                }
                _ => continue,
            };
            if amounts.is_some() {
                self.set(key, Account { amounts, own_at, base_at, ..account }, false);
            }
        }
    }

    fn set(&mut self, key: Key, account: Account, rose: bool) {
        self.accounts.insert(key, Cow::Owned(account));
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

    /// The same, of those that can be read.
    fn readable_sum(&self, which: impl Fn(&Call) -> bool) -> Amount {
        self.calls.values().filter(|call| which(call)).fold(Amount::default(), |sum, call| match &call.tokens {
            Kept::Whole(tokens) => sum.plus(tokens),
            Kept::Unreadable => sum,
        })
    }

    /// The calls a total of `account` dated `own_at` holds though they are dated
    /// after it: one by one, the largest first, those that fit whole into
    /// `room`, what it has and no call shows. A small one fits by chance
    /// sooner. One that cannot be read is not known to fit.
    fn doubtful(&self, account: &Account, own_at: f64, until: Option<f64>, room: &Amount) -> Option<Doubtful> {
        let until = until?;
        let may_be_held = |call: &Call| call.at > own_at && call.at <= until && !self.runs.is_lost(account.began, call.at);
        let mut doubtful: Vec<(&Key, f64, &Amount)> = self
            .calls
            .iter()
            .filter(|(_, call)| call.model == account.model && may_be_held(call))
            .filter_map(|(key, call)| match &call.tokens {
                Kept::Whole(tokens) => Some((key, call.at, tokens)),
                Kept::Unreadable => None,
            })
            .collect();
        doubtful.sort_by(|a, b| b.2.billed().total_cmp(&a.2.billed()).then(a.1.total_cmp(&b.1)).then(a.0.cmp(b.0)));
        doubtful.into_iter().fold(None, |held: Option<Doubtful>, (_, at, more)| {
            let (tokens, latest) = held.as_ref().map_or((Amount::default(), at), |held| (held.tokens, held.at));
            if more.above(&room.less(&tokens)) {
                return held;
            }
            Some(Doubtful { tokens: tokens.plus(more), at: latest.max(at) })
        })
    }

    /// The amounts of a count whose total was `total` at `own_at`, from what
    /// is booked and remembered, and the date it has with the doubtful calls
    /// it holds; none when that cannot be read.
    fn sums(&mut self, key: Key, total: &Amount, own_at: f64, until: Option<f64>) -> Option<(Amounts, f64)> {
        let account = &self.accounts[&key];
        let (model, began) = (account.model.clone(), account.began);
        let lost = |call: &Call| self.runs.is_lost(began, call.at);
        let after = self.sum(|call| call.at > own_at && call.model == model && !lost(call))?;
        // Calls from before the ledger filed them by model may be this one's.
        let up_to_it = self.sum(|call| call.at > began && call.at <= own_at && (call.model == model || call.model.is_none()) && !lost(call))?;
        let from_totals = self.booked_from_totals(model.as_deref())?;
        // A bucket does not say of which count it is.
        let others = self.accounts.iter().filter(|(other, account)| **other != key && account.model == model);
        let explained = others.filter_map(|(_, account)| account.amounts).fold(Amount::default(), |sum, amounts| sum.plus(&amounts.unexplained));
        let before_base = total.less(&up_to_it.plus(&from_totals));
        let held = self.doubtful(account, own_at, until, &before_base).unwrap_or(Doubtful { tokens: Amount::default(), at: own_at });
        let amounts = Amounts {
            level: total.plus(&after.less(&held.tokens)),
            unexplained: from_totals.less(&explained),
            before_base: before_base.less(&held.tokens),
        };
        self.runs.hold(began, own_at, held.at);
        Some((amounts, held.at))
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
    /// A doubtful one is held if it is `new` and the total has room for it.
    /// What one grows by is not judged: by then the room can be another's.
    ///
    /// One that is lost for a count leaves the level of its account alone. It
    /// is not lost if it is new, may be in the total before the stretch, and
    /// fits into what is unexplained.
    ///
    /// It concerns the accounts whose count had begun. If a total one of them
    /// booked from is dated no earlier, the call comes late, and uses up what
    /// ANY account of the model has unexplained, those that hold it first
    /// and those it is lost for last: each token once.
    pub fn call(&mut self, model: &str, at: f64, spent: &Amount, new: bool) -> Amount {
        let mut accounts: Vec<(&Key, &mut Cow<'_, Account>, Amounts)> = self
            .accounts
            .iter_mut()
            .filter(|(_, account)| account.model.as_deref() == Some(model))
            .filter_map(|(key, account)| account.amounts.map(|amounts| (key, account, amounts)))
            .collect();
        accounts.sort_by(|a, b| older((a.0, a.1), (b.0, b.1)));
        let mut holders = BTreeSet::new();
        for (key, account, amounts) in accounts.iter_mut().filter(|_| new) {
            // Of a base nothing was booked.
            let room = if account.base_at == Some(account.own_at) { &amounts.before_base } else { &amounts.unexplained };
            if account.doubts(at) && !spent.above(room) {
                self.runs.hold(account.began, account.own_at, at);
                account.to_mut().hold_up_to(at);
                self.changed.entry(**key).or_default();
                holders.insert(**key);
            } else if let Some(before) = self.runs.lost_after(account.began, at) {
                if before.until.is_some_and(|until| at <= until) && !spent.above(&amounts.unexplained) {
                    self.runs.hold(account.began, before.ended, at);
                    holders.insert(**key);
                }
            }
        }
        let runs = &self.runs;
        accounts.sort_by_cached_key(|(key, account, _)| (!holders.contains(*key), runs.is_lost(account.began, at)));
        let concerned = |account: &Account| account.began < at && !runs.is_lost(account.began, at);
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
                account.to_mut().amounts = Some(amounts);
                self.changed.entry(*key).or_default();
            }
        }
        covered
    }

    /// A total of the count `key`: what it books.
    pub fn total(&mut self, key: Key, total: &Total<'_>) -> Option<TokenCounts> {
        self.enter(total);
        let account = self.accounts.get(&key)?.clone().into_owned();
        match account.amounts {
            Some(amounts) => self.grow(key, account, amounts, total),
            None => {
                self.end_waiting(key, account, total);
                None
            }
        }
    }

    /// Enter the total in the log of its count. The calls it shows to be lost
    /// leave the level of every account of the count: those before the last
    /// total its level stands on were never in there.
    fn enter(&mut self, total: &Total<'_>) {
        let Some(count) = total.call.tally else { return };
        let Some(lost) = self.runs.enter(&count, total.call.at) else { return };
        let of_it: Vec<_> =
            self.accounts.iter().filter(|(_, account)| account.began == count.began).map(|(key, account)| (*key, account.clone())).collect();
        for (key, account) in of_it {
            let Some(amounts) = account.amounts else { continue };
            let gone = self.readable_sum(|call| call.at > account.own_at && lost.has(call.at) && call.model == account.model);
            if gone != Amount::default() {
                let amounts = Some(Amounts { level: amounts.level.less(&gone), ..amounts });
                self.set(key, Account { amounts, ..account.into_owned() }, false);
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
        let (ends, repeats) = (day.ends_waiting(&account, &reported, at), !day.too_old(at) && day.repeats(&account, &reported, at));
        let amounts = if ends { self.sums(key, &reported, at, total.until()) } else { None };
        let next = match (amounts, &account.last) {
            (Some((amounts, own_at)), _) => {
                let last = Some(KnownTotal { at: own_at.max(total.behind), tokens });
                let base_at = self.base_after_waiting(&account, own_at);
                Account { last, own_at, until: total.until(), base_at, amounts: Some(amounts), ..account.clone() }
            }
            (None, Some(last)) if repeats => {
                Account { last: Some(KnownTotal { at: last.at, tokens }), ..account.clone() }
            }
            (None, last) => {
                let latest = last.as_ref().map_or(at, |last| last.at.max(at)).max(total.behind);
                let until = if rose { total.until() } else { account.until };
                Account { last: Some(KnownTotal { at: latest, tokens }), own_at: account.own_at.max(at), until, ..account.clone() }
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
    fn grow(&mut self, key: Key, account: Account, mut amounts: Amounts, total: &Total<'_>) -> Option<TokenCounts> {
        let (as_one, at) = (writes_as_one(&total.call.tokens.counts()), total.call.at);
        let reported = Amount::of_total(&as_one);
        // The level may hold calls the total could not: those dated later
        // than it, but none an earlier total held already. One that cannot be
        // read stays in: that books too little, and the next total that holds
        // it makes it good.
        let own_at = at.max(account.own_at);
        let later = self.readable_sum(|call| call.at > own_at && call.model == account.model && !self.runs.is_lost(account.began, call.at));
        let then = amounts.level.less(&later);
        let rose = reported.above(&account.total().unwrap_or_default());
        let held = if rose { self.doubtful(&account, own_at, total.until(), &reported.less(&then)) } else { None };
        let then = held.as_ref().map_or(then, |held| then.plus(&held.tokens));
        let growth = reported.less(&then);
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
        let held_to = held.map_or(own_at, |held| held.at);
        self.runs.hold(account.began, own_at, held_to);
        let base_at = if books { account.base_at } else { moved(account.base_at.map(|base| base.max(at)), own_at, held_to) };
        let booked = books && growth.billed() > 0.0;
        if booked {
            amounts.unexplained = amounts.unexplained.plus(&growth);
        } else if !books {
            amounts.before_base = amounts.before_base.plus(&growth);
        }
        let last = Some(KnownTotal { at: held_to.max(total.behind), tokens: Kept::Whole(tokens) });
        self.set(key, Account { last, own_at: held_to, until: total.until(), base_at, amounts: Some(amounts), ..account }, true);
        booked.then(|| growth.counts())
    }

    /// What the batch changed: the accounts, and the log of their counts.
    pub fn changes(self) -> (Vec<AccountChange>, Vec<RunChange>) {
        let Accounts { mut accounts, changed, runs, held, .. } = self;
        let change = |(key, rose)| accounts.remove(&key).map(|account| AccountChange { key, account: account.into_owned(), rose });
        (changed.into_iter().filter_map(change).collect(), runs.changes_since(held.runs))
    }
}

/// A running total with its cache writes held as one class, as it is
/// remembered: `cache_write` the sum of both durations, `cache_write_1h` the
/// hour-long share it says it knows.
fn writes_as_one(counts: &TokenCounts) -> TokenCounts {
    let writes = counts.cache_write.unwrap_or(0.0) + counts.cache_write_1h.unwrap_or(0.0);
    TokenCounts { cache_write: Some(writes), ..counts.clone() }
}
