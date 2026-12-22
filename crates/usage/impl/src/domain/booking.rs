//! What a batch of calls adds to the ledger. Two steps, with a read between
//! them: [`Needs::of`] names the facts the batch is decided by, and
//! [`decide`] turns them into the exact changes. Neither knows a store.
//!
//! The unit of account is one provider API call, booked ONCE. Three rules
//! make it so:
//!
//! 1. A call older than the first time the deck saw its session is not
//!    booked. A fork copies its source's calls into the new session with
//!    their original times, so this drops every copy, for every agent —
//!    including the ones whose copies carry fresh ids. It also drops what a
//!    session spent before KeepDeck watched it (user decision 2026-11-08).
//! 2. A call older than [`HORIZON_MS`] is not booked: its memory may be gone.
//! 3. A call booked before books only its GROWTH, class by class. A store
//!    writes one call several times as it streams, a file is read again
//!    after a restart, two processes write one session: each time, only what
//!    is new counts, and a plain repeat counts nothing.
//!
//! A RUNNING TOTAL counts everything a session spent on one model since its
//! count began: the calls the ledger booked one by one, and what no call
//! record shows. Its first sighting is its base, since the ledger cannot tell
//! what it held before the deck watched — unless the count began when the
//! deck first saw the session. From then on each larger total books its
//! growth, less what the session's calls of that model booked in between,
//! class by class and never below nothing. A total from before the deck saw
//! the session, or before the ledger kept totals at all, only moves the base,
//! and so does the first total after a base set before then. A count another
//! session already reported is inherited however young it is.
//!
//! A total that did not grow does not move its date: calls dated before it
//! may not be in it yet, and would be booked again with the total that holds
//! them. One exception: a base from before the ledger kept totals, met again
//! at the same value since, moves to exactly the moment it began to keep
//! them.
//!
//! Two limits. A total that grew, but does not yet hold a call dated before
//! it, can still have that call booked again. And when an agent's process is
//! killed, none of its calls reach the total: what the session later spends
//! that no call shows is then booked too low, by up to the sum of them.
//!
//! WHAT CANNOT BE READ BACK is taken for booked already: that can miss a
//! growth, and never counts anything twice.

#[cfg(test)]
mod tests;

use std::collections::BTreeMap;

use serde::Serialize;

use crate::domain::model::{Place, TokenCounts, TokenKind, UsageCall, TOKEN_KINDS};
use crate::domain::pricing::Journal;

use super::key::Key;

/// How far back a call can still be booked, and so how long a booked one has
/// to be remembered (user decision 2026-11-08: 90 days).
pub const HORIZON_MS: f64 = 90.0 * 24.0 * 60.0 * 60.0 * 1000.0;

/// How long before the deck first saw a session its count may have begun and
/// still count from zero: an agent the deck starts begins its count a moment
/// before the deck accepts the session. The ledger cannot check that it saw
/// every call since a count began, so the window is as short as such a
/// session needs: what it can let in is a minute's spend.
pub const FRESH_TOTAL_MS: f64 = 60.0 * 1000.0;

/// Calls one pane reported for one session, to book together.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Batch {
    pub agent: String,
    pub session: String,
    pub place: Place,
    /// When the first of its calls arrived, unix ms: a call made while the
    /// others were gathered is newer than this.
    pub captured_at: f64,
    pub calls: Vec<UsageCall>,
}

/// What must be known before a batch is decided.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Needs {
    pub calls: Vec<Key>,
    pub totals: Vec<TotalNeed>,
}

/// One running total, and the calls it is set against.
#[derive(Clone, Debug, PartialEq)]
pub struct TotalNeed {
    pub key: Key,
    pub began: f64,
    pub model: String,
    /// While no total of this count is remembered: its calls are wanted from
    /// here on. When one is, they are wanted after its date.
    pub from: f64,
}

/// Something remembered: as it was, or there and past reading.
#[derive(Clone, Debug, PartialEq)]
pub enum Kept<T> {
    Whole(T),
    Unreadable,
}

/// A remembered call.
#[derive(Clone, Debug, PartialEq)]
pub struct KnownCall {
    /// It was booked for the batch's own session.
    pub ours: bool,
    pub at: f64,
    /// Absent for one booked before calls were filed by model.
    pub model: Option<String>,
    pub tokens: TokenCounts,
}

