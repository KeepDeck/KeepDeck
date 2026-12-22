//! For tests: the store as it lies on disk, in memory. It takes a write
//! whole, and only at the mark it was decided on.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use super::*;
use crate::domain::booking::account::Account;
use crate::domain::booking::runs::Runs;
use crate::domain::booking::{Entry, Kept, KnownCall, SessionCall};
use crate::domain::model::{CallTokens, Tally, TokenCounts, UsageCall};

pub const MINUTE: f64 = 60_000.0;
pub const DAY: f64 = 24.0 * 60.0 * MINUTE;
/// When the store began to keep totals.
pub const MADE: f64 = 1_000.0 * DAY;

pub fn session(id: &str) -> Session {
    Session { agent: "claude".into(), id: id.into() }
}

pub fn place() -> Place {
    Place {
        workspace_id: "ws".into(),
        workspace_name: "Workspace".into(),
        workspace_cwd: "/w".into(),
        pane_id: "pane-1".into(),
        pane_name: "claude".into(),
        worktree: None,
        team: None,
    }
}

pub fn call(id: &str, at: f64, output: f64) -> UsageCall {
    let tokens = CallTokens { output, ..CallTokens::default() };
    UsageCall { id: id.into(), at, provider: "anthropic".into(), model: "opus".into(), mode: None, tokens, tally: None }
}

/// The total of the count that began then: one count, one id.
pub fn total(at: f64, began: f64, output: f64) -> UsageCall {
    UsageCall { tally: Some(Tally { began, ..Tally::default() }), ..call(&format!("total {began}"), at, output) }
}

#[derive(Clone, Debug)]
pub struct Remembered {
    pub session: Session,
    pub at: f64,
    pub model: Option<String>,
    pub tokens: Kept<TokenCounts>,
}

#[derive(Clone, Debug)]
pub struct Disk {
    pub revision: i64,
    pub version: i64,
    pub totals_since: f64,
    pub seen: BTreeMap<Session, f64>,
    pub calls: BTreeMap<Key, Remembered>,
    pub accounts: BTreeMap<Key, (Session, Account)>,
    pub runs: BTreeMap<Session, Runs>,
    pub buckets: BTreeMap<(Session, Slot), Bucket>,
    pub unreadable: BTreeMap<(Session, Slot), i64>,
    pub count_sum: Option<i64>,
    pub aside: Vec<Arc<Batch>>,
    pub rows_aside: u64,
    pub journal: Journal,
    pub looked: Looked,
    pub pruned: Vec<f64>,
    pub teams_filled: bool,
    pub corrections: BTreeMap<i64, Correction>,
    pub unread_decision: i64,
    pub ends: BTreeMap<Session, Arc<UnreadEnd>>,
    /// The sessions with a total that had the date of a call when its amounts
    /// were emptied: the next one then books nothing, a limit of the rule.
    pub waited: BTreeSet<Session>,
}

impl Default for Disk {
    fn default() -> Disk {
        Disk {
            revision: 0,
            version: 0,
            totals_since: MADE,
            seen: BTreeMap::new(),
            calls: BTreeMap::new(),
            accounts: BTreeMap::new(),
            runs: BTreeMap::new(),
            buckets: BTreeMap::new(),
            unreadable: BTreeMap::new(),
            count_sum: None,
            aside: Vec::new(),
            rows_aside: 0,
            journal: Journal::default(),
            looked: Looked::default(),
            pruned: Vec::new(),
            teams_filled: false,
            corrections: BTreeMap::new(),
            unread_decision: 0,
            ends: BTreeMap::new(),
            waited: BTreeSet::new(),
        }
    }
}

impl Disk {
    pub fn mark(&self) -> Mark {
        Mark { revision: self.revision, version: self.version }
    }

