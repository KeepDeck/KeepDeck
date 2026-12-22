//! Which windows are one limit. A provider names its limits by a meter, and
//! codex moves a limit from one meter to another: the weekly one was
//! "secondary" on one day and "primary" on the next. The readings stay filed
//! under the meter they were reported with; that two meters are one limit is
//! kept beside them, so a wrong guess spoils no reading.
//!
//! A new meter continues an old one only if nothing speaks against it:
//!
//! - same agent, same length, same scope;
//! - their resets lie less than a minute apart;
//! - the old one is over: missing from the whole report that brought the new
//!   one, or, of what was kept, with none as late as the new one's first: two
//!   read at one instant come from one report;
//! - the new reading is not lower by more than [`MOVED_FALL`];
//! - it is the only one that fits, and so is the old one. Of two that fit,
//!   neither is joined.

#[cfg(test)]
mod tests;

use super::reading::{Filed, LimitWindow};
use super::series::{Read, SAME_RESET_MS};

/// How much lower, in points, the first reading under a new meter may be:
/// a fall any deeper is another limit.
pub const MOVED_FALL: f64 = 5.0;

/// A window of a report, or of the account held, with its reading.
#[derive(Clone, Debug, PartialEq)]
pub struct Told {
    pub window: LimitWindow,
    pub read: Read,
}

/// A window whose readings were kept, by their two ends.
#[derive(Clone, Debug, PartialEq)]
pub struct Kept {
    pub window: LimitWindow,
    pub first: Read,
    pub last: Read,
}

/// The limit filed under `from` goes on under `to`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Move {
    pub from: LimitWindow,
    pub to: LimitWindow,
    /// The first reading under the new meter.
    pub at: i64,
}

/// What moved between the account `held` and the `reported` one that takes
/// its place. Both are one agent's, and `reported` is all it has: of a report
/// that may lack some, a missing meter says nothing.
pub fn moved(held: &[Told], reported: &[Told]) -> Vec<Move> {
    let missing = |from: &[Told], other: &[Told]| -> Vec<Told> {
        from.iter().filter(|told| !other.iter().any(|also| also.window == told.window)).cloned().collect()
    };
    let gone = missing(held, reported);
    let new = missing(reported, held);
    pairs(&gone, &new, |old, new| continues((&old.window, &old.read), (&new.window, &new.read)))
        .into_iter()
        .map(|(old, new)| Move { from: old.window.clone(), to: new.window.clone(), at: new.read.at })
        .collect()
}

/// What moved while the readings kept were made. A limit that moved there
/// and back has readings on both sides of the other meter's, and is not
/// joined here.
pub fn moved_among(kept: &[Kept]) -> Vec<Move> {
    let fits = |old: &Kept, new: &Kept| {
        old.last.at < new.first.at && continues((&old.window, &old.last), (&new.window, &new.first))
    };
    pairs(kept, kept, fits)
        .into_iter()
        .map(|(old, new)| Move { from: old.window.clone(), to: new.window.clone(), at: new.first.at })
        .collect()
}

fn continues((old, last): (&LimitWindow, &Read), (new, first): (&LimitWindow, &Read)) -> bool {
    let metered = |window: &LimitWindow| matches!(window.filed, Filed::Meter(_));
    let alike = |of: &LimitWindow| (of.agent.clone(), of.length_ms, of.scope.clone());
    let same_reset = match (last.resets_at, first.resets_at) {
        (Some(before), Some(after)) => (after - before).abs() < SAME_RESET_MS,
        _ => false,
    };
    old != new
        && metered(old)
        && metered(new)
        && alike(old) == alike(new)
        && same_reset
        && first.used_pct >= last.used_pct - MOVED_FALL
}

/// Every old one with the new one that fits it, where each is the other's
/// only fit.
fn pairs<'a, T>(olds: &'a [T], news: &'a [T], fits: impl Fn(&T, &T) -> bool) -> Vec<(&'a T, &'a T)> {
    let fitting: Vec<(usize, usize)> = (0..olds.len())
        .flat_map(|old| (0..news.len()).map(move |new| (old, new)))
        .filter(|(old, new)| fits(&olds[*old], &news[*new]))
        .collect();
    let only = |pair: &&(usize, usize)| {
        fitting.iter().filter(|(old, _)| *old == pair.0).count() == 1
            && fitting.iter().filter(|(_, new)| *new == pair.1).count() == 1
    };
    fitting.iter().filter(only).map(|(old, new)| (&olds[*old], &news[*new])).collect()
}

/// The windows known to be one limit, each limit's in the order it took them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Slots {
    limits: Vec<Vec<LimitWindow>>,
}

impl Slots {
    /// Take the moves in. One back to a meter the limit had before adds
    /// nothing.
    pub fn join(&mut self, moves: Vec<Move>) {
        for Move { from, to, .. } in moves {
            let mut limit = self.take(&from);
            for window in self.take(&to) {
                if !limit.contains(&window) {
                    limit.push(window);
                }
            }
            self.limits.push(limit);
        }
    }

    /// Two windows of one report are two limits, whatever was thought of them
    /// before.
    pub fn part(&mut self, reported: &[LimitWindow]) {
        self.limits.retain(|limit| limit.iter().filter(|window| reported.contains(window)).count() < 2);
    }

    /// The name a window's limit keeps while it is known: the first window it
    /// had.
    pub fn limit_of<'a>(&'a self, window: &'a LimitWindow) -> &'a LimitWindow {
        self.of(window).and_then(|limit| limit.first()).unwrap_or(window)
    }

    /// Every window of the limit `window` is one of.
    pub fn windows_of(&self, window: &LimitWindow) -> Vec<LimitWindow> {
        self.of(window).cloned().unwrap_or_else(|| vec![window.clone()])
    }

    fn of(&self, window: &LimitWindow) -> Option<&Vec<LimitWindow>> {
        self.limits.iter().find(|limit| limit.contains(window))
    }

    /// The limit of `window`, out of the list; joined to a limit already
    /// taken out, there is nothing more to take.
    fn take(&mut self, window: &LimitWindow) -> Vec<LimitWindow> {
        match self.limits.iter().position(|limit| limit.contains(window)) {
            Some(at) => self.limits.remove(at),
            None => vec![window.clone()],
        }
    }
}
