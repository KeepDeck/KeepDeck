//! What is known of an agent's account, and how a report changes it: the
//! fresher reading wins, window by window. Reports race — a poll is stamped
//! when it was sent, and a session's reading can land between the question
//! and its answer — so the order they arrive in decides nothing.
//!
//! - A window both name keeps the fresher reading, each by its own time; of
//!   two as old, the one held.
//! - A window only the account holds goes when the other states the whole set
//!   of windows after that window was read.
//! - A window only the other names joins when it was read after the account
//!   was last stated whole: a late reading brings back nothing a newer
//!   statement removed.
//!
//! A window that names its meter is that meter's, whatever its length or
//! scope. One that names none is told from its likes by its order among them.

#[cfg(test)]
mod tests;

use std::collections::BTreeMap;

use super::reading::{Filed, LimitWindow};
use super::series::Read;
use super::window::Period;

/// One window of an account, as it was last read.
#[derive(Clone, Debug, PartialEq)]
pub struct AccountWindow {
    /// The provider's own name for the limit, where it gives one.
    pub meter: Option<String>,
    pub scope: Option<String>,
    pub period: Period,
    /// 0 to 100.
    pub used_pct: f64,
    /// Where the use went, as the provider tells it.
    pub parts: Vec<Part>,
    /// The earliest its provider can have looked.
    pub read_at: i64,
    /// The latest it can have; none where that was never kept.
    pub read_by: Option<i64>,
}

/// One part's share of a window's limit.
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub name: String,
    /// 0 to 100, of the window's limit.
    pub used_pct: f64,
}

/// Money an account can spend beyond its plan, in major units of `currency`.
#[derive(Clone, Debug, PartialEq)]
pub struct Extra {
    pub currency: String,
    pub used_this_month: f64,
    /// None where the month has no cap.
    pub monthly_cap: Option<f64>,
    /// What is left of a prepaid sum, where the provider keeps one.
    pub balance: Option<f64>,
    pub read_at: i64,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Account {
    Reported {
        windows: Vec<AccountWindow>,
        extra: Option<Extra>,
        at: i64,
        /// The pane the newest report came from; none for one no pane made.
        pane: Option<String>,
    },
    /// Billed by use: such an account has no windows.
    Unavailable { at: i64 },
}

/// An account, and when its set of windows was last stated whole: never,
/// where only partial reports told of it. A report is one as well.
#[derive(Clone, Debug, PartialEq)]
pub struct Known {
    pub account: Account,
    pub stated_at: Option<i64>,
}

impl Account {
    pub fn at(&self) -> i64 {
        match self {
            Account::Reported { at, .. } | Account::Unavailable { at } => *at,
        }
    }

    /// The account's windows, each with what it is filed under for `agent`.
    pub fn filed(&self, agent: &str) -> Vec<(LimitWindow, &AccountWindow)> {
        let Account::Reported { windows, .. } = self else { return Vec::new() };
        let mut places: BTreeMap<(Option<i64>, Option<&str>), u64> = BTreeMap::new();
        windows
            .iter()
            .map(|window| {
                let filed = match &window.meter {
                    Some(meter) => Filed::Meter(meter.clone()),
                    None => {
                        let place = places.entry((window.period.length_ms, window.scope.as_deref())).or_default();
                        *place += 1;
                        Filed::Position(*place - 1)
                    }
                };
                let limit = LimitWindow {
                    agent: agent.into(),
                    length_ms: window.period.length_ms,
                    scope: window.scope.clone(),
                    filed,
                };
                (limit, window)
            })
            .collect()
    }
}

impl AccountWindow {
    /// The reading as seen `now`. Nothing is read after now: a stamp the
    /// clock has not reached is taken as now.
    pub fn read(&self, now: i64) -> Read {
        let stamp = self.read_at.min(now);
        let (at, flight_ms) = match self.read_by {
            None => (stamp, None),
            Some(by) => {
                let by = by.min(now);
                let at = stamp.min(by);
                (at, Some(by - at))
            }
        };
        Read { used_pct: self.used_pct, at, flight_ms, resets_at: self.period.resets_at }
    }
}

/// What tells the windows of one account apart: a meter whatever its length
/// or scope, or the place among those of one length and scope.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Place {
    Meter(String),
    Nth(Kind, u64),
}

type Kind = (Option<i64>, Option<String>);

fn place(limit: LimitWindow) -> Place {
    match limit.filed {
        Filed::Meter(meter) => Place::Meter(meter),
        Filed::Position(nth) => Place::Nth((limit.length_ms, limit.scope), nth),
    }
}