    pub fn contents(&self) -> Contents {
        let spent = |session: &Session, first_seen: f64| Spent {
            first_seen,
            newest_call: self.calls.values().filter(|call| call.session == *session).map(|call| call.at).reduce(f64::max),
            buckets: self.buckets.iter().filter(|((of, _), _)| of == session).map(|((_, slot), bucket)| (slot.clone(), bucket.clone())).collect(),
            accounts: self.accounts.iter().filter(|(_, (of, _))| of == session).map(|(key, (_, account))| (*key, account.clone())).collect(),
            runs: self.runs.get(session).cloned().unwrap_or_default(),
        };
        Contents {
            sessions: self.seen.iter().map(|(session, at)| (session.clone(), Arc::new(spent(session, *at)))).collect(),
            unreadable: self.unreadable.clone(),
            count_sum: self.count_sum,
            journal: Arc::new(self.journal.clone()),
            catalogue: self.looked.clone(),
            totals_since: self.totals_since,
            per_model_since: None,
            teams_filled: self.teams_filled,
            corrections: self.corrections.clone(),
            unread_decision: self.unread_decision,
            ends: self.ends.clone(),
            held_back: self.aside.len() as u64 + self.rows_aside,
        }
    }

    pub fn facts(&self, session: &Session, needs: &Needs) -> Facts {
        let known = |key: &Key| {
            let Remembered { session: of, at, model, tokens } = self.calls.get(key)?;
            Some((*key, match tokens {
                Kept::Whole(tokens) => Kept::Whole(KnownCall { ours: of == session, at: *at, model: model.clone(), tokens: tokens.clone() }),
                Kept::Unreadable => Kept::Unreadable,
            }))
        };
        let mut facts = Facts { calls: needs.calls.iter().filter_map(known).collect(), ..Facts::default() };
        for need in &needs.counts {
            let dated = need.dated.is_some_and(|at| self.calls.values().any(|call| call.at == at));
            if dated {
                facts.dated.insert(need.key);
            }
            if dated && need.only_undated {
                continue;
            }
            for (key, call) in &self.calls {
                let wanted = call.session == *session && call.model.as_ref().is_none_or(|model| *model == need.model) && call.at >= need.from;
                if wanted && !facts.session_calls.iter().any(|known| known.key == *key) {
                    facts.session_calls.push(SessionCall { key: *key, at: call.at, model: call.model.clone(), tokens: call.tokens.clone() });
                }
            }
        }
        facts
    }

    pub fn calls(&self, of: &BTreeMap<Session, f64>) -> BTreeMap<Session, Vec<SessionCall>> {
        let known = |(key, call): (&Key, &Remembered)| SessionCall { key: *key, at: call.at, model: call.model.clone(), tokens: call.tokens.clone() };
        let after = |(session, after): (&Session, &f64)| {
            let calls = self.calls.iter().filter(|(_, call)| call.session == *session && call.at > *after);
            (session.clone(), calls.map(known).collect())
        };
        of.iter().map(after).collect()
    }