/// The last total remembered of a count.
#[derive(Clone, Debug, PartialEq)]
pub struct KnownTotal {
    /// The calls up to here were set against it: its own date, or that of a
    /// later call its batch reported before it.
    pub at: f64,
    /// Its own date.
    pub own_at: f64,
    /// The date of its base, the figure nothing up to it was booked from: when
    /// the count began, for one seen from its start; else the date of the last
    /// total that only set or moved the base. None where that is not known.
    pub base_at: Option<f64>,
    pub tokens: TokenCounts,
}

/// A call of the session, as a total is set against it.
#[derive(Clone, Debug, PartialEq)]
pub struct SessionCall {
    pub key: Key,
    pub at: f64,
    pub model: String,
    pub tokens: Kept<TokenCounts>,
}

/// What is known of a [`TotalNeed`].
#[derive(Clone, Debug, PartialEq)]
pub struct TotalFacts {
    pub last: Option<Kept<KnownTotal>>,
    /// Another session reported a count that began at the same instant.
    pub inherited: bool,
}

/// Since when a session's calls and totals count.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Since {
    /// When the deck first saw the session.
    pub first_seen: f64,
    /// When the ledger began to keep running totals: calls booked earlier
    /// were not filed by model, so no total can be set against them.
    pub totals: f64,
}

/// The answer to a batch's [`Needs`], all of one moment.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Facts {
    /// The calls remembered, of those asked for.
    pub calls: BTreeMap<Key, Kept<KnownCall>>,
    pub totals: BTreeMap<Key, TotalFacts>,
    /// The session's calls the totals are set against: of each one's model,
    /// from as far back as its need says.
    pub session_calls: Vec<SessionCall>,
}

/// A call to remember: a new one whole, a known one with its new counts —
/// it keeps the date, the session and the model it was first booked with.
#[derive(Clone, Debug, PartialEq)]
pub struct CallChange {
    pub key: Key,
    /// It is remembered as the batch's own session's.
    pub ours: bool,
    /// The date it is remembered with.
    pub at: f64,
    pub model: String,
    pub tokens: TokenCounts,
}

/// The total to remember of a count.
#[derive(Clone, Debug, PartialEq)]
pub struct TotalChange {
    pub key: Key,
    pub model: String,
    pub began: f64,
    pub last: KnownTotal,
}

/// What an entry was booked from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Call,
    Total,
}

/// One figure the ledger gains.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub source: Source,
    pub key: Key,
    /// What its call or total is remembered at with it: with the key, it
    /// tells this growth from every other one.
    pub remembered: TokenCounts,
    pub at: f64,
    pub model: String,
    pub mode: String,
    pub tier: u64,
    pub tokens: TokenCounts,
    /// Provider calls it adds: none for a known call's growth, nor for a
    /// total, which is an unknown number of them.
    pub calls: u32,
}

/// All a batch changes, in the order it is written: a later change of a key
/// replaces the one before.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Changes {
    pub calls: Vec<CallChange>,
    pub totals: Vec<TotalChange>,
    pub entries: Vec<Entry>,
}

/// Whose the calls of a report are: the session it names, for a late report
/// of the one its pane just left is that session's; else the one the pane
/// held as it came. With neither they wait in the agent's file, which is
/// read again once the pane has a session.
pub fn owner(named: Option<String>, held: Option<String>) -> Option<String> {
    named.or(held)
}

impl Needs {
    pub fn of(batch: &Batch) -> Needs {
        let mut needs = Needs::default();
        for call in &batch.calls {
            let Some(count) = call.tally else {
                let key = Key::of_call(&batch.agent, &call.id);
                if !needs.calls.contains(&key) {
                    needs.calls.push(key);
                }
                continue;
            };
            let key = Key::of_total(&batch.agent, &batch.session, &call.id);
            let from = count.began.min(call.at);
            match needs.totals.iter_mut().find(|need| need.key == key && need.model == call.booked_model()) {
                Some(need) => need.from = need.from.min(from),
                None => needs.totals.push(TotalNeed { key, began: count.began, model: call.booked_model(), from }),
            }
        }
        needs
    }
}

/// A running total as its batch reported it.
struct Total<'a> {
    call: &'a UsageCall,
    began: f64,
    /// The latest instant the total closes: its own date, or a call its
    /// batch reported before it that is later — the row that dates a total
    /// can be older than the last call it holds.
    covers: f64,
}

/// The session's calls as the batch leaves them.
struct Booked {
    at: f64,
    model: Option<String>,
    tokens: Kept<TokenCounts>,
}