fn places(account: &Account) -> Vec<(Place, AccountWindow)> {
    account.filed("").into_iter().map(|(limit, window)| (place(limit), window.clone())).collect()
}

/// How many windows of each kind are told by their order.
fn ordered(places: &[(Place, AccountWindow)]) -> BTreeMap<Kind, usize> {
    let mut counts = BTreeMap::new();
    for (place, _) in places {
        if let Place::Nth(kind, _) = place {
            *counts.entry(kind.clone()).or_default() += 1;
        }
    }
    counts
}

/// The report as it can be placed: without the windows whose meter is no
/// name, or the name of two. Told by its order instead, such a window could
/// take another's place. A report that lost one no longer states them all.
fn placeable(report: Known) -> Known {
    let Account::Reported { windows, extra, at, pane } = report.account else { return report };
    let usable = |window: &AccountWindow| match &window.meter {
        None => true,
        Some(meter) => {
            !meter.is_empty()
                && !meter.contains('\0')
                && windows.iter().filter(|other| other.meter.as_ref() == Some(meter)).count() == 1
        }
    };
    let placed: Vec<AccountWindow> = windows.iter().filter(|window| usable(window)).cloned().collect();
    let stated_at = report.stated_at.filter(|_| placed.len() == windows.len());
    Known { account: Account::Reported { windows: placed, extra, at, pane }, stated_at }
}

/// What a merge keeps of one reading, a window's and Extra Usage's alike.
fn fresher<T>(
    held: Option<T>,
    sent: Option<T>,
    read_at: impl Fn(&T) -> i64,
    held_stated: Option<i64>,
    sent_stated: Option<i64>,
) -> Option<T> {
    match (held, sent) {
        (Some(held), Some(sent)) => Some(if read_at(&sent) > read_at(&held) { sent } else { held }),
        (Some(held), None) => (sent_stated <= Some(read_at(&held))).then_some(held),
        (None, Some(sent)) => (Some(read_at(&sent)) > held_stated).then_some(sent),
        (None, None) => None,
    }
}

/// The account once `sent` was taken in: a live report or one restored, by
/// the same rules. Equal to `held` when it told nothing new.
///
/// A partial report changes only what it can match. A window with a meter
/// waits beside an account held wholly by order, since one of those could be
/// it. A window told by order is matched where both hold as many of its kind:
/// naming the second of two, it would be taken for the first.
pub fn merged(held: Option<&Known>, sent: Known) -> Known {
    let sent = placeable(sent);
    let Some(held) = held else { return sent };
    let stated_at = held.stated_at.max(sent.stated_at);
    let (
        Account::Reported { extra: our_extra, at: our_at, pane: our_pane, .. },
        Account::Reported { extra: their_extra, at: their_at, pane: their_pane, .. },
    ) = (&held.account, &sent.account)
    else {
        let newer = sent.account.at() > held.account.at();
        return Known { account: if newer { sent.account } else { held.account.clone() }, stated_at };
    };
    let (ours, theirs) = (places(&held.account), places(&sent.account));
    let (our_order, their_order) = (ordered(&ours), ordered(&theirs));
    let holds_meters = ours.iter().any(|(place, _)| matches!(place, Place::Meter(_)));
    let matched = |place: &Place| {
        sent.stated_at.is_some()
            || match place {
                Place::Meter(_) => holds_meters || our_order.is_empty(),
                Place::Nth(kind, _) => our_order.get(kind).is_none_or(|count| their_order.get(kind) == Some(count)),
            }
    };
    let mut named: Vec<(Place, AccountWindow)> = theirs.into_iter().filter(|(place, _)| matched(place)).collect();
    let keep = |ours, theirs| fresher(ours, theirs, |window: &AccountWindow| window.read_at, held.stated_at, sent.stated_at);
    let mut windows = Vec::new();
    for (place, window) in ours {
        let fresh = named.iter().position(|(other, _)| *other == place).map(|at| named.remove(at).1);
        windows.extend(keep(Some(window), fresh));
    }
    windows.extend(named.into_iter().filter_map(|(_, window)| keep(None, Some(window))));
    let extra =
        fresher(our_extra.clone(), their_extra.clone(), |extra: &Extra| extra.read_at, held.stated_at, sent.stated_at);
    let pane = if their_at > our_at { their_pane } else { our_pane }.clone();
    Known { account: Account::Reported { windows, extra, at: *our_at.max(their_at), pane }, stated_at }
}
