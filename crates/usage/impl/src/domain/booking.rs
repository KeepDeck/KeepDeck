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
//! record shows. It books only the second, whatever order its file and the
//! calls' are read in: [`account`] tells the two apart.
//!
//! A process of the agent that was killed left no total: [`runs`] tells which
//! calls no total will ever hold.
//!
//! WHAT CANNOT BE READ BACK is taken for booked already: that can miss a
//! growth, and never counts anything twice.

pub mod account;
pub mod amount;
pub mod runs;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;

use crate::domain::model::{Place, TokenCounts, UsageCall, TOKEN_KINDS};
use crate::domain::pricing::Journal;

use self::account::{Account, AccountChange, Accounts, CountNeed, Growth, Total};
use self::amount::Amount;
use self::runs::{RunChange, Runs};
use super::bucket::{Bucket, Slot};
use super::key::Key;

/// How far back a call can still be booked, and so how long a booked one has
/// to be remembered (user decision 2026-11-08: 90 days).
pub const HORIZON_MS: f64 = 90.0 * 24.0 * 60.0 * 60.0 * 1000.0;

/// How long before the deck first saw a session its count may have begun and
/// still count from zero: an agent the deck starts begins its count a moment
/// before the deck accepts the session. The ledger cannot check that it saw
/// every call since a count began, so the window is as short as such a
/// session needs: what it can let in is a minute's spend.
const FRESH_TOTAL_MS: f64 = 60.0 * 1000.0;

/// Whether a count that began then may count from zero for a session the deck
/// first saw at `first_seen`.
pub fn may_count_from_zero(began: f64, first_seen: f64) -> bool {
    began >= first_seen - FRESH_TOTAL_MS
}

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

/// What is held of the batch's session, as last loaded and booked since.
#[derive(Clone, Debug, PartialEq)]
pub struct Held<'a> {
    pub since: Since,
    pub buckets: &'a BTreeMap<Slot, Bucket>,
    /// The buckets that are there and cannot be read.
    pub unreadable: Vec<&'a Slot>,
    pub accounts: &'a BTreeMap<Key, Account>,
    pub runs: &'a Runs,
    /// When the counts began that other sessions reported and may have
    /// counted from zero: one of them is inherited, however young it is. A
    /// fork goes on with the count of its source; seen long after that began,
    /// it leaves the count to the source, whichever is read first.
    pub elsewhere: Vec<f64>,
}

/// What must be read before a batch is decided.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Needs {
    pub calls: Vec<Key>,
    pub counts: Vec<CountNeed>,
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

/// The last total remembered of a count, its writes held as one class.
#[derive(Clone, Debug, PartialEq)]
pub struct KnownTotal {
    /// Its own date, or that of a later call its batch reported before it: an
    /// older build takes the calls up to here for held by it.
    pub at: f64,
    pub tokens: Kept<TokenCounts>,
}

/// A call of the session, as a total is set against it.
#[derive(Clone, Debug, PartialEq)]
pub struct SessionCall {
    pub key: Key,
    pub at: f64,
    /// Absent for one booked before calls were filed by model.
    pub model: Option<String>,
    pub tokens: Kept<TokenCounts>,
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
    /// The counts whose total has exactly the date of a remembered call.
    pub dated: BTreeSet<Key>,
    /// The session's calls the counts asked for.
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
    pub accounts: Vec<AccountChange>,
    pub runs: Vec<RunChange>,
    pub entries: Vec<Entry>,
}

impl Changes {
    /// Whether the batch said anything the ledger did not hold: amounts that
    /// had to be worked out anew are no news. A total new to the log is: were
    /// it missing there, a later one could not tell what was lost.
    pub fn tell_something(&self) -> bool {
        let of_totals = self.accounts.iter().any(|change| change.rose) || self.runs.iter().any(|change| change.new);
        of_totals || !self.calls.is_empty() || !self.entries.is_empty()
    }
}

/// Whose the calls of a report are: the session it names, for a late report
/// of the one its pane just left is that session's; else the one the pane
/// held as it came. With neither they wait in the agent's file, which is
/// read again once the pane has a session.
pub fn owner(named: Option<String>, held: Option<String>) -> Option<String> {
    named.or(held)
}