/// A batch while it is decided: the facts, and what it changed of them.
struct Deciding<'a> {
    batch: &'a Batch,
    since: Since,
    facts: &'a Facts,
    known: BTreeMap<Key, Kept<KnownCall>>,
    ours: BTreeMap<Key, Booked>,
    totals: BTreeMap<Key, Option<Kept<KnownTotal>>>,
    changes: Changes,
}

/// What `batch` changes, given `facts`; `journal` tells the price tier a
/// call's prompt falls in.
pub fn decide(batch: &Batch, since: Since, facts: &Facts, journal: &Journal) -> Changes {
    let booked = |call: &SessionCall| Booked { at: call.at, model: Some(call.model.clone()), tokens: call.tokens.clone() };
    let mut deciding = Deciding {
        batch,
        since,
        facts,
        known: facts.calls.clone(),
        ours: facts.session_calls.iter().map(|call| (call.key, booked(call))).collect(),
        totals: facts.totals.iter().map(|(key, total)| (*key, total.last.clone())).collect(),
        changes: Changes::default(),
    };
    // Calls first, totals after: a total counts the calls of every file of
    // the session, and a subagent's file read in the same tick may come after
    // the root's in the batch — set against a total before it was booked, its
    // calls would count twice.
    let mut latest = f64::NEG_INFINITY;
    let mut totals = Vec::new();
    for call in &batch.calls {
        match call.tally {
            Some(count) => totals.push(Total { call, began: count.began, covers: call.at.max(latest) }),
            None => {
                latest = latest.max(call.at);
                deciding.call(call, journal);
            }
        }
    }
    for total in &totals {
        deciding.total(total);
    }
    deciding.changes
}

impl Deciding<'_> {
    fn past_the_horizon(&self, at: f64) -> bool {
        at < self.batch.captured_at - HORIZON_MS
    }

    fn call(&mut self, call: &UsageCall, journal: &Journal) {
        if call.at <= self.since.first_seen || self.past_the_horizon(call.at) {
            return;
        }
        let key = Key::of_call(&self.batch.agent, &call.id);
        let model = call.booked_model();
        let reported = call.tokens.counts();
        let (known, growth, tokens) = match self.known.get(&key) {
            Some(Kept::Unreadable) => return,
            Some(Kept::Whole(known)) => {
                let (growth, tokens) = grown(&known.tokens, &reported);
                if growth.is_empty() {
                    return;
                }
                (Some(known.clone()), growth, tokens)
            }
            None => (None, reported.clone(), reported.clone()),
        };
        let calls = u32::from(known.is_none());
        let remembered = match known {
            Some(known) => KnownCall { tokens, ..known },
            None => KnownCall { ours: true, at: call.at, model: Some(model.clone()), tokens },
        };
        if remembered.ours {
            let (at, model) = (remembered.at, remembered.model.clone());
            self.ours.insert(key, Booked { at, model, tokens: Kept::Whole(remembered.tokens.clone()) });
        }
        self.changes.calls.push(CallChange { key, ours: remembered.ours, at: remembered.at, model: model.clone(), tokens: remembered.tokens.clone() });
        self.changes.entries.push(Entry {
            source: Source::Call,
            key,
            remembered: remembered.tokens.clone(),
            at: call.at,
            tier: journal.tier_of(&model, call.at, reported.prompt()),
            model,
            mode: call.mode.clone().unwrap_or_default(),
            tokens: growth,
            calls,
        });
        self.known.insert(key, Kept::Whole(remembered));
    }

    fn total(&mut self, total: &Total<'_>) {
        let Total { call, began, covers } = *total;
        let Since { first_seen, totals: since } = self.since;
        let key = Key::of_total(&self.batch.agent, &self.batch.session, &call.id);
        let reported = writes_as_one(&call.tokens.counts());
        let inherited = self.facts.totals.get(&key).is_some_and(|total| total.inherited);
        let fresh = !inherited && began >= (first_seen - FRESH_TOTAL_MS).max(since) && !self.past_the_horizon(began);
        let base = match self.totals.get(&key).cloned().flatten() {
            Some(Kept::Whole(last)) => last,
            None if fresh => KnownTotal { at: began, own_at: began, base_at: Some(began), tokens: TokenCounts::default() },
            None | Some(Kept::Unreadable) => {
                let base = KnownTotal { at: call.at, own_at: call.at, base_at: Some(call.at), tokens: reported };
                return self.remember(key, total, base);
            }
        };
        let (growth, tokens) = grown(&base.tokens, &reported);
        if growth.is_empty() {
            if base.at < since && call.at >= since {
                self.remember(key, total, KnownTotal { at: since, base_at: Some(since), ..base });
            }
            return;
        }
        let own_at = base.own_at.max(call.at);
        let grown = KnownTotal { at: base.at.max(covers), own_at, base_at: base.base_at, tokens: tokens.clone() };
        let moved = KnownTotal { base_at: Some(own_at), ..grown.clone() };
        // A base set before the ledger kept totals spans calls it filed under
        // no model: what the count grew from there cannot be set against them.
        if call.at <= first_seen.max(since) || base.at < since || self.past_the_horizon(call.at) {
            return self.remember(key, total, moved);
        }
        let model = call.booked_model();
        let Some(shown) = self.booked_between(&model, base.at, covers) else {
            return self.remember(key, total, moved);
        };
        self.remember(key, total, grown);
        let left = beyond(&growth, &shown);
        if left.billed() <= 0.0 {
            return;
        }
        self.changes.entries.push(Entry {
            source: Source::Total,
            key,
            remembered: tokens,
            at: call.at,
            model,
            mode: call.mode.clone().unwrap_or_default(),
            // Many requests' sum: no one prompt to cross a tier with.
            tier: 0,
            tokens: left,
            calls: 0,
        });
    }

    fn remember(&mut self, key: Key, total: &Total<'_>, last: KnownTotal) {
        self.totals.insert(key, Some(Kept::Whole(last.clone())));
        self.changes.totals.push(TotalChange { key, model: total.call.booked_model(), began: total.began, last });
    }

    /// What the session's calls of `model` dated after `from` and up to `to`
    /// were booked at; none when one of them cannot be read.
    fn booked_between(&self, model: &str, from: f64, to: f64) -> Option<TokenCounts> {
        let mut sum = TokenCounts::default();
        for call in self.ours.values().filter(|call| call.model.as_deref() == Some(model) && call.at > from && call.at <= to) {
            match &call.tokens {
                Kept::Whole(tokens) => sum.add(tokens),
                Kept::Unreadable => return None,
            }
        }
        Some(sum)
    }
}