    /// Whether the write landed.
    pub fn write(&mut self, mark: Mark, write: &Write, count_sum: CountSum) -> bool {
        if mark != self.mark() {
            return false;
        }
        self.revision += 1;
        match count_sum {
            CountSum::Set(sum) => self.count_sum = Some(sum),
            CountSum::Leave => {}
            CountSum::Remove => self.count_sum = None,
        }
        match write {
            Write::Seen(seen) => {
                for (session, at) in seen {
                    self.seen.entry(session.clone()).or_insert(*at);
                }
            }
            Write::Book(booking) => {
                for call in &booking.changes.calls {
                    let tokens = Kept::Whole(call.tokens.clone());
                    let new = Remembered { session: booking.session.clone(), at: call.at, model: Some(call.model.clone()), tokens: tokens.clone() };
                    self.calls.entry(call.key).and_modify(|held| held.tokens = tokens).or_insert(new);
                }
                for change in &booking.changes.accounts {
                    self.accounts.insert(change.key, (booking.session.clone(), change.account.clone()));
                }
                for change in &booking.changes.runs {
                    self.runs.entry(booking.session.clone()).or_default().keep(change.process);
                }
                for (slot, bucket) in &booking.buckets {
                    self.buckets.insert((booking.session.clone(), slot.clone()), bucket.clone());
                }
            }
            Write::SetBatchAside(batch) => self.aside.push(batch.clone()),
            Write::SetBucketsAside(slots) => {
                self.unreadable.retain(|at, _| !slots.contains(at));
                self.rows_aside += slots.len() as u64;
            }
            Write::Recount => self.empty_amounts(),
            Write::Prices { rows, looked } => {
                self.journal = self.journal.with(rows);
                self.looked = looked.clone();
            }
            Write::Prune { before } => self.pruned.push(*before),
            Write::Teams(filling) => {
                for (at, team) in &filling.teams {
                    if let Some(bucket) = self.buckets.get_mut(at) {
                        bucket.place.team.get_or_insert_with(|| team.clone());
                    }
                }
                self.teams_filled |= filling.done;
            }
            Write::Correct(correcting) => {
                for (at, tokens) in &correcting.buckets {
                    self.buckets.get_mut(at).expect("it was there to be corrected").tokens = tokens.clone();
                }
                self.corrections.extend(correcting.corrections.clone());
                for (session, account) in self.accounts.values_mut() {
                    if account.model.as_ref().is_some_and(|model| correcting.anew.contains(&(session.clone(), model.clone()))) {
                        account.amounts = None;
                    }
                }
            }
            Write::Forget { before } => {
                self.calls.retain(|_, call| call.at >= *before);
                for (_, account) in self.accounts.values_mut() {
                    account.last = account.last.take().filter(|last| last.at >= *before);
                }
                // The older build kept nothing else of a count.
                self.accounts.retain(|_, (_, account)| account.last.is_some() || account.model.is_some());
            }
            Write::Ends(changed) => {
                for (session, end) in changed {
                    match end {
                        Some(end) => {
                            assert!(self.seen.contains_key(session), "a session is kept ahead of its end");
                            self.ends.insert(session.clone(), end.clone());
                        }
                        None => {
                            self.ends.remove(session);
                        }
                    }
                }
            }
        }
        true
    }

    /// What a recount leaves of the accounts.
    pub fn empty_amounts(&mut self) {
        for (session, account) in self.accounts.values_mut() {
            let dated = account.date_no_call_has().is_some_and(|date| self.calls.values().any(|call| call.at == date));
            if dated {
                self.waited.insert(session.clone());
            }
            account.amounts = None;
        }
    }

    /// Decide a batch on what lies here and write it, by this build's rule;
    /// what it booked. The sum of the counts stays: whose build it is, the
    /// caller says.
    pub fn book(&mut self, id: &str, now: f64, calls: Vec<UsageCall>) -> Vec<Entry> {
        let session = session(id);
        self.seen.entry(session.clone()).or_insert(MADE);
        let batch = Batch { agent: "claude".into(), session: id.into(), place: place(), captured_at: now, calls };
        let contents = self.contents();
        let held = contents.held(&session).expect("it was just seen");
        let facts = self.facts(&session, &Needs::of(&batch, &held));
        let changes = decide(&batch, &held, &facts, &self.journal);
        let mut buckets: BTreeMap<Slot, Bucket> = BTreeMap::new();
        for entry in &changes.entries {
            let slot = Slot::of(entry);
            let bucket = Bucket::with(buckets.get(&slot).or_else(|| held.buckets.get(&slot)), entry, &batch.place);
            buckets.insert(slot, bucket);
        }
        let entries = changes.entries.clone();
        let booking = Booking { session, place: place(), captured_at: now, changes, buckets };
        assert!(self.write(self.mark(), &Write::Book(Box::new(booking)), CountSum::Leave));
        entries
    }

    /// A build that knows neither the revision nor the sum books a call.
    pub fn older_build_books(&mut self, id: &str, call: &UsageCall) {
        let revision = self.revision;
        self.book(id, call.at, vec![call.clone()]);
        self.revision = revision;
        self.version += 1;
    }

    /// Output tokens booked for the session.
    pub fn output(&self, id: &str) -> f64 {
        self.buckets.iter().filter(|((of, _), _)| of.id == id).filter_map(|(_, bucket)| bucket.tokens.output).sum()
    }
}
