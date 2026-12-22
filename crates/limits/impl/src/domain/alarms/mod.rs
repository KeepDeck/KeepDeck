//! The alarms' machine: the one owner of when a limit about to run out is
//! told of. What it says of a limit it takes from the judgement; what the
//! notice says, and whether the user wants one, is the page's.
//!
//! The rules it holds:
//!
//! - ONE ALARM FOR ONE RUN OF A WINDOW. It sounds when the forecast turns
//!   critical and is then silent, though the forecast eases to a warning or
//!   is not known for a while: neither is a recovery.
//! - IT MAY SOUND AGAIN once the window turned over, or the pace was seen to
//!   last or to stop. Which run it sounded for is told from one judgement to
//!   the next, by the values of the last: neither a drift of the reset nor a
//!   slow decline can add up to a new run.
//! - A LIMIT NO LONGER JUDGED IS FORGOTTEN, and so is a notice that was not
//!   shown: still critical at the next judgement, it is tried again. One
//!   nobody answered for in time was not shown; one that was shown stays so.
//! - NOTHING OUTLIVES THE PROCESS: a limit still running out when the app
//!   starts is told of again. It is a state, not an event.

#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::time::Duration;

use keepdeck_fsm::{stay, to, Next, Owed};

use super::forecast::{Forecast, Urgency};
use super::judgement::{Judged, Judgement};
use super::reading::LimitWindow;
use super::series::{turned_over, Refill, Stood};

/// Deeper than for cutting a series: sessions correct one another by a point
/// or two, and a new allowance arrives in one step.
const ALARM_REFILL: Refill = Refill(5.0);

/// How long the page may take to say whether a notice was shown. A banner
/// waits up to 70 seconds for macOS and for the user to allow banners at all;
/// given up on sooner, it would be told of again and then show twice.
const ANSWER_WITHIN: Duration = Duration::from_secs(90);

#[derive(Clone, Debug, PartialEq)]
struct Told {
    attempt: u64,
    shown: bool,
    /// Where the limit stood at the last judgement.
    stood: Stood,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    told: BTreeMap<LimitWindow, Told>,
    /// The next attempt; never used twice.
    next: u64,
}

/// A limit that is about to run out.
#[derive(Clone, Debug, PartialEq)]
pub struct Notice {
    pub limit: LimitWindow,
    pub out_at: i64,
    pub resets_at: Option<i64>,
    /// The instant it was judged at: what is left is counted from here.
    pub judged_at: i64,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Judged(Judgement),
    /// The notice of the attempt named was shown, or was not.
    Announced { attempt: u64, shown: bool },
}

#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    Announce { attempt: u64, notice: Notice },
}

pub fn update(state: &State, event: Event) -> Next<State, Effect> {
    match event {
        Event::Judged(judgement) => judged(state, judgement),
        Event::Announced { attempt, shown } => {
            if !state.told.values().any(|told| told.attempt == attempt && !told.shown) {
                return stay();
            }
            let mut next = state.clone();
            if shown {
                next.told.values_mut().filter(|told| told.attempt == attempt).for_each(|told| told.shown = true);
            } else {
                next.told.retain(|_, told| told.attempt != attempt);
            }
            to(next)
        }
    }
}

fn judged(state: &State, judgement: Judgement) -> Next<State, Effect> {
    let mut next = State { told: BTreeMap::new(), next: state.next };
    let mut notices = Vec::new();
    for Judged { limit, read, forecast } in judgement.limits {
        let stood = Stood::from(&read);
        let told = state.told.get(&limit).filter(|told| !turned_over(told.stood, &read, ALARM_REFILL));
        match (told, forecast) {
            (_, Forecast::Lasts { .. } | Forecast::Idle) => {}
            (Some(told), _) => {
                next.told.insert(limit, Told { stood, ..*told });
            }
            (None, Forecast::Out { out_at, urgency: Urgency::Critical }) => {
                let attempt = next.next;
                next.next += 1;
                next.told.insert(limit.clone(), Told { attempt, shown: false, stood });
                let notice = Notice { limit, out_at, resets_at: read.resets_at, judged_at: judgement.at };
                notices.push(Effect::Announce { attempt, notice });
            }
            (None, Forecast::Out { .. } | Forecast::Unknown | Forecast::Contradictory) => {}
        }
    }
    notices.into_iter().fold(to(next), Next::run)
}

/// A notice is asked for by the judgement that calls for it; here is only
/// how long its answer is waited for.
pub fn work(state: &State) -> Owed<Effect, Event> {
    state.told.values().filter(|told| !told.shown).fold(Owed::nothing(), |owed, told| {
        owed.after(ANSWER_WITHIN, Event::Announced { attempt: told.attempt, shown: false })
    })
}