/// What `now` counts beyond `was`, class by class, and the higher of the two
/// in each.
fn grown(was: &TokenCounts, now: &TokenCounts) -> (TokenCounts, TokenCounts) {
    let mut growth = TokenCounts::default();
    let mut highest = was.clone();
    for kind in TOKEN_KINDS {
        let (before, after) = (was.get(kind).unwrap_or(0.0), now.get(kind).unwrap_or(0.0));
        if after > before {
            growth.set(kind, Some(after - before));
            highest.set(kind, Some(after));
        }
    }
    (growth, highest)
}

/// A running total with its cache writes held as one class: `cache_write`
/// the sum of both durations, `cache_write_1h` the hour-long share it says it
/// knows. A total that cannot tell its writes apart (claude before 2.1.311)
/// counts them all as five-minute ones while its calls file the hour-long
/// ones apart, and one that learns the split moves its past from one class to
/// the other.
fn writes_as_one(counts: &TokenCounts) -> TokenCounts {
    let mut merged = counts.clone();
    merged.cache_write = Some(counts.cache_write.unwrap_or(0.0) + counts.cache_write_1h.unwrap_or(0.0));
    merged
}

/// What a total's `growth` holds beyond the calls `shown`, class by class and
/// never below nothing. Its writes are one class (see [`writes_as_one`]): the
/// ones left are that sum's growth less every write the calls booked, and the
/// hour-long share of them is what the hour-long count grew past the calls'
/// own — never more than the whole.
fn beyond(growth: &TokenCounts, shown: &TokenCounts) -> TokenCounts {
    let of = |counts: &TokenCounts, kind: TokenKind| counts.get(kind).unwrap_or(0.0);
    let mut left = TokenCounts::default();
    for kind in TOKEN_KINDS {
        let rest = of(growth, kind) - of(shown, kind);
        if rest > 0.0 {
            left.set(kind, Some(rest));
        }
    }
    let (all, hour_long) = (TokenKind::CacheWrite, TokenKind::CacheWrite1h);
    let writes = (of(growth, all) - of(shown, all) - of(shown, hour_long)).max(0.0);
    let hour = (of(growth, hour_long) - of(shown, hour_long)).clamp(0.0, writes);
    left.cache_write = (writes - hour > 0.0).then_some(writes - hour);
    left.cache_write_1h = (hour > 0.0).then_some(hour);
    left.total = Some(left.billed());
    left
}
