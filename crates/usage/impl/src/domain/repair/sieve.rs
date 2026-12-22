//! Which sessions may hold a double count: those where the store shows more
//! than their running totals explain. It proves nothing, and only saves
//! reading the files of all the others.
//!
//! What a model's totals explain is the last of each count, and the calls
//! dated after them. A double count always lies above that.

use std::collections::{BTreeMap, BTreeSet};

use super::decided::left;
use super::{covers, minus, quarter_of, Paid};
use crate::domain::booking::account::Account;
use crate::domain::booking::amount::Amount;
use crate::domain::booking::{Kept, SessionCall};
use crate::domain::ledger::{Contents, Session};
use crate::domain::model::TokenCounts;

/// More is booked than the last totals hold.
#[derive(Clone, Debug, PartialEq)]
pub struct Suspect {
    /// None where the store does not know what the session's totals are of:
    /// then all of it is asked at once.
    model: Option<String>,
    /// By so much.
    over: Paid,
    /// The calls from after this may explain it.
    pub after: f64,
}

/// Before the calls are asked, by what is known on the day of `now`.
pub fn suspects(contents: &Contents, now: f64) -> BTreeMap<Session, Vec<Suspect>> {
    let counted = contents.sessions.iter().filter(|(_, spent)| !spent.accounts.is_empty());
    counted.map(|(session, _)| (session.clone(), of(contents, session, now))).filter(|(_, suspects)| !suspects.is_empty()).collect()
}

fn of(contents: &Contents, session: &Session, now: f64) -> Vec<Suspect> {
    let Some(held) = contents.held(session) else { return Vec::new() };
    let accounts: Vec<&Account> = held.accounts.values().collect();
    let mut by_model: BTreeMap<Option<&str>, Vec<&Account>> = BTreeMap::new();
    if accounts.iter().all(|account| account.model.is_some()) {
        for account in accounts {
            by_model.entry(account.model.as_deref()).or_default().push(account);
        }
    } else {
        // One that was not seen from its start holds what was never booked,
        // and would hide what another model has too much.
        by_model.insert(None, accounts.into_iter().filter(|account| held.seen_from_its_start(account.began, now)).collect());
    }
    let left = left(contents, session);
    let suspect = |(model, accounts): (Option<&str>, Vec<&Account>)| {
        let of_it = |of: &str| model.is_none_or(|model| model == of);
        // One that an older build deleted for its age: too old to be asked.
        let last: Vec<_> = accounts.iter().map(|account| account.last.as_ref()).collect::<Option<_>>()?;
        let first = quarter_of(accounts.iter().map(|account| account.began).reduce(f64::min)?);
        let total = last.iter().fold(Paid::default(), |sum, last| match &last.tokens {
            Kept::Whole(tokens) => plus(sum, Amount::of_total(tokens).paid()),
            Kept::Unreadable => sum,
        });
        let sum = |tokens: &mut dyn Iterator<Item = &TokenCounts>| tokens.fold(Paid::default(), |sum, tokens| plus(sum, Amount::of(tokens).paid()));
        let booked = sum(&mut held.buckets.iter().filter(|(slot, _)| of_it(&slot.model) && slot.quarter >= first).map(|(_, bucket)| &bucket.tokens));
        let decided = sum(&mut left.iter().filter(|left| of_it(&left.model) && left.quarter >= first).map(|left| &left.tokens));
        let over = minus(minus(booked, decided), total);
        let after = last.iter().map(|last| last.at).reduce(f64::max)?;
        exceeds(over).then(|| Suspect { model: model.map(str::to_owned), over, after })
    };
    by_model.into_iter().filter_map(suspect).collect()
}

/// Those whose calls since do not explain it.
pub fn named(suspects: BTreeMap<Session, Vec<Suspect>>, calls: &BTreeMap<Session, Vec<SessionCall>>) -> BTreeSet<Session> {
    let unexplained = |session: &Session, suspect: &Suspect| {
        let calls = calls.get(session).into_iter().flatten().filter(|call| call.at > suspect.after);
        let of_it = calls.filter(|call| suspect.model.is_none() || call.model == suspect.model);
        let spent = of_it.fold(Paid::default(), |sum, call| match &call.tokens {
            Kept::Whole(tokens) => plus(sum, Amount::of(tokens).paid()),
            Kept::Unreadable => sum,
        });
        exceeds(minus(suspect.over, spent))
    };
    suspects.into_iter().filter(|(session, suspects)| suspects.iter().any(|suspect| unexplained(session, suspect))).map(|(session, _)| session).collect()
}

fn plus(a: Paid, b: Paid) -> Paid {
    std::array::from_fn(|class| a[class] + b[class])
}

/// Whether there is more than nothing in any class.
fn exceeds(over: Paid) -> bool {
    !covers(Paid::default(), over)
}