impl Batch {
    /// Whether a running total is among its calls.
    pub fn has_total(&self) -> bool {
        self.calls.iter().any(|call| call.tally.is_some())
    }
}

impl Needs {
    pub fn of(batch: &Batch, held: &Held<'_>) -> Needs {
        let mut calls = Vec::new();
        for call in batch.calls.iter().filter(|call| call.tally.is_none()) {
            let key = Key::of_call(&batch.agent, &call.id);
            if !calls.contains(&key) {
                calls.push(key);
            }
        }
        Needs { calls, counts: account::needs(batch, held) }
    }
}

/// A batch while it is decided: the facts, and what it changed of them.
struct Deciding<'a> {
    batch: &'a Batch,
    since: Since,
    known: BTreeMap<Key, Kept<KnownCall>>,
    accounts: Accounts<'a>,
    changes: Changes,
}

/// What `batch` changes, given what is `held` and the `facts`; `journal`
/// tells the price tier a call's prompt falls in.
pub fn decide(batch: &Batch, held: &Held<'_>, facts: &Facts, journal: &Journal) -> Changes {
    let mut deciding = Deciding {
        batch,
        since: held.since,
        known: facts.calls.clone(),
        accounts: Accounts::new(batch, held, facts),
        changes: Changes::default(),
    };
    deciding.accounts.begin();
    // Calls first, totals after: a total counts the calls of every file of
    // the session, and a subagent's file read in the same tick may come after
    // the root's in the batch.
    let mut behind = f64::NEG_INFINITY;
    let mut totals = Vec::new();
    for call in &batch.calls {
        match call.tally {
            Some(_) => totals.push(Total { call, behind }),
            None => {
                deciding.call(call, journal);
                if let Some(Kept::Whole(known)) = deciding.known.get(&Key::of_call(&batch.agent, &call.id)) {
                    behind = behind.max(known.at);
                }
            }
        }
    }
    for total in &totals {
        deciding.total(total);
    }
    (deciding.changes.accounts, deciding.changes.runs) = deciding.accounts.changes();
    deciding.changes
}

impl Deciding<'_> {
    fn call(&mut self, call: &UsageCall, journal: &Journal) {
        if call.at <= self.since.first_seen || call.at < self.batch.captured_at - HORIZON_MS {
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
            self.accounts.remember(key, remembered.at, remembered.model.clone(), &remembered.tokens);
        }
        self.changes.calls.push(CallChange { key, ours: remembered.ours, at: remembered.at, model: model.clone(), tokens: remembered.tokens.clone() });
        let spent = Amount::of(&growth);
        let covered = self.accounts.call(&model, remembered.at, &spent, calls > 0);
        let left = match covered == Amount::default() {
            true => Some(growth),
            false => Some(spent.less(&covered)).filter(|left| left.billed() > 0.0).map(|left| left.counts()),
        };
        if let Some(tokens) = left {
            self.book(Entry {
                source: Source::Call,
                key,
                remembered: remembered.tokens.clone(),
                at: call.at,
                tier: journal.tier_of(&model, call.at, reported.prompt()),
                model,
                mode: call.mode.clone().unwrap_or_default(),
                tokens,
                calls,
            });
        }
        self.known.insert(key, Kept::Whole(remembered));
    }

    fn total(&mut self, total: &Total<'_>) {
        let call = total.call;
        let key = Key::of_total(&self.batch.agent, &self.batch.session, &call.id);
        let Some(Growth { tokens, remembered }) = self.accounts.total(key, total) else { return };
        self.book(Entry {
            source: Source::Total,
            key,
            remembered,
            at: call.at,
            model: call.booked_model(),
            mode: call.mode.clone().unwrap_or_default(),
            // Many requests' sum: no one prompt to cross a tier with.
            tier: 0,
            tokens,
            calls: 0,
        });
    }

    fn book(&mut self, entry: Entry) {
        self.accounts.book(entry.at, &entry.model, &entry.tokens);
        self.changes.entries.push(entry);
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
